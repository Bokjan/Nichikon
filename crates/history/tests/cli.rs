//! The program refuses a database before it connects to it.

use std::process::{Command, Output};

/// No machine has this address (RFC 5737), so a connection would end the test much later.
const ELSEWHERE: &str = "postgres://someone:secret@192.0.2.1/nichikon";

fn run(arguments: &[&str], environment: &[(&str, &str)]) -> (Output, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_nichikon-history"))
        .args(arguments)
        .envs(environment.iter().copied())
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr.clone()).unwrap();
    assert!(!output.status.success(), "{error}");
    assert!(!error.contains("secret"), "{error}");
    (output, error)
}

#[test]
fn the_database_is_not_taken_from_the_environment() {
    let url = "postgres://127.0.0.1:1/nichikon";
    let (output, error) = run(&["--site", "1"], &[("DATABASE_URL", url)]);
    assert_eq!(output.status.code(), Some(2));
    assert!(error.contains("--database-url"), "{error}");

    let missing = [
        ("postgres:///x", "host"),
        ("postgres://127.0.0.1:1", "database"),
    ];
    for (url, what) in missing {
        let environment = [("PGHOST", "127.0.0.1"), ("PGDATABASE", "nichikon")];
        let (output, error) = run(&["--site", "1", "--database-url", url], &environment);
        assert_eq!(output.status.code(), Some(1));
        assert!(error.contains(&format!("name the {what}")), "{error}");
    }
}

/// Then the host does not matter, wherever it is.
#[test]
fn a_socket_is_on_this_machine() {
    let url = "postgres://%2Fno%2Fsuch%2Fdirectory/nichikon";
    let arguments = ["--site", "1", "--database-url", url];
    let (output, error) = run(&arguments, &[("PGHOST", "192.0.2.1")]);
    assert_eq!(output.status.code(), Some(1));
    assert!(error.contains("cannot connect"), "{error}");
}

#[test]
fn a_database_on_another_machine_is_refused() {
    let here = "postgres://127.0.0.1:1/nichikon";
    for (url, environment) in [(ELSEWHERE, &[][..]), (here, &[("PGHOSTADDR", "192.0.2.1")])] {
        let (output, error) = run(&["--site", "1", "--database-url", url], environment);
        assert_eq!(output.status.code(), Some(1));
        assert!(error.contains("not on this machine"), "{error}");
    }
}
