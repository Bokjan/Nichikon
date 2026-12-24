//! What the program does apart from its command line: the log, the signals, and collecting.

use std::error::Error;
use std::io;
use std::pin::Pin;
use std::process::ExitCode;

use nichikon_echonet::Client;
use tracing::Level;
use tracing_subscriber::fmt::MakeWriter;

use crate::clock::SystemClock;
use crate::config::Args;
use crate::device::EchonetDevice;
use crate::link::{Server, Tcp};

/// In the log if another program has the port. `service.rs` looks for it.
pub(crate) const PORT_IN_USE: &str = "the collector needs UDP port";

/// Completes when the program should end.
pub type Shutdown = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Begins to write the log.
pub fn start_log<W>(level: Level, has_colours: bool, writer: W)
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    // Installed without the bridge for the `log` crate: the WebSocket library logs the request
    // with the token at trace level.
    let mut subscriber = tracing_subscriber::fmt()
        .with_max_level(level)
        .with_writer(writer);
    // On a terminal, NO_COLOR decides.
    if !has_colours {
        subscriber = subscriber.with_ansi(false);
    }
    let _ = tracing::subscriber::set_global_default(subscriber.finish());
}

/// Collects until it is told to stop. An error is in the log then.
///
/// `shutdown` is called within the runtime and first of all, so that no signal is missed.
pub fn collect(args: &Args, shutdown: impl FnOnce() -> io::Result<Shutdown>) -> ExitCode {
    // One thread is plenty for a few packets a minute, and keeps memory use small.
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(Into::into)
        .and_then(|runtime| runtime.block_on(run(args, shutdown)));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let cause = error.source().map(ToString::to_string);
            tracing::error!(cause, "{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(
    args: &Args,
    shutdown: impl FnOnce() -> io::Result<Shutdown>,
) -> Result<(), Box<dyn Error>> {
    let token = args.check()?;
    let shutdown = shutdown()?;
    let client = Client::bind(args.client()).await.inspect_err(|_| {
        tracing::error!(
            "{PORT_IN_USE} {} for itself, because devices send every answer to it; stop other \
             ECHONET Lite programs on this computer, for example the integration of Home \
             Assistant, or a second collector",
            args.local_port
        );
    })?;
    let device = EchonetDevice::new(client, args.reach());
    let server = Server::new(Tcp::new(&args.server_url), &args.server_url, &token);
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        server = %args.server_url,
        data = %args.data_dir.display(),
        "starting"
    );
    let clock = SystemClock::new();
    crate::run(&args.data_dir, &clock, &device, &server, shutdown).await?;
    Ok(())
}

/// The signals with which a system or a terminal ends a program. Needs a runtime.
#[cfg(unix)]
pub fn signals() -> io::Result<Shutdown> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(Box::pin(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    }))
}

/// Ctrl-C, Ctrl-Break, closing the window, and the end of the session. Needs a runtime.
#[cfg(windows)]
pub fn signals() -> io::Result<Shutdown> {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_shutdown};
    let mut interrupt = ctrl_c()?;
    let mut other = ctrl_break()?;
    let mut close = ctrl_close()?;
    let mut shutdown = ctrl_shutdown()?;
    Ok(Box::pin(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = other.recv() => {}
            _ = close.recv() => {}
            _ = shutdown.recv() => {}
        }
    }))
}
