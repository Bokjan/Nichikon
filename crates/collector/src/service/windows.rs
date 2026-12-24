//! The service manager of Windows.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Mutex, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

use tokio::process::Command;
use tokio::sync::watch;
use windows_service::service::{
    Service, ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
    ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

use super::{
    COMMAND_LIMIT, Options, Outcome, Paths, Signal, System, attempt, create_dir, output_of,
    remove_file,
};
use crate::program::Shutdown;

const NAME: &str = "NichikonCollector";
const DISPLAY_NAME: &str = "Nichikon Collector";
/// Exists as long as the service does, has no password and no rights beyond those of everybody.
const ACCOUNT: &str = r"NT SERVICE\NichikonCollector";

/// `ERROR_ACCESS_DENIED` and `ERROR_SERVICE_DOES_NOT_EXIST`.
const ACCESS_DENIED: i32 = 5;
const NOT_THERE: i32 = 1060;

/// `CREATE_NEW_PROCESS_GROUP`: Ctrl-C is for this program only, which knows when it may end.
const NEW_GROUP: u32 = 0x200;

/// The collector itself needs up to 10 seconds to store what it has.
const STOP_LIMIT: Duration = Duration::from_secs(40);
const STOP_HINT: Duration = Duration::from_secs(15);

pub(super) struct Windows {
    paths: Paths,
}

impl Windows {
    pub(super) fn new() -> Self {
        let dir = |name, usual: &str| {
            env::var_os(name).map_or_else(|| PathBuf::from(usual), PathBuf::from)
        };
        let programs = dir("ProgramFiles", r"C:\Program Files");
        let own = programs.join(DISPLAY_NAME);
        // Not in `ProgramData`, where every user can create folders, also with this name, and would
        // have rights in what is stored there later.
        let config = own.join("private");
        Self {
            paths: Paths {
                program: own.join("nichikon-collector.exe"),
                definition: None,
                data: config.join("data"),
                log: config.join("log").join("collector.log"),
                config,
            },
        }
    }

    /// The folder of everything.
    fn folder(&self) -> &Path {
        self.paths.program.parent().unwrap_or(&self.paths.program)
    }

    /// Lets in what the device sends, in place of a former rule. From the own network only, in which the
    /// device is.
    fn set_firewall_rule(&self, options: &Options) -> Outcome {
        let _ = remove_firewall_rule();
        let name = format!("name={NAME}");
        let program = format!("program={}", self.paths.program.display());
        let mut rule = vec![
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &name,
            "dir=in",
            "action=allow",
            "profile=any",
            "protocol=UDP",
            "remoteip=localsubnet",
            &program,
        ];
        // 0 lets the system choose one, which only tests do.
        let port = options.local_port();
        let port_text = format!("localport={port}");
        if port != 0 {
            rule.push(&port_text);
        }
        run("netsh.exe", &rule).map_err(|error| {
            format!("the firewall rule {NAME}, which lets in the answers of the device, is missing: {error}")
        })
    }

    pub(super) fn settings_file(&self) -> PathBuf {
        self.paths.settings()
    }

    pub(super) fn serve(
        &self,
        collect: impl FnOnce(Signal) -> ExitCode + Send + 'static,
    ) -> ExitCode {
        // The function that Windows calls cannot take anything along.
        *JOB.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(collect));
        match service_dispatcher::start(NAME, service_entry) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                tracing::error!(%error, "this can only be started by the service manager");
                ExitCode::FAILURE
            }
        }
    }
}

type Job = Box<dyn FnOnce(Signal) -> ExitCode + Send>;
static JOB: Mutex<Option<Job>> = Mutex::new(None);

define_windows_service!(service_entry, service_main);

fn service_main(_: Vec<OsString>) {
    if let Err(error) = run_service() {
        tracing::error!(%error, "cannot run as a service");
    }
}

fn run_service() -> windows_service::Result<()> {
    let (stop, mut stopping) = watch::channel(false);
    let handle = service_control_handler::register(NAME, move |control| match control {
        ServiceControl::Stop | ServiceControl::Preshutdown => {
            stop.send_replace(true);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })?;
    let status = |current_state, exit_code| ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state,
        controls_accepted: match current_state {
            // Not only `SHUTDOWN`, which leaves less time than storing can take.
            ServiceState::Running => ServiceControlAccept::STOP | ServiceControlAccept::PRESHUTDOWN,
            _ => ServiceControlAccept::empty(),
        },
        exit_code: ServiceExitCode::Win32(exit_code),
        checkpoint: 0,
        wait_hint: match current_state {
            ServiceState::StopPending => STOP_HINT,
            _ => Duration::ZERO,
        },
        process_id: None,
    };
    handle.set_service_status(status(ServiceState::Running, 0))?;
    let is_stopping = status(ServiceState::StopPending, 0);
    let signal: Signal = Box::new(move || {
        let shutdown: Shutdown = Box::pin(async move {
            // An error means that nobody can ask any more, which cannot happen before the end.
            let _ = stopping.wait_for(|stop| *stop).await;
            let _ = handle.set_service_status(is_stopping);
        });
        Ok(shutdown)
    });
    let job = JOB.lock().unwrap_or_else(PoisonError::into_inner).take();
    let code = job.map_or(ExitCode::FAILURE, |job| job(signal));
    // `ERROR_GEN_FAILURE`, which makes Windows start it again.
    let code = if code == ExitCode::SUCCESS { 0 } else { 31 };
    handle.set_service_status(status(ServiceState::Stopped, code))
}

/// What Windows says itself, instead of only that something failed.
fn explain(error: windows_service::Error) -> String {
    match error {
        windows_service::Error::Winapi(error) => error.to_string(),
        error => error.to_string(),
    }
}

fn code_of(error: &windows_service::Error) -> Option<i32> {
    match error {
        windows_service::Error::Winapi(error) => error.raw_os_error(),
        _ => None,
    }
}

fn manager(access: ServiceManagerAccess) -> windows_service::Result<ServiceManager> {
    ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT | access)
}

/// The service, or `None` if there is none.
fn open(access: ServiceAccess) -> Outcome<Option<Service>> {
    let service = manager(ServiceManagerAccess::empty())
        .and_then(|manager| manager.open_service(NAME, access));
    match service {
        Ok(service) => Ok(Some(service)),
        Err(error) if code_of(&error) == Some(NOT_THERE) => Ok(None),
        Err(error) => Err(format!("cannot open the service: {}", explain(error))),
    }
}

/// Runs a program of Windows by its whole path, so that no other one can take its place.
fn run(program: &str, arguments: &[&str]) -> Outcome {
    let system = env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    let mut command = Command::new(system.join("System32").join(program));
    command.args(arguments).creation_flags(NEW_GROUP);
    let output = attempt(format!("run {program}"), output_of(command, COMMAND_LIMIT))?;
    if output.status.success() {
        return Ok(());
    }
    // Both write their errors to the standard output.
    let message = String::from_utf8_lossy(&output.stdout);
    Err(format!("{program} failed: {}", message.trim()))
}

/// Closes a directory to everybody but the system and administrators, and everything that will be in it
/// as well. The service gets the given right.
///
/// Only for a directory in which nobody else can write. `icacls` follows links, and whoever could put one
/// there would get rights somewhere else.
fn protect(dir: &Path, right: &str) -> Outcome {
    let dir = dir.to_string_lossy();
    run("icacls.exe", &[&dir, "/setowner", "*S-1-5-32-544", "/Q"])?;
    let service = format!("{ACCOUNT}:(OI)(CI){right}");
    run(
        "icacls.exe",
        &[
            &dir,
            "/inheritance:r",
            "/grant:r",
            "*S-1-5-18:(OI)(CI)F",
            "*S-1-5-32-544:(OI)(CI)F",
            &service,
            "/Q",
        ],
    )
}

/// Makes a directory that the service can write. It gets its name only when it is ready, so one with the
/// name needs no change any more: from then on, the service could turn it into a link.
fn create_own_dir(dir: &Path) -> Outcome {
    if dir.exists() {
        return Ok(());
    }
    let staged = dir.with_extension("new");
    attempt(format!("create {}", staged.display()), create_dir(&staged))?;
    protect(&staged, "M")?;
    attempt(
        format!("create {}", dir.display()),
        fs::rename(&staged, dir),
    )
}

impl System for Windows {
    fn paths(&self) -> &Paths {
        &self.paths
    }

    fn check(&self) -> Outcome {
        match manager(ServiceManagerAccess::CREATE_SERVICE) {
            Ok(_) => Ok(()),
            Err(error) if code_of(&error) == Some(ACCESS_DENIED) => Err(
                "this needs the rights of an administrator; open the terminal with \"Run as \
                 administrator\""
                    .into(),
            ),
            Err(error) => Err(format!(
                "cannot use the service manager: {}",
                explain(error)
            )),
        }
    }

    fn is_registered(&self) -> bool {
        matches!(open(ServiceAccess::QUERY_STATUS), Ok(Some(_)))
    }

    fn state(&self) -> String {
        let service = match open(ServiceAccess::QUERY_STATUS) {
            Ok(Some(service)) => service,
            Ok(None) => return "not installed".into(),
            Err(error) => return error,
        };
        match service.query_status() {
            Ok(status) => match status.current_state {
                ServiceState::Running => "running".into(),
                ServiceState::Stopped => "stopped".into(),
                _ => "starting or stopping".into(),
            },
            Err(error) => explain(error),
        }
    }

    fn stop(&self) -> Outcome {
        let Some(service) = open(ServiceAccess::QUERY_STATUS | ServiceAccess::STOP)? else {
            return Ok(());
        };
        let state = || {
            let status = service.query_status().map_err(explain);
            attempt("ask for the state of the service", status).map(|status| status.current_state)
        };
        if state()? == ServiceState::Stopped {
            return Ok(());
        }
        // It may just have ended by itself. The state decides.
        let result = service.stop().map_err(explain);
        let give_up = Instant::now() + STOP_LIMIT;
        while state()? != ServiceState::Stopped {
            if Instant::now() > give_up {
                attempt("stop the service", result)?;
                return Err("the service does not stop".into());
            }
            sleep(Duration::from_millis(200));
        }
        Ok(())
    }

    fn register(&self, options: &Options) -> Outcome {
        let info = ServiceInfo {
            name: NAME.into(),
            display_name: DISPLAY_NAME.into(),
            service_type: ServiceType::OWN_PROCESS,
            start_type: ServiceStartType::AutoStart,
            error_control: ServiceErrorControl::Normal,
            executable_path: self.paths.program.clone(),
            launch_arguments: vec!["service".into()],
            dependencies: Vec::new(),
            account_name: Some(ACCOUNT.into()),
            account_password: None,
        };
        // Starting is needed for the right to start it again after a failure.
        let access = ServiceAccess::CHANGE_CONFIG | ServiceAccess::START;
        let describe = |service: &Service| {
            service.set_description("Reads the home battery and sends the values to a server.")?;
            // The last one is repeated.
            service.update_failure_actions(ServiceFailureActions {
                reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(24 * 60 * 60)),
                reboot_msg: None,
                command: None,
                actions: Some(vec![ServiceAction {
                    action_type: ServiceActionType::Restart,
                    delay: Duration::from_secs(10),
                }]),
            })?;
            service.set_failure_actions_on_non_crash_failures(true)?;
            service.set_preshutdown_timeout(STOP_HINT)
        };
        let result = match open(access)? {
            Some(service) => service
                .change_config(&info)
                .and_then(|()| describe(&service)),
            None => manager(ServiceManagerAccess::CREATE_SERVICE)
                .and_then(|manager| manager.create_service(&info, access))
                .and_then(|service| describe(&service)),
        };
        attempt("create the service", result.map_err(explain))?;

        // The account exists by now, and the directory is closed before anything is in it.
        let config = &self.paths.config;
        attempt(format!("create {}", config.display()), create_dir(config))?;
        // Reading is enough for the settings.
        protect(config, "RX")?;
        create_own_dir(&self.paths.data)?;
        create_own_dir(self.paths.log_dir())?;

        self.set_firewall_rule(options)
    }

    /// The rest is the same for every version, but the rule may be missing by now.
    fn revert(&self, former: &Options) -> Outcome {
        self.set_firewall_rule(former)
    }

    fn entrust(&self, _: &Path) -> Outcome {
        // It has the rights of its directory.
        Ok(())
    }

    fn start(&self) -> Outcome {
        let access = ServiceAccess::START | ServiceAccess::QUERY_STATUS;
        let service = open(access)?.ok_or("the service is not there")?;
        if let Ok(status) = service.query_status()
            && status.current_state != ServiceState::Stopped
        {
            return Ok(());
        }
        attempt(
            "start the service",
            service.start::<&str>(&[]).map_err(explain),
        )
    }

    fn unregister(&self) -> Outcome {
        // An error if there is none, which is as well.
        let _ = remove_firewall_rule();
        match open(ServiceAccess::DELETE)? {
            Some(service) => attempt("delete the service", service.delete().map_err(explain)),
            None => Ok(()),
        }
    }

    /// A program that runs cannot be deleted on Windows, but moved within the same disk.
    fn remove_program(&self) -> io::Result<Option<String>> {
        let program = &self.paths.program;
        let is_itself = env::current_exe()
            .and_then(fs::canonicalize)
            .is_ok_and(|own| fs::canonicalize(program).is_ok_and(|path| path == own));
        if is_itself {
            let name = format!("nichikon-collector-removed-{}.exe", std::process::id());
            // The folder for temporary files can be on another disk.
            let place = env::temp_dir().join(&name);
            let place = match (fs::rename(program, &place), self.folder().parent()) {
                (Ok(()), _) => place,
                (Err(error), None) => return Err(error),
                (Err(_), Some(beside)) => {
                    let place = beside.join(&name);
                    fs::rename(program, &place)?;
                    place
                }
            };
            Ok(Some(format!(
                "Windows cannot delete a program while it runs, so it is now {}. You can delete it.",
                place.display()
            )))
        } else {
            remove_file(program).map(|()| None)
        }
    }

    fn tidy(&self) {
        let Paths { config, data, .. } = &self.paths;
        for dir in [
            &data.with_extension("new"),
            &self.paths.log_dir().with_extension("new"),
            config,
            self.folder(),
        ] {
            let _ = fs::remove_dir(dir);
        }
    }

    fn log_command(&self) -> String {
        format!("Get-Content '{}' -Tail 50", self.paths.log.display())
    }
}

fn remove_firewall_rule() -> Outcome {
    let name = format!("name={NAME}");
    run(
        "netsh.exe",
        &["advfirewall", "firewall", "delete", "rule", &name],
    )
}
