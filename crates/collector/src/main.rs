//! Command line front end of the collector.

use std::io::{self, IsTerminal};
use std::process::ExitCode;

use nichikon_collector::config::{Args, Command};
use nichikon_collector::{program, service};

fn main() -> ExitCode {
    match Command::read() {
        Command::Collect(args) => collect(&args),
        Command::Service(action) => service::perform(action),
    }
}

fn collect(args: &Args) -> ExitCode {
    // Colours would be noise in the log of a container.
    program::start_log(args.log_level, io::stderr().is_terminal(), io::stderr);
    program::collect(args, program::signals)
}
