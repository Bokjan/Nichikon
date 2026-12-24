//! launchd.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant};

use super::unix::{Run, check_root, run};
use super::{
    Options, Outcome, Paths, Signal, System, attempt, create_dir, remove_file, write_file,
};
use crate::program;

const TARGET: &str = "system/io.github.bokjan.nichikon-collector";

/// The ID of `nobody`, which is -2.
const NOBODY: u32 = u32::MAX - 1;

/// Longer than launchd waits before it kills a program.
const STOP_LIMIT: Duration = Duration::from_secs(40);

/// Nothing in it depends on the settings, so nothing has to be quoted.
///
/// A daemon and not an agent: it runs without a login, and macOS lets daemons use the local network
/// without asking (Apple's technical note TN3179). `nobody` has no rights beyond those of everybody,
/// and macOS has no simple way to add a user for a service and to remove it again.
///
/// The program is not in `/usr/local/bin`: with Homebrew for Intel, that belongs to the user, and any of
/// their programs could replace what they run with sudo.
const PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>io.github.bokjan.nichikon-collector</string>
	<key>ProgramArguments</key>
	<array>
		<string>/Library/Application Support/Nichikon Collector/nichikon-collector</string>
		<string>service</string>
	</array>
	<key>UserName</key>
	<string>nobody</string>
	<key>GroupName</key>
	<string>nobody</string>
	<key>Umask</key>
	<integer>18</integer>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<true/>
</dict>
</plist>
"#;

pub(super) struct MacOs {
    paths: Paths,
    plist: PathBuf,
    run: Run,
}

impl MacOs {
    #[cfg_attr(not(target_os = "macos"), expect(dead_code))]
    pub(super) fn new() -> Self {
        Self::within(Path::new("/"), Box::new(run))
    }

    pub(super) fn within(root: &Path, run: Run) -> Self {
        let config = root.join("Library/Application Support/Nichikon Collector");
        let plist = root.join("Library/LaunchDaemons/io.github.bokjan.nichikon-collector.plist");
        Self {
            paths: Paths {
                program: config.join("nichikon-collector"),
                definition: Some(plist.clone()),
                data: config.join("data"),
                config,
                log: root.join("Library/Logs/Nichikon Collector/collector.log"),
            },
            plist,
            run,
        }
    }

    fn launchctl(&self, arguments: &[&str]) -> Outcome<String> {
        (self.run)(&[&["launchctl"], arguments].concat())
    }

    fn is_loaded(&self) -> bool {
        self.launchctl(&["print", TARGET]).is_ok()
    }

    /// Makes a directory that belongs to the service. Only the directory itself is given away, never
    /// what is in it: the service could have put a link to a file of root there.
    fn create_own_dir(&self, dir: &Path, mode: u32) -> Outcome {
        attempt(format!("create {}", dir.display()), create_dir(dir))?;
        let metadata = attempt(format!("look at {}", dir.display()), dir.symlink_metadata())?;
        if !metadata.is_dir() {
            return Err(format!("{} is a link; remove it first", dir.display()));
        }
        // An interruption can have left one that still belongs to root.
        if metadata.uid() == NOBODY {
            return Ok(());
        }
        let mode = PermissionsExt::from_mode(mode);
        attempt(
            format!("protect {}", dir.display()),
            fs::set_permissions(dir, mode),
        )?;
        (self.run)(&["chown", "-h", "nobody:nobody", &dir.to_string_lossy()]).map(drop)
    }

    #[cfg_attr(not(target_os = "macos"), expect(dead_code))]
    pub(super) fn settings_file(&self) -> PathBuf {
        self.paths.settings()
    }

    #[cfg_attr(not(target_os = "macos"), expect(dead_code))]
    pub(super) fn serve(&self, collect: impl FnOnce(Signal) -> ExitCode) -> ExitCode {
        collect(Box::new(program::signals))
    }
}

impl System for MacOs {
    fn paths(&self) -> &Paths {
        &self.paths
    }

    fn check(&self) -> Outcome {
        check_root(&self.run)
    }

    fn is_registered(&self) -> bool {
        self.plist.exists()
    }

    fn state(&self) -> String {
        // Apple does not promise that this text stays as it is.
        match self.launchctl(&["print", TARGET]) {
            Ok(text) if text.contains("state = running") => "running".into(),
            Ok(_) => "installed, but not running at the moment".into(),
            Err(_) if self.is_registered() => "installed, but not started".into(),
            Err(_) => "not installed".into(),
        }
    }

    fn stop(&self) -> Outcome {
        if !self.is_loaded() {
            return Ok(());
        }
        // It can return an error although the program is only slow to end.
        let result = self.launchctl(&["bootout", TARGET]);
        let give_up = Instant::now() + STOP_LIMIT;
        while self.is_loaded() {
            if Instant::now() > give_up {
                return Err(match result {
                    Err(error) => error,
                    Ok(_) => "the service does not stop".into(),
                });
            }
            sleep(Duration::from_millis(200));
        }
        Ok(())
    }

    fn register(&self, _: &Options) -> Outcome {
        self.create_own_dir(&self.paths.data, 0o700)?;
        self.create_own_dir(self.paths.log_dir(), 0o755)?;
        let written = write_file(&self.plist, PLIST.as_bytes(), 0o644);
        attempt(format!("write {}", self.plist.display()), written)
    }

    fn entrust(&self, file: &Path) -> Outcome {
        // It can only read it. The group has nobody else in it.
        let text = file.to_string_lossy();
        (self.run)(&["chown", "-h", "root:nobody", &text])?;
        let mode = PermissionsExt::from_mode(0o640);
        attempt("store the settings", fs::set_permissions(file, mode))
    }

    fn start(&self) -> Outcome {
        if self.is_loaded() {
            return Ok(());
        }
        // Somebody may have switched it off in the settings.
        self.launchctl(&["enable", TARGET])?;
        let plist = self.plist.to_string_lossy();
        self.launchctl(&["bootstrap", "system", &plist]).map(drop)
    }

    fn unregister(&self) -> Outcome {
        let removed = remove_file(&self.plist);
        attempt(format!("remove {}", self.plist.display()), removed)
    }

    fn log_command(&self) -> String {
        "tail -n 50 -F '/Library/Logs/Nichikon Collector/collector.log'".into()
    }
}
