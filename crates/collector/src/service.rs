//! Makes a service of the program that starts with the computer, updates it and removes it again.
//!
//! The steps are the same everywhere and are in this file. What differs between Linux, macOS and
//! Windows is behind [`System`].
//!
//! | | Linux | macOS | Windows |
//! |---|---|---|---|
//! | Service | systemd | launchd | service manager |
//! | Runs as | a user that exists only while it runs | `nobody` | an account of its own |
//! | Log | journal | file | file |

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

use std::env;
use std::fmt::Display;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

use tracing::Level;

pub use self::options::Options;
use crate::config::Token;
use crate::program::{self, PORT_IN_USE, Shutdown};
use crate::spool::count_waiting;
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
    /// Directory of the settings and the credential.
    config: PathBuf,
    /// Directory of the collector itself, which the service can write.
    data: PathBuf,
    /// The file for the log, unless the system keeps it.
    log: Option<PathBuf>,
}

impl Paths {
    fn options(&self) -> PathBuf {
        self.config.join("options")
    }

    fn token(&self) -> PathBuf {
        self.config.join("token")
    }

    /// The new program beside the old one, until it takes its place.
    fn staged(&self) -> PathBuf {
        self.program.with_extension("new")
    }

    /// Samples on the disk that have not been sent.
    fn unsent(&self) -> io::Result<usize> {
        count_waiting(&self.data.join("spool"))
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
    fn start(&self) -> Outcome;
    /// Undoes `register`, except for the directories.
    fn unregister(&self) -> Outcome;
    /// Deletes the program, which may be the one that is running. Gives a remark if there is one.
    fn remove_program(&self) -> io::Result<Option<String>> {
        remove_file(&self.paths().program).map(|()| None)
    }
    /// Deletes what the collector has stored.
    fn remove_data(&self) -> io::Result<()> {
        ignore_missing(fs::remove_dir_all(&self.paths().data))
    }
    /// The present end of the log.
    fn log_position(&self) -> u64;
    /// The last part of the log, or what is after a position.
    fn log(&self, since: Option<u64>) -> io::Result<String>;
    /// How to see the log.
    fn log_command(&self) -> String;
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
                Installation {
                    system: &system,
                    source: &source,
                    ask: &ask,
                    say: &say,
                    patience: PATIENCE,
                }
                .run(options)
            }),
        Action::Uninstall { delete_data } => uninstall(&system, delete_data, &say),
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

/// Asks at the terminal, also if the standard input is something else. Nothing is shown.
fn prompt(question: &str) -> io::Result<String> {
    rpassword::prompt_password(question)
}

fn read_line(_: &str) -> io::Result<String> {
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line)
}

/// One run of `install`.
struct Installation<'a> {
    system: &'a dyn System,
    /// The program to install.
    source: &'a Path,
    /// Gives the credential.
    ask: &'a dyn Fn(&str) -> io::Result<String>,
    say: &'a dyn Fn(&str),
    /// How long to wait for the connection.
    patience: Duration,
}

impl Installation<'_> {
    fn run(&self, given: Options) -> Outcome {
        let system = self.system;
        let paths = system.paths();
        system.check()?;

        // Nothing is changed until everything is known.
        let had_data = paths.data.exists();
        let former = Options::load(&paths.options());
        let former = attempt(format!("read {}", paths.options().display()), former)?;
        let is_update = former.is_some() || system.is_registered();
        let former = former.unwrap_or_default();
        let has_token = paths.token().exists();
        let is_same_server = given.server_url.is_none() || given.server_url == former.server_url;
        let is_asked = given.server_url.is_some() || !has_token;
        let options = given.over(former);
        let server = options.server_url.as_ref().ok_or(
            "the first installation needs --server-url; the settings of your home on the server \
             show the complete command",
        )?;
        server
            .check_protection(options.allow_insecure_server)
            .map_err(|error| error.to_string())?;
        let token = if is_asked {
            self.credential(has_token && is_same_server)?
        } else {
            None
        };

        let since = match self.put_in_place(&options, token.as_deref()) {
            Ok(since) => since,
            Err(error) if is_update => {
                let _ = remove_file(&paths.staged());
                // Better the old one than none.
                let _ = system.start();
                return Err(format!(
                    "{error}\nThe update is not complete. Readings that have not been sent are \
                     kept. Run the same command again when the cause is gone."
                ));
            }
            Err(error) => {
                let left = remove(system, &|_| ());
                // Not the readings of an earlier installation.
                if !had_data {
                    let _ = system.remove_data();
                }
                let _ = fs::remove_dir(&paths.config);
                return Err(if left.is_empty() {
                    format!("{error}\nNothing was installed.")
                } else {
                    format!("{error}\n{}", left_behind(&left))
                });
            }
        };
        (self.say)(&format!(
            "{} the service. Connecting to {server} ...",
            if is_update { "Updated" } else { "Installed" }
        ));
        self.wait(&options, since)
    }

    /// Asks for the credential. `None` keeps the present one.
    fn credential(&self, can_keep: bool) -> Outcome<Option<String>> {
        let unsent = self.system.paths().unsent();
        if !matches!(unsent, Ok(0)) {
            (self.say)(
                "This computer still has readings that were not sent. They will be sent with the \
                 credential you enter now, so it has to be one of the same home.",
            );
        }
        let question = if can_keep {
            "Credential (it stays invisible; only Enter keeps the present one): "
        } else {
            "Credential (it stays invisible while you paste it; then press Enter): "
        };
        let answer = attempt("read the credential", (self.ask)(question))?;
        let answer = answer.trim();
        if can_keep && answer.is_empty() {
            return Ok(None);
        }
        Token::new(answer).map_err(|_| {
            "this is not a credential. Copy it again from the settings of your home, and run the \
             same command once more. Nothing was changed."
        })?;
        Ok(Some(answer.to_owned()))
    }

    /// Changes the system. Gives the position in the log where the new service begins.
    fn put_in_place(&self, options: &Options, token: Option<&str>) -> Outcome<u64> {
        let system = self.system;
        let paths = system.paths();
        // As much as possible while the old one still runs.
        let is_itself = fs::canonicalize(self.source)
            .is_ok_and(|source| fs::canonicalize(&paths.program).is_ok_and(|path| path == source));
        if !is_itself {
            let copy = || {
                create_parent(&paths.program)?;
                write_file(&paths.staged(), &fs::read(self.source)?, 0o755)
            };
            attempt(format!("write {}", paths.staged().display()), copy())?;
        }
        system.stop()?;
        if !is_itself {
            let replaced = replace_program(&paths.staged(), &paths.program);
            attempt(format!("replace {}", paths.program.display()), replaced)?;
        }
        system.register(options)?;
        if let Some(token) = token {
            let path = paths.token();
            let staged = path.with_extension("new");
            // Empty at first, so that nobody can read it before it belongs to the service.
            attempt("store the credential", write_file(&staged, b"", 0o600))?;
            system.entrust(&staged)?;
            let store = || {
                let mut file = OpenOptions::new().write(true).open(&staged)?;
                file.write_all(token.as_bytes())?;
                file.sync_all()?;
                drop(file);
                fs::rename(&staged, &path)
            };
            attempt("store the credential", store())?;
        }
        let text = options.to_text();
        let written = write_file(&paths.options(), text.as_bytes(), 0o644);
        attempt(format!("write {}", paths.options().display()), written)?;
        let since = system.log_position();
        system.start()?;
        Ok(since)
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
            sleep(Duration::from_millis(500).min(self.patience / 10));
            log = self.system.log(Some(since)).unwrap_or(log);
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
            self.system.log_command()
        ))
    }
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
    // Before anything is removed. What is still in memory is on the disk afterwards.
    system.stop()?;
    let unsent = paths.unsent();
    let mut left = remove(system, say);
    if delete_data || matches!(unsent, Ok(0)) {
        if let Err(error) = system.remove_data() {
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
    let _ = fs::remove_dir(&paths.config);
    if left.is_empty() {
        say("The collector was removed.");
        Ok(())
    } else {
        Err(left_behind(&left))
    }
}

/// Removes everything but the data. Gives what could not be removed.
fn remove(system: &dyn System, say: &dyn Fn(&str)) -> Vec<String> {
    let paths = system.paths();
    let mut left = Vec::new();
    // Otherwise the system would start a program that is not there.
    if let Err(error) = system.stop().and_then(|()| system.unregister()) {
        left.push(format!("the service ({error})"));
        return left;
    }
    match system.remove_program() {
        Ok(remark) => remark.iter().for_each(|remark| say(remark)),
        Err(error) => left.push(format!("{} ({error})", paths.program.display())),
    }
    let token = paths.token();
    let mut files = vec![
        paths.staged(),
        token.with_extension("new"),
        token,
        paths.options(),
    ];
    if let Some(log) = &paths.log {
        files.extend([log.clone(), log_file::former(log)]);
    }
    for file in files {
        if let Err(error) = remove_file(&file) {
            left.push(format!("{} ({error})", file.display()));
        }
    }
    if let Some(dir) = paths.log.as_deref().and_then(Path::parent) {
        let _ = fs::remove_dir(dir);
    }
    left
}

fn left_behind(left: &[String]) -> String {
    format!("this could not be removed: {}", left.join(", "))
}

/// Describes the service.
fn status(system: &dyn System) -> String {
    let paths = system.paths();
    let options = Options::load(&paths.options());
    if !system.is_registered() && matches!(options, Ok(None)) {
        let mut text = "The collector is not installed on this computer.".to_owned();
        if let Ok(count @ 1..) = paths.unsent() {
            text += &format!(
                "\n{count} readings were not sent. They are in {}.",
                paths.data.display()
            );
        }
        return text;
    }
    let server = match &options {
        Ok(Some(Options {
            server_url: Some(server),
            ..
        })) => server.to_string(),
        _ => "not known".into(),
    };
    let unsent = match paths.unsent() {
        Ok(count) => format!("{count} readings"),
        Err(error) => format!("not known ({error})"),
    };
    let (connection, log) = match system.log(None) {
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
        system.log_command(),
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
    let level = |options: &Options| options.log_level();
    let options = Options::load(&system.paths().options());
    let log_level = options
        .as_ref()
        .ok()
        .and_then(Option::as_ref)
        .map_or(Level::INFO, level);
    match system.paths().log.clone() {
        Some(path) => {
            program::start_log(log_level, false, Mutex::new(LogFile::new(path)));
            // Nobody sees the standard error.
            std::panic::set_hook(Box::new(|info| tracing::error!("{info}")));
        }
        None => program::start_log(log_level, false, io::stderr),
    }
    let settings = read_settings(system, options);
    system.serve(move |shutdown| match settings {
        Ok(args) => program::collect(&args, shutdown),
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    })
}

/// Gives what ends the collector. It is called in the runtime of the collector.
type Signal = Box<dyn FnOnce() -> io::Result<Shutdown> + Send>;

fn read_settings(
    system: &ThisSystem,
    options: io::Result<Option<Options>>,
) -> Outcome<crate::config::Args> {
    let paths = system.paths();
    let options = attempt(format!("read {}", paths.options().display()), options)?;
    let token = system.token_file();
    let token = attempt(
        format!("read {}", token.display()),
        fs::read_to_string(&token),
    )?;
    options
        .and_then(|options| options.to_args(token, paths.data.clone()))
        .ok_or_else(|| format!("{} does not name a server", paths.options().display()))
}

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
