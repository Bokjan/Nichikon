//! Linux and macOS with a directory in the place of `/`, and commands that only pretend.

use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use super::linux::Linux;
use super::macos::MacOs;
use super::*;

const TOKEN: &str = "nkc_made-up";
const SERVER: &str = "https://example.com";
const OTHER: &str = "https://other.example.com";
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
    /// Somebody presses Ctrl-C.
    is_interrupted: Cell<bool>,
}

/// What its commands do.
struct Pretended {
    calls: RefCell<Vec<String>>,
    /// The command that begins like this fails.
    broken: RefCell<&'static str>,
    log: RefCell<&'static str>,
    /// Where the collector writes this.
    log_file: RefCell<PathBuf>,
    user: Cell<&'static str>,
    systemd: Cell<&'static str>,
    is_running: Cell<bool>,
    /// What is broken instead after the first failure.
    breaks_next: Cell<Option<&'static str>>,
    /// What the collector writes when it is stopped: this file.
    spool_file: RefCell<Option<PathBuf>>,
}

impl Pretended {
    fn run(&self, command: &[&str]) -> Outcome<String> {
        let line = command.join(" ");
        self.calls.borrow_mut().push(line.clone());
        let broken = *self.broken.borrow();
        if !broken.is_empty() && line.starts_with(broken) {
            if let Some(next) = self.breaks_next.take() {
                self.broken.replace(next);
            }
            return Err(format!("{broken} is broken"));
        }
        let is_one_of = |starts: &[&str]| starts.iter().any(|start| line.starts_with(start));
        if is_one_of(&["systemctl start", "launchctl bootstrap"]) {
            self.is_running.set(true);
            let path = self.log_file.borrow();
            // Made by systemd on Linux.
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut log = LogFile::new(path.clone());
            log.write_all(self.log.borrow().as_bytes()).unwrap();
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
            "var/log",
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
            breaks_next: Cell::new(None),
            spool_file: RefCell::default(),
        });
        let pretend = Rc::clone(&state);
        let system = system(root.path(), Box::new(move |command| pretend.run(command)));
        state.log_file.replace(system.paths().log.clone());
        Self {
            system,
            root,
            state,
            said: RefCell::default(),
            typed: RefCell::new(format!("{TOKEN}\n")),
            asked: Cell::new(0),
            is_interrupted: Cell::new(false),
        }
    }

    fn linux() -> Self {
        Self::new(|root, run| Box::new(Linux::within(root, run)))
    }

    fn mac() -> Self {
        Self::new(|root, run| Box::new(MacOs::within(root, run)))
    }

    fn both() -> [Self; 2] {
        [Self::linux(), Self::mac()]
    }

    fn install(&self, options: Options) -> Outcome {
        self.install_from(&self.root.path().join("download"), options)
    }

    fn install_from(&self, source: &Path, options: Options) -> Outcome {
        self.state.calls.borrow_mut().clear();
        self.said.borrow_mut().clear();
        self.asked.set(0);
        Installation {
            system: &*self.system,
            source,
            ask: &|question| {
                self.say(question);
                self.asked.set(self.asked.get() + 1);
                Ok(self.typed.borrow().clone())
            },
            say: &|text| self.say(text),
            hold: &|| {
                self.state.calls.borrow_mut().push("hold".into());
                Ok(())
            },
            pause: &|time| {
                sleep(time);
                self.is_interrupted.get()
            },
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

    fn settings(&self) -> String {
        read(&self.paths().settings())
    }

    /// Two samples that the collector could not send.
    fn leave_unsent(&self) -> PathBuf {
        let spool = spool::directory(&self.paths().data);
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

/// The files of an installation that works.
const ON_LINUX: [&str; 4] = [
    "etc/nichikon-collector/settings",
    "etc/systemd/system/nichikon-collector.service",
    "usr/local/bin/nichikon-collector",
    "var/log/nichikon-collector/collector.log",
];
const ON_MACOS: [&str; 4] = [
    "Library/Application Support/Nichikon Collector/nichikon-collector",
    "Library/Application Support/Nichikon Collector/settings",
    "Library/LaunchDaemons/io.github.bokjan.nichikon-collector.plist",
    "Library/Logs/Nichikon Collector/collector.log",
];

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
    assert_eq!(computer.files(), ON_LINUX);
    assert_eq!(
        *computer.state.calls.borrow(),
        [
            "id -u",
            "systemctl --version",
            "hold",
            "systemctl daemon-reload",
            "systemctl enable nichikon-collector",
            "systemctl start nichikon-collector",
        ]
    );
    let unit = read(
        &computer
            .root
            .path()
            .join("etc/systemd/system/nichikon-collector.service"),
    );
    for line in [
        "ExecStart=/usr/local/bin/nichikon-collector service",
        "LoadCredential=settings:/etc/nichikon-collector/settings",
        "StateDirectory=nichikon-collector",
        "LogsDirectory=nichikon-collector",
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
    assert_eq!(computer.files(), ON_MACOS);
    let root = computer.root.path().display().to_string();
    let calls = computer.state.calls.borrow().join("\n").replace(&root, "");
    let own = "/Library/Application Support/Nichikon Collector";
    assert_eq!(
        calls,
        format!(
            "id -u\n\
             hold\n\
             launchctl print system/io.github.bokjan.nichikon-collector\n\
             chown -h nobody:nobody {own}/data\n\
             chown -h nobody:nobody /Library/Logs/Nichikon Collector\n\
             chown -h root:nobody {own}/settings.new\n\
             launchctl print system/io.github.bokjan.nichikon-collector\n\
             launchctl enable system/io.github.bokjan.nichikon-collector\n\
             launchctl bootstrap system \
             /Library/LaunchDaemons/io.github.bokjan.nichikon-collector.plist"
        )
    );
    assert_eq!(mode(&computer.paths().data), 0o700);
    let plist = read(computer.paths().definition.as_ref().unwrap());
    let program = format!("<string>{own}/nichikon-collector</string>");
    assert!(plist.contains(&program), "{plist}");
}

#[test]
fn a_link_is_not_given_away() {
    let computer = Computer::mac();
    let logs = computer.paths().log_dir();
    std::os::unix::fs::symlink(computer.root.path().join("etc"), logs).unwrap();
    let error = computer.install(to_server(SERVER)).unwrap_err();
    assert!(error.contains("is a link"), "{error}");
    let calls = computer.state.calls.borrow().join("\n");
    assert!(!calls.contains("Logs"), "{calls}");
    assert!(computer.root.path().join("etc/systemd").exists());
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
fn the_credential_is_only_in_a_file_that_others_cannot_read() {
    for (computer, expected) in [(Computer::linux(), 0o600), (Computer::mac(), 0o640)] {
        computer.install(to_server(SERVER)).unwrap();
        // Also after an update that fails and one that works.
        for broken in ["systemctl start", "launchctl bootstrap", ""] {
            computer.state.broken.replace(broken);
            let _ = computer.install(Options::default());
        }
        let paths = computer.paths();
        assert!(computer.settings().contains(TOKEN));
        assert_eq!(mode(&paths.settings()), expected);
        assert_eq!(mode(&paths.program), 0o755);
        let status = status(&*computer.system);
        let calls = computer.state.calls.borrow().join("\n");
        let everything = [computer.said.borrow().clone(), calls, status];
        for text in &everything {
            assert!(!text.contains(TOKEN), "{text}");
        }
        for file in computer.files() {
            let path = computer.root.path().join(&file);
            if path != paths.settings() {
                assert!(!read(&path).contains(TOKEN), "{file}");
            }
        }
    }
}

#[test]
fn an_update_keeps_everything_and_asks_nothing() {
    for computer in Computer::both() {
        let options = Options {
            device_ip: "192.0.2.5".parse().ok(),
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
        let settings = Settings::load(&paths.settings()).unwrap().unwrap();
        assert!(settings.options == options && settings.token.as_deref() == Some(TOKEN));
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
    assert!(computer.settings().contains(TOKEN));

    // Another server must never get the credential of this one.
    let error = computer.install(to_server(OTHER)).unwrap_err();
    assert!(error.contains("not a credential"), "{error}");
    assert!(computer.settings().contains(SERVER));

    computer.leave_unsent();
    computer.typed.replace("nkc_another\n".into());
    computer.install(to_server(OTHER)).unwrap();
    assert_eq!(
        computer.settings(),
        format!("--server-url={OTHER}\n--token=nkc_another\n")
    );
    let said = computer.said.borrow();
    assert!(said.contains("has to be one of the same home"), "{said}");
}

#[test]
fn the_credential_can_come_from_windows_powershell() {
    for input in ["nkc_made-up\n", "\u{feff}nkc_made-up\r\nmore\r\n"] {
        let line = first_line(input.as_bytes()).unwrap();
        assert_eq!(line.trim(), TOKEN);
        assert!(Token::new(&line).is_ok());
    }
}

#[test]
fn address_and_credential_change_together_or_not_at_all() {
    for (new, broken) in [
        (Computer::linux as fn() -> Computer, "systemctl stop"),
        (Computer::linux, "systemctl daemon-reload"),
        (Computer::linux, "systemctl enable"),
        (Computer::linux, "systemctl start"),
        (Computer::mac, "chown -h root"),
        (Computer::mac, "launchctl enable"),
        (Computer::mac, "launchctl bootstrap"),
    ] {
        let computer = new();
        computer.install(to_server(SERVER)).unwrap();
        let settings = computer.settings();
        computer.state.broken.replace(broken);
        computer.typed.replace("nkc_another\n".into());
        computer.install(to_server(OTHER)).unwrap_err();
        assert_eq!(computer.settings(), settings, "{broken}");
        computer.state.broken.replace("");
        computer.install(to_server(OTHER)).unwrap();
        let settings = computer.settings();
        assert!(!settings.contains(SERVER) && !settings.contains(TOKEN));
    }
    // A disk that is full, or anything else that keeps the new file from being written.
    let computer = Computer::linux();
    computer.install(to_server(SERVER)).unwrap();
    let settings = computer.settings();
    let blocked = computer.paths().settings().with_extension("tmp");
    fs::create_dir(&blocked).unwrap();
    computer.typed.replace("nkc_another\n".into());
    computer.install(to_server(OTHER)).unwrap_err();
    assert_eq!(computer.settings(), settings);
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
fn what_cannot_be_removed_is_named_but_the_credential_goes() {
    for broken in ["systemctl stop", "systemctl disable"] {
        let computer = Computer::linux();
        computer.install(to_server(SERVER)).unwrap();
        computer.leave_unsent();
        computer.state.broken.replace(broken);
        let error = computer.uninstall(true).unwrap_err();
        assert!(!computer.paths().settings().exists());
        for left in [
            "could not be removed: the service",
            "usr/local/bin/nichikon-collector",
            "var/log/nichikon-collector",
        ] {
            assert!(error.contains(left), "{error}");
        }
        // It could still be written.
        let is_running = broken.contains("stop");
        assert_eq!(error.contains("var/lib"), is_running, "{error}");
        assert_eq!(computer.paths().data.exists(), is_running);
        // It can be repeated.
        computer.state.broken.replace("");
        computer.uninstall(true).unwrap();
        assert_eq!(computer.files(), [""; 0]);
    }
    // The same after a first installation that failed.
    let computer = Computer::linux();
    computer.state.broken.replace("systemctl daemon-reload");
    let error = computer.install(to_server(SERVER)).unwrap_err();
    assert!(
        error.contains("usr/local/bin/nichikon-collector"),
        "{error}"
    );
    assert!(!computer.paths().settings().exists());
}

#[test]
fn what_an_interruption_has_left_is_removed() {
    for computer in Computer::both() {
        let leave = || {
            for file in computer.paths().leftovers() {
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(&file, TOKEN).unwrap();
            }
        };
        leave();
        computer.uninstall(false).unwrap();
        assert_eq!(computer.files(), [""; 0]);
        assert!(!computer.paths().config.exists());
        leave();
        computer.install(to_server(SERVER)).unwrap();
        assert_eq!(computer.files().len(), 4);
    }
}

#[test]
fn a_failed_update_puts_everything_back() {
    for (new, broken) in [
        (Computer::linux as fn() -> Computer, "systemctl enable"),
        (Computer::mac, "launchctl enable"),
    ] {
        let computer = new();
        computer.install(to_server(SERVER)).unwrap();
        let unsent = computer.leave_unsent();
        let definition = computer.paths().definition.clone().unwrap();
        fs::write(&definition, "of an older version").unwrap();
        fs::write(computer.root.path().join("download"), "program 2").unwrap();
        computer.state.broken.replace(broken);
        computer.state.breaks_next.set(Some(""));
        let error = computer.install(Options::default()).unwrap_err();
        assert!(error.contains("is broken"), "{error}");
        assert!(error.contains("goes on as before"), "{error}");
        assert!(computer.state.is_running.get());
        assert_eq!(read(&computer.paths().program), "program 1");
        assert_eq!(read(&definition), "of an older version");
        assert!(computer.settings().contains(TOKEN));
        assert_eq!(read(&unsent).lines().count(), 2);
        // With the readings, and nothing with a name for the time in between.
        assert_eq!(computer.files().len(), 5);
    }
}

#[test]
fn a_step_that_fails_does_not_keep_the_settings_from_being_put_back() {
    for next in ["systemctl stop", "systemctl daemon-reload"] {
        let computer = Computer::linux();
        computer.install(to_server(SERVER)).unwrap();
        let settings = computer.settings();
        fs::write(computer.root.path().join("download"), "program 2").unwrap();
        computer.typed.replace("nkc_another\n".into());
        // The new settings are there by then.
        computer.state.broken.replace("systemctl start");
        computer.state.breaks_next.set(Some(next));
        let error = computer.install(to_server(OTHER)).unwrap_err();
        assert_eq!(computer.settings(), settings, "{next}");
        assert_eq!(read(&computer.paths().program), "program 1");
        assert!(
            error.contains("not everything could be put back"),
            "{error}"
        );
        assert!(error.contains(&format!("{next} is broken")), "{error}");
        assert!(computer.state.is_running.get());
    }
}

#[test]
fn a_program_that_installs_itself_again_is_left_alone() {
    let computer = Computer::linux();
    computer.install(to_server(SERVER)).unwrap();
    let settings = computer.settings();
    let paths = computer.paths();
    // Nothing can be kept under this name, and nothing is to be taken from there.
    fs::create_dir(paths.old()).unwrap();
    fs::write(paths.old().join("something"), "").unwrap();
    let given = || Options {
        device_ip: "192.0.2.5".parse().ok(),
        ..Options::default()
    };
    computer.state.broken.replace("systemctl start");
    computer.state.breaks_next.set(Some(""));
    let error = computer.install_from(&paths.program, given()).unwrap_err();
    assert!(error.contains("goes on as before"), "{error}");
    assert_eq!(computer.settings(), settings);
    assert_eq!(read(&paths.program), "program 1");

    computer.install_from(&paths.program, given()).unwrap();
    assert!(computer.settings().contains("--device-ip=192.0.2.5"));
}

#[test]
fn a_file_that_cannot_be_written_leaves_everything_as_it_was() {
    for computer in Computer::both() {
        computer.install(to_server(SERVER)).unwrap();
        let settings = computer.settings();
        fs::write(computer.root.path().join("download"), "program 2").unwrap();
        // The service test does the same with a real service.
        fs::create_dir(computer.paths().settings().with_extension("tmp")).unwrap();
        let error = computer.install(Options::default()).unwrap_err();
        assert!(error.contains("cannot store the settings"), "{error}");
        assert!(error.contains("goes on as before"), "{error}");
        assert_eq!(computer.settings(), settings);
        assert_eq!(read(&computer.paths().program), "program 1");
        assert!(computer.state.is_running.get());
        let said = computer.said.borrow();
        for step in ["Stopping the present", "The update failed."] {
            let line = said.lines().find(|line| line.starts_with(step));
            assert!(
                line.is_some_and(|line| line.contains("two minutes")),
                "{said}"
            );
        }
    }
}

#[test]
fn a_collector_that_does_not_run_any_more_is_named() {
    let computer = Computer::linux();
    computer.install(to_server(SERVER)).unwrap();
    computer.state.broken.replace("systemctl start");
    let error = computer.install(Options::default()).unwrap_err();
    assert!(error.contains("It is stopped now"), "{error}");
}

#[test]
fn an_interruption_only_ends_the_check_of_the_connection() {
    let computer = Computer::linux();
    computer.is_interrupted.set(true);
    let error = computer.install(to_server(SERVER)).unwrap_err();
    assert!(error.contains("The service is installed"), "{error}");
    assert!(computer.state.is_running.get());
    assert_eq!(computer.files(), ON_LINUX);
}

#[test]
fn signals_are_noticed_and_do_not_end_the_program() {
    let interrupts = Interrupts::hold().unwrap();
    assert!(!interrupts.pause(Duration::from_millis(10)));
    let own = std::process::id().to_string();
    for signal in ["-HUP", "-TERM", "-INT"] {
        unix::run(&["kill", signal, &own]).unwrap();
    }
    assert!(interrupts.pause(Duration::from_secs(10)));
}

#[test]
fn settings_that_are_not_understood_change_nothing() {
    let computer = Computer::linux();
    computer.install(to_server(SERVER)).unwrap();
    let path = computer.paths().settings();
    let text = computer.settings() + "--from-the-future=1\n";
    fs::write(&path, &text).unwrap();
    let error = computer.install(Options::default()).unwrap_err();
    for expected in [&*path.to_string_lossy(), "line 3"] {
        assert!(error.contains(expected), "{error}");
    }
    assert_eq!(computer.settings(), text);
    assert!(computer.state.is_running.get());
    computer.uninstall(false).unwrap();
    assert_eq!(computer.files(), [""; 0]);
}

#[test]
fn removing_keeps_what_was_not_sent() {
    for computer in Computer::both() {
        computer.install(to_server(SERVER)).unwrap();
        // Until the end, it is only in the memory of the collector.
        let unsent = spool::directory(&computer.paths().data).join("1.jsonl");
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
        fs::create_dir_all(spool::directory(data)).unwrap();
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
    let damaged = spool::directory(&computer.paths().data).join("1.jsonl");
    fs::create_dir_all(&damaged).unwrap();
    computer.uninstall(false).unwrap();
    assert!(damaged.exists());
}

#[test]
fn the_private_directories_of_systemd_are_deleted_with_their_links() {
    let computer = Computer::linux();
    let link = |dir: &Path| {
        let private = dir.with_file_name("private").join("nichikon-collector");
        fs::create_dir_all(&private).unwrap();
        std::os::unix::fs::symlink("private/nichikon-collector", dir).unwrap();
        private
    };
    let (data, logs) = (&computer.paths().data, computer.paths().log_dir());
    let (private, private_logs) = (link(data), link(logs));
    computer.install(to_server(SERVER)).unwrap();
    // As after a week of trouble.
    for number in 1..=3 {
        fs::write(logs.join(format!("collector.{number}.log")), "").unwrap();
    }
    let file = computer.leave_unsent();
    computer.uninstall(false).unwrap();
    assert!(file.exists());
    assert!(!private_logs.exists() && !logs.is_symlink());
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
        "/var/log/nichikon-collector/collector.log",
        "journalctl -u nichikon-collector",
        "  INFO connected to the server",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    let mut log = LogFile::new(computer.paths().log.clone());
    writeln!(log, "lost the connection to the server").unwrap();
    assert!(status(&*computer.system).contains("Connection:  not connected"));
}
