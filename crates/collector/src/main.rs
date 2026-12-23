//! Command line front end of the collector.

use std::error::Error;
use std::io::{self, IsTerminal};
use std::process::ExitCode;

use nichikon_collector::clock::SystemClock;
use nichikon_collector::config::Args;
use nichikon_collector::device::EchonetDevice;
use nichikon_collector::link::{Server, Tcp};
use nichikon_echonet::Client;
use tokio::signal::unix::{SignalKind, signal};

// One thread is plenty for a few packets a minute, and keeps memory use small.
#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args = Args::read();
    // Installed without the bridge for the `log` crate: the WebSocket library logs the request
    // with the token at trace level.
    let mut subscriber = tracing_subscriber::fmt()
        .with_max_level(args.log_level)
        .with_writer(io::stderr);
    // Colours would be noise in the log of a container. On a terminal, NO_COLOR decides.
    if !io::stderr().is_terminal() {
        subscriber = subscriber.with_ansi(false);
    }
    let _ = tracing::subscriber::set_global_default(subscriber.finish());

    match run(&args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let cause = error.source().map(ToString::to_string);
            tracing::error!(cause, "{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: &Args) -> Result<(), Box<dyn Error>> {
    let token = args.check()?;
    // First of all, so that a signal during the start is not missed.
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let client = Client::bind(args.client()).await.inspect_err(|_| {
        tracing::error!(
            "the collector needs UDP port {} for itself, because devices send every answer \
                 to it; stop other ECHONET Lite programs on this computer, for example the \
                 integration of Home Assistant, or a second collector",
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
    let shutdown = async {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    };
    let clock = SystemClock::new();
    nichikon_collector::run(&args.data_dir, &clock, &device, &server, shutdown).await?;
    Ok(())
}
