//! What Linux and macOS have in common.

use std::os::unix::process::CommandExt;
use std::process::Command;

use super::Outcome;

/// Runs a command and gives its output. Tests replace it.
pub(super) type Run = Box<dyn Fn(&[&str]) -> Outcome<String>>;

/// Runs a command of the system.
pub(super) fn run(command: &[&str]) -> Outcome<String> {
    let line = command.join(" ");
    let output = Command::new(command[0])
        .args(&command[1..])
        .env("LC_ALL", "C")
        // Not what the user has: sudo of macOS passes that on.
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        // Ctrl-C at the terminal is for this program only, which knows when it may end.
        .process_group(0)
        .output()
        .map_err(|error| format!("cannot run {line}: {error}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "{line} failed ({}): {}",
        output.status,
        message.trim()
    ))
}

/// Whether this runs as root.
pub(super) fn check_root(run: &Run) -> Outcome {
    if run(&["id", "-u"])?.trim() == "0" {
        Ok(())
    } else {
        Err("this needs the rights of an administrator; put sudo before the command".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_gives_its_output_or_its_error() {
        assert_eq!(run(&["echo", "a b"]).unwrap(), "a b\n");
        assert!(run(&["id", "-u"]).unwrap().trim().parse::<u32>().is_ok());
        let error = run(&["ls", "/not/there"]).unwrap_err();
        assert!(error.contains("ls /not/there failed"), "{error}");
        assert!(error.contains("No such file"), "{error}");
        assert!(run(&["not-a-command"]).unwrap_err().contains("cannot run"));
    }
}
