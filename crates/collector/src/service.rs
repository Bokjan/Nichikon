//! Makes a service of the program that starts with the computer, updates it and removes it again.
//!
//! The steps are the same everywhere and are in this file. What differs between Linux, macOS and
//! Windows is behind [`System`].
//!
//! | | Linux | macOS | Windows |
//! |---|---|---|---|
//! | Service | systemd | launchd | service manager |
//! | Runs as | a user that exists only while it runs | `nobody` | an account of its own |

#[cfg(any(target_os = "linux", all(test, unix)))]
mod linux;
mod log_file;
#[cfg(any(target_os = "macos", all(test, unix)))]
mod macos;
mod options;
#[cfg(all(test, unix))]
mod tests;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::cell::{OnceCell, RefCell};
use std::env;
use std::fmt::Display;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Output, Stdio};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

use tracing::Level;

pub use self::options::Options;
use self::options::Settings;
use crate::config::Token;
use crate::program::{self, PORT_IN_USE, Shutdown};
use crate::spool::{self, count_waiting};
use crate::uplink::{CONNECTED, LOST, REFUSED, REJECTED, REPLACED, UNREACHABLE};
use log_file::LogFile;

#[cfg(target_os = "linux")]
use linux::Linux as ThisSystem;
#[cfg(target_os = "macos")]
use macos::MacOs as ThisSystem;
#[cfg(windows)]
use windows::Windows as ThisSystem;

/// How long to wait for the connection after the start. The first attempt is made at once, but the
/// network or a slow disk can take a while.
const PATIENCE: Duration = Duration::from_secs(30);

/// How long a command of the system may take. systemd itself gives up after 90 seconds for a stop, and
/// waits for the network before a start.
const COMMAND_LIMIT: Duration = Duration::from_secs(180);

/// Shown before what can take that long. Ctrl-C has no effect meanwhile.
const LEAVE_OPEN: &str = "This can take up to two minutes. Leave this window open.";

// What can be done with the service. No text for `--help`, which would take the place of the one about
// the whole program.
#[derive(clap::Subcommand)]
pub enum Action {
    /// Install the collector as a service, or update it. Asks for the credential if necessary
    Install {
        #[command(flatten)]
        options: Options,

        /// Read the credential from the first line of the standard input instead of asking for it
        #[arg(long)]
        token_stdin: bool,
    },
    /// Remove the service. Readings that have not been sent are kept
    Uninstall {
        /// Delete the readings that have not been sent as well
        #[arg(long)]
        delete_data: bool,
    },
    /// Show whether the service runs, and the end of its log
    Status,
    /// What the system starts
    #[command(hide = true)]
    Service,
}

/// An error is a text for whoever sits at the terminal.
type Outcome<T = ()> = Result<T, String>;

/// Names what failed.
fn attempt<T>(what: impl Display, result: Result<T, impl Display>) -> Outcome<T> {
    result.map_err(|error| format!("cannot {what}: {error}"))
}

/// Where everything is.
#[derive(Debug, Clone)]
struct Paths {
    program: PathBuf,
    /// What tells the system about the service, if that is a file.
    definition: Option<PathBuf>,
    /// Directory of the settings, which the service can only read.
    config: PathBuf,
    /// Directory of the collector itself, which the service can write.
    data: PathBuf,
    /// The newest file of the log, in a directory of its own.
    log: PathBuf,
}

impl Paths {
    /// The settings with the credential.
    fn settings(&self) -> PathBuf {
        self.config.join("settings")
    }

    fn log_dir(&self) -> &Path {
        self.log.parent().unwrap_or(&self.log)
    }

    /// The new program beside the old one, until it takes its place.
    fn staged(&self) -> PathBuf {
        self.program.with_extension("new")
    }

    /// The old program, until the new one runs.
    fn old(&self) -> PathBuf {
        self.program.with_extension("old")
    }

    /// Files that can only be there after an interruption.
    fn leftovers(&self) -> Vec<PathBuf> {
        let settings = self.settings();
        let files = [
            Some(&self.program),
            Some(&settings),
            self.definition.as_ref(),
        ];
        let names = |file: &PathBuf| ["tmp", "new", "old"].map(|end| file.with_extension(end));
        files.into_iter().flatten().flat_map(names).collect()
    }

    /// Samples on the disk that have not been sent.
    fn unsent(&self) -> io::Result<usize> {
        count_waiting(&spool::directory(&self.data))
    }
}

/// How a system deals with services. Everything can be repeated without harm.
trait System {
    fn paths(&self) -> &Paths;
    /// Whether this can work at all: the rights, and what the system needs to have.
    fn check(&self) -> Outcome;
    /// Whether the system knows the service.
    fn is_registered(&self) -> bool;
    /// Says how the service is, in a word or two.
    fn state(&self) -> String;
    /// Ends the service and waits until it has written everything to the disk.
    fn stop(&self) -> Outcome;
    /// Makes the service known, to be started with the computer, and prepares its directories.
    fn register(&self, options: &Options) -> Outcome;
    /// Lets only the service read a file that nobody can read so far.
    fn entrust(&self, file: &Path) -> Outcome;
    /// Puts back what `register` has changed apart from the file of the definition, which is the former
    /// one again.
    fn revert(&self, _: &Options) -> Outcome {
        Ok(())
    }
    fn start(&self) -> Outcome;
    /// Undoes `register`, except for the directories.
    fn unregister(&self) -> Outcome;
    /// Deletes the program, which may be the one that is running. Gives a remark if there is one.
    fn remove_program(&self) -> io::Result<Option<String>> {
        remove_file(&self.paths().program).map(|()| None)
    }
    /// Deletes a directory that the service could write, with everything in it.
    fn remove_dir(&self, dir: &Path) -> io::Result<()> {
        ignore_missing(fs::remove_dir_all(dir))
    }
    /// Deletes the directories that are empty now.
    fn tidy(&self) {
        let _ = fs::remove_dir(&self.paths().config);
    }
    /// How to see the log.
    fn log_command(&self) -> String;
    /// Where the system itself says why it cannot start the service.
    fn system_log_command(&self) -> Option<&str> {
        None
    }
}

/// Does what the command line asks for.
pub fn perform(action: Action) -> ExitCode {
    let system = ThisSystem::new();
    // Unlike `println!`, without an end in panic if nobody reads it any more.
    let say = |text: &str| drop(writeln!(io::stdout(), "{text}"));
    let result = match action {
        Action::Install {
            options,
            token_stdin,
        } => env::current_exe()
            .map_err(|error| format!("cannot find this program: {error}"))
            .and_then(|source| {
                let ask = if token_stdin { read_line } else { prompt };
                let interrupts = OnceCell::new();
                Installation {
                    system: &system,
                    source: &source,
                    ask: &ask,
                    say: &say,
                    hold: &|| {
                        let held = attempt("ignore Ctrl-C", Interrupts::hold())?;
                        let _ = interrupts.set(held);
                        Ok(())
                    },
                    pause: &|time| match interrupts.get() {
                        Some(interrupts) => interrupts.pause(time),
                        None => false,
                    },
                    patience: PATIENCE,
                }
                .run(options)
            }),
        Action::Uninstall { delete_data } => attempt("ignore Ctrl-C", Interrupts::hold())
            .and_then(|_held| uninstall(&system, delete_data, &say)),
        Action::Status => {
            say(&status(&system));
            Ok(())
        }
        Action::Service => return serve(&system),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("\nError: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Keeps Ctrl-C and the like from ending the program between two steps that belong together.
struct Interrupts {
    runtime: tokio::runtime::Runtime,
    asked: RefCell<Shutdown>,
}

impl Interrupts {
    /// From now on until the end of the program, they are only noticed.
    fn hold() -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let context = runtime.enter();
        let asked = RefCell::new(program::signals()?);
        // The end of the terminal, for example because a connection is lost. On Windows, it is among
        // the others, but only delays the end for a few seconds.
        #[cfg(unix)]
        let _ = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())?;
        drop(context);
        Ok(Self { runtime, asked })
    }

    /// Waits for this time, or until somebody has asked for the end, also before. Says whether.
    fn pause(&self, time: Duration) -> bool {
        let mut asked = self.asked.borrow_mut();
        self.runtime
            .block_on(async { tokio::time::timeout(time, asked.as_mut()).await })
            .is_ok()
    }
}

/// Runs a command, but not for ever, since Ctrl-C has no effect meanwhile.
fn output_of(mut command: tokio::process::Command, limit: Duration) -> io::Result<Output> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        // Unlike that of the standard library, it would have our input.
        let output = command.stdin(Stdio::null()).kill_on_drop(true).output();
        tokio::time::timeout(limit, output).await.map_err(|_| {
            let text = format!("no answer within {} seconds", limit.as_secs());
            io::Error::new(io::ErrorKind::TimedOut, text)
        })?
    })
}

/// Asks at the terminal, also if the standard input is something else. Nothing is shown.
fn prompt(question: &str) -> io::Result<String> {
    rpassword::prompt_password(question)
}

fn read_line(_: &str) -> io::Result<String> {
    first_line(io::stdin().lock())
}

/// Without a byte order mark, which Windows PowerShell puts before what it sends to a program if the
/// terminal uses UTF-8.
fn first_line(mut input: impl BufRead) -> io::Result<String> {
    let mut line = String::new();
    input.read_line(&mut line)?;
    Ok(line.trim_start_matches('\u{feff}').to_owned())
}

/// One run of `install`.
struct Installation<'a> {
    system: &'a dyn System,
    /// The program to install.
    source: &'a Path,
    /// Gives the credential.
    ask: &'a dyn Fn(&str) -> io::Result<String>,
    say: &'a dyn Fn(&str),
    /// From now on, Ctrl-C must not end the program.
    hold: &'a dyn Fn() -> Outcome,
    /// Waits. Says whether somebody has pressed Ctrl-C.
    pause: &'a dyn Fn(Duration) -> bool,
    /// How long to wait for the connection.
    patience: Duration,
}

/// What an update replaces, to put it back. The old program is beside the new one.
struct Former {
    /// Whether the program is replaced. It is not if it installs itself again with other settings.
    has_program: bool,
    settings: Option<Settings>,
    definition: Option<Vec<u8>>,
}

impl Installation<'_> {
    fn run(&self, given: Options) -> Outcome {
        let system = self.system;
        let paths = system.paths();
        system.check()?;

        // Nothing is changed until everything is known.
        let had_data = paths.data.exists();
        let stored = Settings::load(&paths.settings());
        let stored = attempt(format!("read {}", paths.settings().display()), stored)?;
        let is_update = stored.is_some() || system.is_registered();
        let is_itself = fs::canonicalize(self.source)
            .is_ok_and(|source| fs::canonicalize(&paths.program).is_ok_and(|path| path == source));
        let former = Former {
            has_program: !is_itself,
            settings: stored.clone(),
            definition: paths
                .definition
                .as_ref()
                .and_then(|path| fs::read(path).ok()),
        };
        let Settings { options, token } = stored.unwrap_or_default();
        let is_same_server = given.server_url.is_none() || given.server_url == options.server_url;
        let is_asked = given.server_url.is_some() || token.is_none();
        let options = given.over(options);
        let server = options.server_url.as_ref().ok_or(
            "the first installation needs --server-url; the settings of your home on the server \
             show the complete command",
        )?;
        server
            .check_protection(options.allow_insecure_server)
            .map_err(|error| error.to_string())?;
        // The credential of one server must never get to another one.
        let token = token.filter(|_| is_same_server);
        let token = if is_asked {
            Some(self.credential(token)?)
        } else {
            token
        };
        let settings = Settings {
            options: options.clone(),
            token,
        };

        (self.hold)()?;
        let mut is_changed = false;
        let result = self.prepare(!is_itself).and_then(|()| {
            is_changed = true;
            self.replace(!is_itself, &settings)
        });
        let since = match result {
            Ok(since) => since,
            Err(error) if is_update => {
                return Err(self.put_back(&error, is_changed.then_some(&former)));
            }
            Err(error) => {
                let mut left = remove(system, system.stop(), &|_| ());
                // Not the readings of an earlier installation.
                if !had_data && let Err(error) = system.remove_dir(&paths.data) {
                    left.push(format!("{} ({error})", paths.data.display()));
                }
                system.tidy();
                return Err(if left.is_empty() {
                    format!("{error}\nNothing was installed.")
                } else {
                    format!("{error}\n{}", left_behind(&left))
                });
            }
        };
        for file in paths.leftovers() {
            // The next update tries it again.
            let _ = remove_file(&file);
        }
        (self.say)(&format!(
            "{} the service. Connecting to {server} ...",
            if is_update { "Updated" } else { "Installed" }
        ));
        self.wait(&options, since)
    }

    /// Asks for the credential. The present one can be kept if there is one.
    fn credential(&self, present: Option<String>) -> Outcome<String> {
        let unsent = self.system.paths().unsent();
        if !matches!(unsent, Ok(0)) {
            (self.say)(
                "This computer still has readings that were not sent. They will be sent with the \
                 credential you enter now, so it has to be one of the same home.",
            );
        }
        let question = if present.is_some() {
            "Credential (it stays invisible; only Enter keeps the present one): "
        } else {
            "Credential (it stays invisible while you paste it; then press Enter): "
        };
        let answer = attempt("read the credential", (self.ask)(question))?;
        let answer = answer.trim();
        if answer.is_empty()
            && let Some(present) = present
        {
            return Ok(present);
        }
        Token::new(answer).map_err(|_| {
            "this is not a credential. Copy it again from the settings of your home, and run the \
             same command once more. Nothing was changed."
        })?;
        Ok(answer.to_owned())
    }

    /// Puts the new program beside the old one if there is one, and stops the service.
    fn prepare(&self, is_new: bool) -> Outcome {
        let paths = self.system.paths();
        if is_new {
            let copy = || {
                create_parent(&paths.program)?;
                write_file(&paths.staged(), &fs::read(self.source)?, 0o755)
            };
            attempt(format!("write {}", paths.staged().display()), copy())?;
            attempt("keep the old program", keep(&paths.program, &paths.old()))?;
        }
        if self.system.is_registered() {
            (self.say)(&format!("Stopping the present service. {LEAVE_OPEN}"));
        }
        self.system.stop()
    }

    /// Changes the system. Gives the position in the log where the new service begins.
    fn replace(&self, is_new: bool, settings: &Settings) -> Outcome<u64> {
        let system = self.system;
        let paths = system.paths();
        if is_new {
            let replaced = replace_program(&paths.staged(), &paths.program);
            attempt(format!("replace {}", paths.program.display()), replaced)?;
        }
        system.register(&settings.options)?;
        store(system, settings)?;
        let since = log_file::size(&paths.log);
        (self.say)(&format!("Starting the service. {LEAVE_OPEN}"));
        system.start()?;
        Ok(since)
    }

    /// Goes on with the old service after an update that failed. `former` is what was there, unless
    /// nothing has been changed. Gives the text for the user.
    fn put_back(&self, error: &str, former: Option<&Former>) -> String {
        let system = self.system;
        let paths = system.paths();
        (self.say)(&format!(
            "The update failed. Going back to what was there before. {LEAVE_OPEN}"
        ));
        let restored = former.map_or(Ok(()), |former| self.restore(former));
        // In any case: better a mixture than none. Address and credential always fit together.
        let state = match (restored, system.start()) {
            (Ok(()), Ok(())) => {
                for file in paths.leftovers() {
                    let _ = remove_file(&file);
                }
                "The update failed, and the collector goes on as before.".into()
            }
            (Err(error), Ok(())) => {
                format!(
                    "The update failed. The collector runs, but not everything could be put back: \
                     {error}."
                )
            }
            (_, Err(error)) => format!(
                "The update failed, and the collector could not be started again: {error}. It is \
                 stopped now."
            ),
        };
        format!(
            "{error}\n{state} Readings that have not been sent are kept. Run the same command \
             again when the cause is gone."
        )
    }

    /// Tries every step, also after one that fails: each of them is better than nothing.
    fn restore(&self, former: &Former) -> Outcome {
        let system = self.system;
        let paths = system.paths();
        let program = || {
            if !former.has_program || !paths.old().exists() {
                return Ok(());
            }
            let replaced = replace_program(&paths.old(), &paths.program);
            attempt("put the old program back", replaced)
        };
        // What is still the same is left alone. It may be the very file that cannot be written.
        let definition = || match (&paths.definition, &former.definition) {
            (Some(path), Some(content)) if fs::read(path).ok().as_ref() != Some(content) => {
                let written = write_file(path, content, 0o644);
                attempt(format!("write {}", path.display()), written)
            }
            _ => Ok(()),
        };
        let settings = || match &former.settings {
            Some(settings) if !is_stored(paths, settings) => store(system, settings),
            _ => Ok(()),
        };
        let options = former.settings.as_ref().map(|settings| &settings.options);
        let results = [
            // The new one may run already, or be about to.
            system.stop(),
            program(),
            definition(),
            settings(),
            system.revert(options.unwrap_or(&Options::default())),
        ];
        let errors: Vec<_> = results.into_iter().filter_map(Result::err).collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    /// Finds out from the log whether it works.
    fn wait(&self, options: &Options, since: u64) -> Outcome {
        if options.log_level() < Level::INFO {
            (self.say)("With this log level, the connection cannot be checked.");
            return Ok(());
        }
        let give_up = Instant::now() + self.patience;
        let mut log = String::new();
        while Instant::now() < give_up {
            if (self.pause)(Duration::from_millis(500).min(self.patience / 10)) {
                return Err(
                    "the check of the connection was interrupted. The service is installed and \
                     goes on."
                        .into(),
                );
            }
            log = log_file::read(&self.system.paths().log, Some(since)).unwrap_or(log);
            match Finding::latest(&log) {
                Some(Finding::Connected) => {
                    (self.say)(
                        "Connected. The collector is running, and starts by itself with this \
                         computer. You can close this window.",
                    );
                    return Ok(());
                }
                Some(Finding::Refused) => {
                    return Err(
                        "the server refused the credential. The service is installed, but cannot \
                         send anything. Run the same command again with the right credential."
                            .into(),
                    );
                }
                Some(Finding::NoPort) => {
                    return Err(
                        "another program on this computer uses the UDP port of ECHONET Lite, for \
                         example Home Assistant or a collector that was started by hand. Stop \
                         it. The service is installed and keeps trying."
                            .into(),
                    );
                }
                Some(Finding::NotConnected) | None => {}
            }
        }
        Err(format!(
            "no connection so far. The service is installed and keeps trying. The end of its \
             log:\n{}\nSee more with: {}",
            last_lines(&log),
            log_commands(self.system)
        ))
    }
}

/// Keeps the program under another name, so that there is always one in its place.
fn keep(program: &Path, old: &Path) -> io::Result<()> {
    remove_file(old)?;
    if !program.exists() {
        return Ok(());
    }
    // Without another copy on the disk, where that is possible.
    fs::hard_link(program, old).or_else(|_| fs::copy(program, old).map(drop))
}

/// Whether these are the present settings.
fn is_stored(paths: &Paths, settings: &Settings) -> bool {
    Settings::load(&paths.settings()).is_ok_and(|stored| stored.as_ref() == Some(settings))
}

/// Writes the settings with the credential: all of them, or nothing.
fn store(system: &dyn System, settings: &Settings) -> Outcome {
    let path = system.paths().settings();
    let staged = path.with_extension("new");
    // Empty at first, so that nobody can read it before it belongs to the service.
    attempt("store the settings", write_file(&staged, b"", 0o600))?;
    system.entrust(&staged)?;
    let store = || {
        let mut file = OpenOptions::new().write(true).open(&staged)?;
        file.write_all(settings.to_text().as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&staged, &path)
    };
    attempt("store the settings", store())
}

/// Moves the new program to its place. On Windows, the old one can be locked for a moment after its
/// service has ended.
fn replace_program(staged: &Path, program: &Path) -> io::Result<()> {
    let mut attempts = 0;
    loop {
        match fs::rename(staged, program) {
            Err(_) if cfg!(windows) && attempts < 20 => sleep(Duration::from_millis(500)),
            result => return result,
        }
        attempts += 1;
    }
}

/// Removes the service.
fn uninstall(system: &dyn System, delete_data: bool, say: &dyn Fn(&str)) -> Outcome {
    let paths = system.paths();
    system.check()?;
    if system.is_registered() {
        say(&format!("Stopping the service. {LEAVE_OPEN}"));
    }
    // Before anything is removed. What is still in memory is on the disk afterwards.
    let stopped = system.stop();
    let is_stopped = stopped.is_ok();
    let unsent = paths.unsent();
    let mut left = remove(system, stopped, say);
    if !is_stopped {
        if paths.data.exists() {
            left.push(paths.data.display().to_string());
        }
    } else if delete_data || matches!(unsent, Ok(0)) {
        if let Err(error) = system.remove_dir(&paths.data) {
            left.push(format!("{} ({error})", paths.data.display()));
        }
    } else {
        let count = unsent.map_or("Some".into(), |count| count.to_string());
        say(&format!(
            "{count} readings have not been sent yet. They are kept in {} and will be sent if you \
             install the collector again. Otherwise delete that folder.",
            paths.data.display()
        ));
    }
    // Contains the data on some systems.
    system.tidy();
    if left.is_empty() {
        say("The collector was removed.");
        Ok(())
    } else {
        Err(left_behind(&left))
    }
}

/// Removes everything but the data, after the service was stopped or not. Gives what is left.
fn remove(system: &dyn System, stopped: Outcome, say: &dyn Fn(&str)) -> Vec<String> {
    let paths = system.paths();
    let mut left = Vec::new();
    // First of all, and in any case: the credential.
    let mut files = vec![paths.settings()];
    files.extend(paths.leftovers());
    for file in files {
        if let Err(error) = remove_file(&file) {
            left.push(format!("{} ({error})", file.display()));
        }
    }
    if let Err(error) = stopped.and_then(|()| system.unregister()) {
        // Without its program, the system would try to start it for ever. The next attempt needs both.
        left.push(format!("the service ({error})"));
        let others = [paths.program.as_path(), paths.log_dir()];
        let others = others.iter().filter(|path| path.exists());
        left.extend(others.map(|path| path.display().to_string()));
        return left;
    }
    match system.remove_program() {
        Ok(remark) => remark.iter().for_each(|remark| say(remark)),
        Err(error) => left.push(format!("{} ({error})", paths.program.display())),
    }
    if let Err(error) = system.remove_dir(paths.log_dir()) {
        left.push(format!("{} ({error})", paths.log_dir().display()));
    }
    left
}

fn left_behind(left: &[String]) -> String {
    format!(
        "this could not be removed: {}.\nRun the same command again when the cause is gone.",
        left.join(", ")
    )
}

/// How to see the log, and that of the system if there is one.
fn log_commands(system: &dyn System) -> String {
    let own = system.log_command();
    match system.system_log_command() {
        Some(other) => format!("{own}\nIf it does not start at all: {other}"),
        None => own,
    }
}

/// Describes the service.
fn status(system: &dyn System) -> String {
    let paths = system.paths();
    let settings = Settings::load(&paths.settings());
    if !system.is_registered() && matches!(settings, Ok(None)) {
        let mut text = "The collector is not installed on this computer.".to_owned();
        if let Ok(count @ 1..) = paths.unsent() {
            text += &format!(
                "\n{count} readings were not sent. They are in {}.",
                paths.data.display()
            );
        }
        return text;
    }
    let server = match settings {
        Ok(Some(settings)) => settings.options.server_url.map(|server| server.to_string()),
        _ => None,
    };
    let server = server.unwrap_or("not known".into());
    let unsent = match paths.unsent() {
        Ok(count) => format!("{count} readings"),
        Err(error) => format!("not known ({error})"),
    };
    let (connection, log) = match log_file::read(&paths.log, None) {
        Ok(log) => (
            match Finding::latest(&log) {
                Some(Finding::Connected) => "connected",
                Some(_) => "not connected",
                None => "not known",
            },
            last_lines(&log),
        ),
        Err(error) => ("not known", format!("  cannot be read: {error}")),
    };
    format!(
        "Collector {}\n\
         Service:     {}\n\
         Server:      {server}\n\
         Connection:  {connection}\n\
         Not sent:    {unsent}\n\
         Log:         {}\n\
         \n\
         {log}",
        env!("CARGO_PKG_VERSION"),
        system.state(),
        log_commands(system),
    )
}

/// What the log says about the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Finding {
    Connected,
    Refused,
    NoPort,
    NotConnected,
}

impl Finding {
    fn latest(log: &str) -> Option<Self> {
        let find = |line: &str| {
            let has = |text| line.contains(text);
            if has(CONNECTED) {
                Some(Self::Connected)
            } else if has(REFUSED) {
                Some(Self::Refused)
            } else if has(PORT_IN_USE) {
                Some(Self::NoPort)
            } else if [UNREACHABLE, LOST, REPLACED, REJECTED].into_iter().any(has) {
                Some(Self::NotConnected)
            } else {
                None
            }
        };
        log.lines().rev().find_map(find)
    }
}

fn last_lines(log: &str) -> String {
    const COUNT: usize = 10;
    let lines: Vec<_> = log.lines().collect();
    lines[lines.len().saturating_sub(COUNT)..]
        .iter()
        .map(|line| format!("  {line}\n"))
        .collect()
}

/// Runs as the service.
fn serve(system: &ThisSystem) -> ExitCode {
    let paths = system.paths();
    let path = system.settings_file();
    let settings = Settings::load(&path);
    let settings = attempt(format!("read {}", path.display()), settings);
    let level = match &settings {
        Ok(Some(settings)) => settings.options.log_level(),
        _ => Level::INFO,
    };
    program::start_log(level, false, Mutex::new(LogFile::new(paths.log.clone())));
    // Nobody sees the standard error.
    std::panic::set_hook(Box::new(|info| tracing::error!("{info}")));
    let args = settings.and_then(|settings| {
        settings
            .and_then(|settings| settings.into_args(paths.data.clone()))
            .ok_or_else(|| format!("{} has no server or no credential", path.display()))
    });
    system.serve(move |shutdown| match args {
        Ok(args) => program::collect(&args, shutdown),
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    })
}

/// Gives what ends the collector. It is called in the runtime of the collector.
type Signal = Box<dyn FnOnce() -> io::Result<Shutdown> + Send>;

/// Writes a whole file with these permissions, whatever the umask is. They mean nothing on Windows,
/// where a file has those of its directory.
fn write_file(path: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    // One from an attempt that was interrupted could have other permissions.
    remove_file(&temporary)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    let write = |mut file: File| {
        #[cfg(unix)]
        file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(mode))?;
        #[cfg(windows)]
        let _ = mode;
        file.write_all(content)?;
        file.sync_all()
    };
    let result = options
        .open(&temporary)
        .and_then(write)
        .and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Creates a directory that everybody may look into, whatever the umask is.
fn create_dir(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    create_parent(path)?;
    fs::create_dir(path)?;
    #[cfg(unix)]
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    Ok(())
}

fn create_parent(path: &Path) -> io::Result<()> {
    path.parent().map_or(Ok(()), create_dir)
}

fn remove_file(path: &Path) -> io::Result<()> {
    ignore_missing(fs::remove_file(path))
}

fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
