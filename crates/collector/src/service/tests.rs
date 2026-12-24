//! Linux and macOS with a directory in the place of `/`, and commands that only pretend.

use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use super::linux::Linux;
use super::macos::MacOs;
use super::*;

const TOKEN: &str = "nkc_made-up";
const SERVER: &str = "https://example.com";
const LOG: &str = "INFO starting\nINFO connected to the server\n";

/// A made-up computer.
struct Computer {
    root: tempfile::TempDir,
    system: Box<dyn System>,
    state: Rc<Pretended>,
    said: RefCell<String>,
    /// What is typed when the credential is asked for.
    typed: RefCell<String>,
    asked: Cell<usize>,
}

/// What its commands do.
struct Pretended {
    calls: RefCell<Vec<String>>,
    /// The command that begins like this fails.
    broken: RefCell<&'static str>,
    log: RefCell<&'static str>,
    /// Where the collector writes this, unless it is the journal.
    log_file: RefCell<Option<PathBuf>>,
    user: Cell<&'static str>,
    systemd: Cell<&'static str>,
    is_running: Cell<bool>,
    /// What the collector writes when it is stopped: this file.
    spool_file: RefCell<Option<PathBuf>>,
}

impl Pretended {
    fn run(&self, command: &[&str]) -> Outcome<String> {
        let line = command.join(" ");
        self.calls.borrow_mut().push(line.clone());
        let broken = *self.broken.borrow();
        if !broken.is_empty() && line.starts_with(broken) {
            return Err(format!("{broken} is broken"));
        }
        let is_one_of = |starts: &[&str]| starts.iter().any(|start| line.starts_with(start));
        if is_one_of(&["systemctl start", "launchctl bootstrap"]) {
            self.is_running.set(true);
            if let Some(path) = &*self.log_file.borrow() {
                let mut log = LogFile::new(path.clone());
                log.write_all(self.log.borrow().as_bytes()).unwrap();
            }
        } else if is_one_of(&["systemctl stop", "launchctl bootout"]) {
            if self.is_running.replace(false)
                && let Some(path) = &*self.spool_file.borrow()
            {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "{\"a\":1}\n{\"a\":2}\n").unwrap();
            }
        } else if is_one_of(&["launchctl print"]) && !self.is_running.get() {
            return Err("not there".into());
        }
        Ok(match command[0] {
            "id" => self.user.get().into(),
            "journalctl" => self.log.borrow().to_string(),
            "launchctl" => "state = running".into(),
            _ if line.contains("--version") => self.systemd.get().into(),
            _ if line.contains("ActiveState") => "active\n".into(),
            _ => String::new(),
        })
    }
}

impl Computer {
    fn new(system: fn(&Path, unix::Run) -> Box<dyn System>) -> Self {
        let root = tempfile::tempdir().unwrap();
        for dir in [
            "run/systemd/system",
            "etc/systemd/system",
            "var/lib",
            "Library/LaunchDaemons",
            "Library/Application Support",
            "Library/Logs",
        ] {
            fs::create_dir_all(root.path().join(dir)).unwrap();
        }
        fs::write(root.path().join("download"), "program 1").unwrap();
        let state = Rc::new(Pretended {
            calls: RefCell::default(),
            broken: RefCell::default(),
            log: RefCell::new(LOG),
            log_file: RefCell::default(),
            user: Cell::new("0\n"),
            systemd: Cell::new("systemd 252 (252.39-1~deb12u1)\n+PAM"),
            is_running: Cell::new(false),
            spool_file: RefCell::default(),
        });
        let pretend = Rc::clone(&state);
        Self {
            system: system(root.path(), Box::new(move |command| pretend.run(command))),
            root,
            state,
            said: RefCell::default(),
            typed: RefCell::new(format!("{TOKEN}\n")),
            asked: Cell::new(0),
        }
    }

    fn linux() -> Self {
        Self::new(|root, run| Box::new(Linux::within(root, run)))
    }

    fn mac() -> Self {
        let computer = Self::new(|root, run| Box::new(MacOs::within(root, run)));
        let log = computer.system.paths().log.clone();
        computer.state.log_file.replace(log);
        computer
    }

    fn both() -> [Self; 2] {
        [Self::linux(), Self::mac()]
    }

    fn install(&self, options: Options) -> Outcome {
        self.state.calls.borrow_mut().clear();
        self.said.borrow_mut().clear();
        self.asked.set(0);
        Installation {
            system: &*self.system,
            source: &self.root.path().join("download"),
            ask: &|question| {
                self.say(question);
                self.asked.set(self.asked.get() + 1);
                Ok(self.typed.borrow().clone())
            },
            say: &|text| self.say(text),
            patience: Duration::from_millis(50),
        }
        .run(options)
    }

    fn uninstall(&self, delete_data: bool) -> Outcome {
        self.said.borrow_mut().clear();
        uninstall(&*self.system, delete_data, &|text| self.say(text))
    }

    fn say(&self, text: &str) {
        self.said.borrow_mut().push_str(&format!("{text}\n"));
    }

    fn paths(&self) -> &Paths {
        self.system.paths()
    }

    /// Two samples that the collector could not send.
    fn leave_unsent(&self) -> PathBuf {
        let spool = self.paths().data.join("spool");
        fs::create_dir_all(&spool).unwrap();
        let file = spool.join("1.jsonl");
        fs::write(&file, "{\"a\":1}\n{\"a\":2}\n").unwrap();
        file
    }

    /// All files there are, without the ones that were there before.
    fn files(&self) -> Vec<String> {
        fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    collect(&path, files);
                } else {
                    files.push(path);
                }
            }
        }
        let mut files = Vec::new();
        collect(self.root.path(), &mut files);
        let names = files.iter().map(|file| {
            let name = file.strip_prefix(self.root.path()).unwrap();
            name.to_str().unwrap().to_owned()
        });
        let mut names: Vec<_> = names.filter(|name| name != "download").collect();
        names.sort();
        names
    }
}

fn to_server(server: &str) -> Options {
    Options {
        server_url: Some(server.parse().unwrap()),
        ..Options::default()
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn linux_gets_a_unit_and_a_credential_of_root() {
    let computer = Computer::linux();
    computer.install(to_server(SERVER)).unwrap();
    assert_eq!(
        computer.files(),
        [
            "etc/nichikon-collector/options",
            "etc/nichikon-collector/token",
            "etc/systemd/system/nichikon-collector.service",
            "usr/local/bin/nichikon-collector",
        ]
    );
    let calls = computer.state.calls.borrow().join("\n");
    assert!(
        calls.starts_with(
            "id -u\n\
             systemctl --version\n\
             systemctl daemon-reload\n\
             systemctl enable nichikon-collector\n\
             systemctl start nichikon-collector\n\
             journalctl --unit=nichikon-collector --output=cat --no-pager --quiet --lines=200 \
             --since=@"
        ),
        "{calls}"
    );
    let unit = read(
        &computer
            .root
            .path()
            .join("etc/systemd/system/nichikon-collector.service"),
    );
    for line in [
        "ExecStart=/usr/local/bin/nichikon-collector service",
        "LoadCredential=token:/etc/nichikon-collector/token",
        "StateDirectory=nichikon-collector",
        "DynamicUser=yes",
        "Restart=always",
        "After=network-online.target",
        "WantedBy=multi-user.target",
    ] {
        assert!(unit.lines().any(|other| other == line), "{line}");
    }
    assert!(computer.said.borrow().contains("Connected."));
}

#[test]
fn macos_gets_a_daemon_that_owns_its_files() {
    let computer = Computer::mac();
    computer.install(to_server(SERVER)).unwrap();
    assert_eq!(
        computer.files(),
        [
            "Library/Application Support/Nichikon Collector/options",
            "Library/Application Support/Nichikon Collector/token",
            "Library/LaunchDaemons/io.github.bokjan.nichikon-collector.plist",
            "Library/Logs/Nichikon Collector/collector.log",
            "usr/local/bin/nichikon-collector",
        ]
    );
    let root = computer.root.path().display().to_string();
    let calls = computer.state.calls.borrow().join("\n").replace(&root, "");
    let own = "/Library/Application Support/Nichikon Collector";
    assert_eq!(
        calls,
        format!(
            "id -u\n\
             launchctl print system/io.github.bokjan.nichikon-collector\n\
             chown -R nobody:nobody {own}/data\n\
             chown -R nobody:nobody /Library/Logs/Nichikon Collector\n\
             chown -R nobody:nobody {own}/token.new\n\
             launchctl print system/io.github.bokjan.nichikon-collector\n\
             launchctl enable system/io.github.bokjan.nichikon-collector\n\
             launchctl bootstrap system \
             /Library/LaunchDaemons/io.github.bokjan.nichikon-collector.plist"
        )
    );
    assert_eq!(mode(&computer.paths().data), 0o700);
}

#[test]
#[cfg(target_os = "macos")]
fn the_property_list_can_be_read_by_macos() {
    let computer = Computer::mac();
    computer.install(to_server(SERVER)).unwrap();
    let plist = "Library/LaunchDaemons/io.github.bokjan.nichikon-collector.plist";
    let output = std::process::Command::new("/usr/bin/plutil")
        .arg("-lint")
        .arg(computer.root.path().join(plist))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn the_credential_is_only_in_a_file_of_its_own() {
    for computer in Computer::both() {
        computer.install(to_server(SERVER)).unwrap();
        let paths = computer.paths();
        assert_eq!(read(&paths.token()), TOKEN);
        assert_eq!(mode(&paths.token()), 0o600);
        assert_eq!(mode(&paths.program), 0o755);
        assert_eq!(mode(&paths.options()), 0o644);
        let status = status(&*computer.system);
        let calls = computer.state.calls.borrow().join("\n");
        let everything = [computer.said.borrow().clone(), calls, status];
        for text in &everything {
            assert!(!text.contains(TOKEN), "{text}");
        }
        for file in computer.files() {
            let path = computer.root.path().join(&file);
            if path != paths.token() {
                assert!(!read(&path).contains(TOKEN), "{file}");
            }
        }
    }
}

#[test]
fn an_update_keeps_everything_and_asks_nothing() {
    for computer in Computer::both() {
        let options = Options {
            device_ip: Some([192, 0, 2, 5].into()),
            ..to_server(SERVER)
        };
        computer.install(options.clone()).unwrap();
        let unsent = computer.leave_unsent();
        fs::write(computer.root.path().join("download"), "program 2").unwrap();
        computer.typed.replace("something else".into());
        computer.install(Options::default()).unwrap();
        assert_eq!(computer.asked.get(), 0);
        let paths = computer.paths();
        assert_eq!(read(&paths.program), "program 2");
        assert_eq!(read(&paths.token()), TOKEN);
        assert_eq!(Options::load(&paths.options()).unwrap(), Some(options));
        assert_eq!(read(&unsent).lines().count(), 2);
        assert!(computer.state.is_running.get());
        assert!(computer.said.borrow().contains("Updated the service."));
    }
}

#[test]
fn the_whole_command_again_can_change_or_keep_the_credential() {
    let computer = Computer::linux();
    computer.install(to_server(SERVER)).unwrap();
    computer.typed.replace("\n".into());
    computer.install(to_server(SERVER)).unwrap();
    assert_eq!(computer.asked.get(), 1);
    assert_eq!(read(&computer.paths().token()), TOKEN);

    // Another server must never get the credential of this one.
    let other = "https://other.example.com";
    let error = computer.install(to_server(other)).unwrap_err();
    assert!(error.contains("not a credential"), "{error}");
    assert!(read(&computer.paths().options()).contains(SERVER));

    computer.leave_unsent();
    computer.typed.replace("nkc_another\n".into());
    computer.install(to_server(other)).unwrap();
    assert_eq!(read(&computer.paths().token()), "nkc_another");
    assert!(read(&computer.paths().options()).contains(other));
    let said = computer.said.borrow();
    assert!(said.contains("has to be one of the same home"), "{said}");
}

#[test]
fn nothing_is_changed_before_everything_is_known() {
    let refuse = |change: &dyn Fn(&Computer), options: Options, expected: &str| {
        let computer = Computer::linux();
        change(&computer);
        let error = computer.install(options).unwrap_err();
        assert!(error.contains(expected), "{error}");
        assert_eq!(computer.files(), [""; 0]);
        let calls = computer.state.calls.borrow();
        let only_questions = ["id -u", "systemctl --version"];
        assert!(calls.iter().all(|call| only_questions.contains(&&**call)));
    };
    let no_change = |_: &Computer| ();
    refuse(&no_change, Options::default(), "--server-url");
    refuse(
        &no_change,
        to_server("http://192.0.2.10"),
        "--allow-insecure-server",
    );
    let type_nonsense = |computer: &Computer| drop(computer.typed.replace("a b".into()));
    refuse(&type_nonsense, to_server(SERVER), "not a credential");
    let no_root = |computer: &Computer| computer.state.user.set("1000\n");
    refuse(&no_root, to_server(SERVER), "sudo");
    let old = |computer: &Computer| computer.state.systemd.set("systemd 241 (241)");
    refuse(&old, to_server(SERVER), "systemd 247 or later");
    let other_init = |computer: &Computer| {
        fs::remove_dir(computer.root.path().join("run/systemd/system")).unwrap();
    };
    refuse(&other_init, to_server(SERVER), "does not use systemd");
}

#[test]
fn a_failed_installation_leaves_nothing_but_older_readings() {
    for (computer, broken) in [
        (Computer::linux(), "systemctl enable"),
        (Computer::linux(), "systemctl start"),
        (Computer::mac(), "chown"),
        (Computer::mac(), "launchctl bootstrap"),
    ] {
        computer.state.broken.replace(broken);
        let error = computer.install(to_server(SERVER)).unwrap_err();
        assert!(error.contains("is broken"), "{error}");
        assert!(error.contains("Nothing was installed."), "{error}");
        assert_eq!(computer.files(), [""; 0], "{broken}");
        assert!(!computer.paths().data.exists());
        assert!(!computer.paths().config.exists());

        let unsent = computer.leave_unsent();
        computer.install(to_server(SERVER)).unwrap_err();
        assert_eq!(read(&unsent).lines().count(), 2);
        assert_eq!(computer.files().len(), 1);
    }
}

#[test]
fn what_cannot_be_undone_is_named() {
    let computer = Computer::linux();
    computer.install(to_server(SERVER)).unwrap();
    computer.state.broken.replace("systemctl disable");
    let error = computer.uninstall(false).unwrap_err();
    assert!(
        error.contains("could not be removed: the service"),
        "{error}"
    );
    // It can be repeated.
    computer.state.broken.replace("");
    computer.uninstall(false).unwrap();
    assert_eq!(computer.files(), [""; 0]);
}

#[test]
fn a_failed_update_starts_the_collector_again() {
    let computer = Computer::linux();
    computer.install(to_server(SERVER)).unwrap();
    let unsent = computer.leave_unsent();
    computer.state.broken.replace("systemctl enable");
    let error = computer.install(Options::default()).unwrap_err();
    assert!(error.contains("The update is not complete"), "{error}");
    assert!(computer.state.is_running.get());
    assert_eq!(read(&computer.paths().token()), TOKEN);
    assert_eq!(read(&unsent).lines().count(), 2);
}

#[test]
fn removing_keeps_what_was_not_sent() {
    for computer in Computer::both() {
        computer.install(to_server(SERVER)).unwrap();
        // Until the end, it is only in the memory of the collector.
        let unsent = computer.paths().data.join("spool/1.jsonl");
        computer.state.spool_file.replace(Some(unsent.clone()));
        computer.uninstall(false).unwrap();
        assert_eq!(read(&unsent).lines().count(), 2);
        assert_eq!(computer.files().len(), 1);
        let said = computer.said.borrow().clone();
        assert!(said.contains("2 readings have not been sent"), "{said}");
        assert!(!computer.state.is_running.get());

        // A later installation goes on with them.
        computer.install(to_server(SERVER)).unwrap();
        assert_eq!(read(&unsent).lines().count(), 2);
        computer.uninstall(true).unwrap();
        assert_eq!(computer.files(), [""; 0]);
    }
}

#[test]
fn removing_deletes_everything_if_all_was_sent() {
    for computer in Computer::both() {
        computer.install(to_server(SERVER)).unwrap();
        let data = &computer.paths().data;
        fs::create_dir_all(data.join("spool")).unwrap();
        fs::write(data.join("device.json"), "{}").unwrap();
        computer.uninstall(false).unwrap();
        assert_eq!(computer.files(), [""; 0]);
        assert!(!data.exists() && !computer.paths().config.exists());
    }
}

#[test]
fn readings_that_cannot_be_counted_are_kept() {
    let computer = Computer::linux();
    computer.install(to_server(SERVER)).unwrap();
    // A directory in its place stands for a bad sector.
    let damaged = computer.paths().data.join("spool/1.jsonl");
    fs::create_dir_all(&damaged).unwrap();
    computer.uninstall(false).unwrap();
    assert!(damaged.exists());
}

#[test]
fn the_private_directory_of_systemd_is_deleted_with_its_link() {
    let computer = Computer::linux();
    computer.install(to_server(SERVER)).unwrap();
    let data = &computer.paths().data;
    let private = data.with_file_name("private").join("nichikon-collector");
    fs::create_dir_all(private.join("spool")).unwrap();
    std::os::unix::fs::symlink("private/nichikon-collector", data).unwrap();
    let file = computer.leave_unsent();
    computer.uninstall(false).unwrap();
    assert!(file.exists());
    computer.install(to_server(SERVER)).unwrap();
    computer.uninstall(true).unwrap();
    assert!(!private.exists() && !data.is_symlink());
}

#[test]
fn the_log_tells_whether_it_works() {
    for (log, expected) in [
        (
            "ERROR the server refused the credential; it may be mistyped",
            "refused the credential",
        ),
        (
            "ERROR the collector needs UDP port 3610 for itself",
            "another program",
        ),
        (
            "WARN cannot connect to the server error=refused",
            "  WARN cannot connect to the server",
        ),
        ("", "no connection so far"),
    ] {
        let computer = Computer::linux();
        computer.state.log.replace(log);
        let error = computer.install(to_server(SERVER)).unwrap_err();
        assert!(error.contains(expected), "{error}");
        assert!(error.contains("service is installed"), "{error}");
        assert!(computer.state.is_running.get());
    }
}

#[test]
fn the_status_shows_the_end_of_the_log() {
    let computer = Computer::linux();
    assert!(status(&*computer.system).contains("not installed"));
    computer.install(to_server(SERVER)).unwrap();
    computer.leave_unsent();
    let text = status(&*computer.system);
    for expected in [
        "Service:     running",
        "Server:      https://example.com",
        "Connection:  connected",
        "Not sent:    2 readings",
        "journalctl -u nichikon-collector",
        "  INFO connected to the server",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    computer
        .state
        .log
        .replace("connected to the server\nlost the connection to the server");
    assert!(status(&*computer.system).contains("Connection:  not connected"));
}
