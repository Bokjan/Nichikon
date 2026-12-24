//! systemd.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use super::unix::{Run, check_root, run};
use super::{
    Options, Outcome, Paths, Signal, System, attempt, create_dir, remove_file, write_file,
};
use crate::program;

const NAME: &str = "nichikon-collector";

/// The first version with `LoadCredential`, from 2020.
const OLDEST: u32 = 247;

/// Nothing in it depends on the settings, so nothing has to be quoted.
///
/// * The user exists only while the service runs, and the data belongs to whoever that is.
/// * The credential stays with root. systemd hands it to the service.
/// * `/proc` stays readable apart from other processes, for the ID of the boot, the uptime and the
///   ARP table. The list of the network interfaces comes through netlink.
/// * It is started again for ever, because a computer at home has nobody who would do it.
const UNIT: &str = "\
# Written by `nichikon-collector install`, which overwrites changes.
[Unit]
Description=Nichikon collector
Documentation=https://github.com/Bokjan/Nichikon
Wants=network-online.target
After=network-online.target
StartLimitIntervalSec=0

[Service]
Type=exec
ExecStart=/usr/local/bin/nichikon-collector service
Restart=always
RestartSec=10
DynamicUser=yes
StateDirectory=nichikon-collector
StateDirectoryMode=0700
LoadCredential=token:/etc/nichikon-collector/token

CapabilityBoundingSet=
LockPersonality=yes
MemoryDenyWriteExecute=yes
PrivateDevices=yes
ProtectClock=yes
ProtectControlGroups=yes
ProtectHome=yes
ProtectHostname=yes
ProtectKernelLogs=yes
ProtectKernelModules=yes
ProtectKernelTunables=yes
ProtectProc=invisible
RestrictAddressFamilies=AF_INET AF_INET6 AF_NETLINK AF_UNIX
RestrictNamespaces=yes
RestrictRealtime=yes
SystemCallArchitectures=native
SystemCallErrorNumber=EPERM
SystemCallFilter=@system-service
UMask=0077

[Install]
WantedBy=multi-user.target
";

pub(super) struct Linux {
    paths: Paths,
    unit: PathBuf,
    /// Exists while systemd runs the computer.
    marker: PathBuf,
    run: Run,
}

impl Linux {
    #[cfg_attr(not(target_os = "linux"), expect(dead_code))]
    pub(super) fn new() -> Self {
        Self::within(Path::new("/"), Box::new(run))
    }

    pub(super) fn within(root: &Path, run: Run) -> Self {
        Self {
            paths: Paths {
                program: root.join("usr/local/bin").join(NAME),
                config: root.join("etc").join(NAME),
                data: root.join("var/lib").join(NAME),
                log: None,
            },
            unit: root.join("etc/systemd/system/nichikon-collector.service"),
            marker: root.join("run/systemd/system"),
            run,
        }
    }

    fn systemctl(&self, arguments: &[&str]) -> Outcome<String> {
        (self.run)(&[&["systemctl"], arguments].concat())
    }

    #[cfg_attr(not(target_os = "linux"), expect(dead_code))]
    pub(super) fn token_file(&self) -> PathBuf {
        // Set by systemd.
        let dir = std::env::var_os("CREDENTIALS_DIRECTORY").unwrap_or_default();
        Path::new(&dir).join("token")
    }

    #[cfg_attr(not(target_os = "linux"), expect(dead_code))]
    pub(super) fn serve(&self, collect: impl FnOnce(Signal) -> ExitCode) -> ExitCode {
        collect(Box::new(program::signals))
    }
}

impl System for Linux {
    fn paths(&self) -> &Paths {
        &self.paths
    }

    fn check(&self) -> Outcome {
        if !self.marker.exists() {
            return Err(
                "this computer does not use systemd, so the collector cannot be installed as a \
                 service here. It can still be started by hand; see `nichikon-collector --help`"
                    .into(),
            );
        }
        check_root(&self.run)?;
        // For example `systemd 252 (252.39-1~deb12u1)`.
        let text = self.systemctl(&["--version"])?;
        let version = text.split_whitespace().nth(1);
        // Some add more to the number, such as `258~rc1`.
        let digits = version.map(|word| word.split(|c: char| !c.is_ascii_digit()).next());
        match digits
            .flatten()
            .and_then(|digits| digits.parse::<u32>().ok())
        {
            Some(version) if version < OLDEST => Err(format!(
                "this needs systemd {OLDEST} or later, and this computer has {version}; update \
                 the system first"
            )),
            _ => Ok(()),
        }
    }

    fn is_registered(&self) -> bool {
        self.unit.exists()
    }

    fn state(&self) -> String {
        if !self.is_registered() {
            return "not installed".into();
        }
        match self.systemctl(&["show", "--property=ActiveState", "--value", NAME]) {
            Ok(state) if state.trim() == "active" => "running".into(),
            // It waits for the next attempt.
            Ok(state) if state.trim() == "activating" => "starting again and again".into(),
            Ok(state) => state.trim().to_owned(),
            Err(error) => error,
        }
    }

    fn stop(&self) -> Outcome {
        if self.is_registered() {
            self.systemctl(&["stop", NAME])?;
        }
        Ok(())
    }

    fn register(&self, _: &Options) -> Outcome {
        let config = &self.paths.config;
        attempt(format!("create {}", config.display()), create_dir(config))?;
        let written = write_file(&self.unit, UNIT.as_bytes(), 0o644);
        attempt(format!("write {}", self.unit.display()), written)?;
        self.systemctl(&["daemon-reload"])?;
        self.systemctl(&["enable", NAME])?;
        Ok(())
    }

    fn entrust(&self, _: &Path) -> Outcome {
        Ok(())
    }

    fn start(&self) -> Outcome {
        self.systemctl(&["start", NAME]).map(drop)
    }

    fn unregister(&self) -> Outcome {
        if self.is_registered() {
            self.systemctl(&["disable", NAME])?;
            let removed = remove_file(&self.unit);
            attempt(format!("remove {}", self.unit.display()), removed)?;
            self.systemctl(&["daemon-reload"])?;
            // Only for tidiness, and an error if there is nothing to reset.
            let _ = self.systemctl(&["reset-failed", NAME]);
        }
        Ok(())
    }

    /// With `DynamicUser`, systemd makes a link in the usual place and keeps the directory in one
    /// that is closed to everybody else.
    fn remove_data(&self) -> io::Result<()> {
        let data = &self.paths.data;
        match fs::canonicalize(data) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return remove_file(data),
            real => fs::remove_dir_all(real?)?,
        }
        if data.is_symlink() {
            remove_file(data)?;
        }
        Ok(())
    }

    fn log_position(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    }

    fn log(&self, since: Option<u64>) -> io::Result<String> {
        let since = since.map(|seconds| format!("--since=@{seconds}"));
        let mut command = vec![
            "journalctl",
            "--unit=nichikon-collector",
            "--output=cat",
            "--no-pager",
            "--quiet",
            "--lines=200",
        ];
        command.extend(since.as_deref());
        (self.run)(&command).map_err(io::Error::other)
    }

    fn log_command(&self) -> String {
        "journalctl -u nichikon-collector".into()
    }
}
