//! launchd.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant};

use super::unix::{Run, check_root, run};
use super::{
    Options, Outcome, Paths, Signal, System, attempt, create_dir, log_file, remove_file, write_file,
};
use crate::program;

const TARGET: &str = "system/io.github.bokjan.nichikon-collector";

/// Longer than launchd waits before it kills a program.
const STOP_LIMIT: Duration = Duration::from_secs(40);

/// Nothing in it depends on the settings, so nothing has to be quoted.
///
/// A daemon and not an agent: it runs without a login, and macOS lets daemons use the local network
/// without asking (Apple's technical note TN3179). `nobody` has no rights beyond those of everybody,
/// and macOS has no simple way to add a user for a service and to remove it again.
const PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>io.github.bokjan.nichikon-collector</string>
	<key>ProgramArguments</key>
	<array>
		<string>/usr/local/bin/nichikon-collector</string>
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
        Self {
            paths: Paths {
                program: root.join("usr/local/bin/nichikon-collector"),
                data: config.join("data"),
                config,
                log: Some(root.join("Library/Logs/Nichikon Collector/collector.log")),
            },
            plist: root.join("Library/LaunchDaemons/io.github.bokjan.nichikon-collector.plist"),
            run,
        }
    }

    fn launchctl(&self, arguments: &[&str]) -> Outcome<String> {
        (self.run)(&[&["launchctl"], arguments].concat())
    }

    fn is_loaded(&self) -> bool {
        self.launchctl(&["print", TARGET]).is_ok()
    }

    /// Gives a file or a directory with its content to the service.
    fn give(&self, path: &Path) -> Outcome {
        let text = path.to_string_lossy();
        (self.run)(&["chown", "-R", "nobody:nobody", &text]).map(drop)
    }

    #[cfg_attr(not(target_os = "macos"), expect(dead_code))]
    pub(super) fn token_file(&self) -> PathBuf {
        self.paths.token()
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
        let Paths { data, log, .. } = &self.paths;
        for dir in [Some(data.as_path()), log.as_deref().and_then(Path::parent)] {
            let Some(dir) = dir else { continue };
            attempt(format!("create {}", dir.display()), create_dir(dir))?;
            self.give(dir)?;
        }
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
        attempt("protect the data", fs::set_permissions(data, mode))?;
        let written = write_file(&self.plist, PLIST.as_bytes(), 0o644);
        attempt(format!("write {}", self.plist.display()), written)
    }

    fn entrust(&self, file: &Path) -> Outcome {
        self.give(file)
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

    fn log_position(&self) -> u64 {
        self.paths.log.as_deref().map_or(0, log_file::size)
    }

    fn log(&self, since: Option<u64>) -> io::Result<String> {
        self.paths
            .log
            .as_deref()
            .map_or(Ok(String::new()), |path| log_file::read(path, since))
    }

    fn log_command(&self) -> String {
        "tail -f '/Library/Logs/Nichikon Collector/collector.log'".into()
    }
}
