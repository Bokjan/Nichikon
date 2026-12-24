//! The real program with real sockets and signals, on loopback.

use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, UdpSocket};
use std::process::{Command, Output, Stdio};

use crate::common::TOKEN;

fn program(server_port: u16, device_port: u16, local_port: u16, data_dir: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nichikon-collector"));
    command
        .env_clear()
        // Without it, Windows has no network.
        .envs(std::env::var_os("SystemRoot").map(|root| ("SystemRoot", root)))
        .env("SERVER_URL", format!("http://127.0.0.1:{server_port}"))
        .env("COLLECTOR_TOKEN", TOKEN)
        .env("DATA_DIR", data_dir)
        .env("DEVICE_IP", "127.0.0.1")
        .env("DEVICE_PORT", device_port.to_string())
        .env("LOCAL_PORT", local_port.to_string())
        .env("LOG_LEVEL", "trace")
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

fn log(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

// On Windows, nobody can send Ctrl-C to a single program. The service is stopped in another way, which
// `scripts/collector-service-test.ps1` tries.
#[cfg(unix)]
#[tokio::test]
async fn it_runs_and_stops_on_a_signal_without_logging_secrets() {
    use std::time::Duration;

    use futures_util::StreamExt;
    use nichikon_protocol::{CollectorMessage, DeviceState};
    use nichikon_simulator::{Simulator, SimulatorConfig};
    use tokio::net::TcpListener;
    use tokio::time::timeout;
    use tokio_tungstenite::accept_async;

    for signal in ["-TERM", "-INT"] {
        let simulator = Simulator::start(SimulatorConfig::default()).await.unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_str().unwrap();
        let child = program(port, simulator.addr().port(), 0, path)
            .spawn()
            .unwrap();

        let session = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = accept_async(stream).await.unwrap();
            let mut next = async || {
                let message = socket.next().await.unwrap().unwrap();
                CollectorMessage::from_json(message.to_text().unwrap()).unwrap()
            };
            assert!(matches!(next().await, CollectorMessage::Hello(_)));
            let CollectorMessage::Status(status) = next().await else {
                panic!("expected a status");
            };
            assert_eq!(status.state, DeviceState::Found);
            assert_eq!(status.serial_number.unwrap().expose(), "SIMULATED001");
            Command::new("/bin/kill")
                .args([signal, &child.id().to_string()])
                .status()
                .unwrap();
            // The connection is closed in an orderly way, perhaps after a sample.
            while let Some(message) = socket.next().await {
                message.unwrap();
            }
        };
        timeout(Duration::from_secs(20), session).await.unwrap();

        let output = child.wait_with_output().unwrap();
        let log = log(&output);
        assert!(output.status.success(), "{log}");
        assert!(log.contains("connected to the server"), "{log}");
        assert!(!log.contains('\u{1b}'), "colours in a file: {log}");
        let id = std::fs::read_to_string(dir.path().join("device.json")).unwrap();
        let id = id.split('"').nth(3).unwrap();
        assert_eq!(id.len(), 34);
        // As the bytes of the property.
        let serial_number: String = b"SIMULATED001".iter().map(|b| format!("{b:02x}")).collect();
        for secret in [TOKEN, id, &id[8..], "simulated001", &serial_number] {
            let log = log.to_lowercase();
            assert!(!log.contains(secret), "{log}");
        }
        assert_eq!(simulator.rejected(), []);
    }
}

#[tokio::test]
async fn it_says_why_it_cannot_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_str().unwrap();
    let occupied = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = occupied.local_addr().unwrap().port();
    let output = program(1, 1, port, path).output().unwrap();
    assert!(!output.status.success());
    let text = log(&output);
    assert!(text.contains(&format!("UDP port {port}")), "{text}");

    std::fs::write(dir.path().join("file"), "").unwrap();
    let inside = dir.path().join("file").join("data");
    let inside = inside.to_str().unwrap();
    let output = program(1, 1, 0, inside).output().unwrap();
    assert!(!output.status.success());
    let text = log(&output);
    assert!(text.contains(inside), "{text}");

    let output = program(1, 1, 0, path)
        .env("SERVER_URL", "http://192.0.2.1")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(log(&output).contains("https"), "{}", log(&output));
    assert!(!log(&output).contains(TOKEN));
}

#[tokio::test]
async fn it_names_the_firewall_if_no_device_answers() {
    let dir = tempfile::tempdir().unwrap();
    // A port that is certainly not in use while this socket has it, and that never answers.
    let silent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = silent.local_addr().unwrap().port();
    let mut child = program(1, port, 0, dir.path().to_str().unwrap())
        .env("LOG_LEVEL", "warn")
        .spawn()
        .unwrap();
    let lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let line = lines
        .map(Result::unwrap)
        .find(|line| line.contains("no storage system found"))
        .unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(line.contains("firewall"), "{line}");
    assert!(line.contains("inbound UDP port 3610"), "{line}");
}

/// With such a server it stops before it changes anything, even for an administrator.
#[test]
fn installing_does_not_begin_with_an_open_connection() {
    let output = program(1, 1, 0, "unused")
        .args(["install", "--server-url", "http://192.0.2.1"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let text = log(&output);
    assert!(text.contains("Error: "), "{text}");
    assert!(!text.contains(TOKEN));
    // A credential among the arguments could be read by everybody on this computer.
    let output = program(1, 1, 0, "unused")
        .args(["install", "--token", TOKEN])
        .output()
        .unwrap();
    assert!(log(&output).contains("unexpected argument '--token'"));
}

#[tokio::test]
async fn an_empty_optional_variable_counts_as_not_set() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_str().unwrap();
    let optional = [
        "DATA_DIR",
        "DEVICE_IP",
        "INTERFACE_IP",
        "LOG_LEVEL",
        "ALLOW_INSECURE_SERVER",
        "DEVICE_PORT",
        "LOCAL_PORT",
    ];
    // The insecure address stops the program after it has read all settings.
    let output = program(1, 1, 0, path)
        .envs(optional.map(|name| (name, "")))
        .env("SERVER_URL", "http://192.0.2.1")
        .output()
        .unwrap();
    assert!(log(&output).contains("https"), "{}", log(&output));

    for (name, expected) in [
        ("SERVER_URL", "SERVER_URL"),
        ("COLLECTOR_TOKEN", "(COLLECTOR_TOKEN) is empty"),
    ] {
        let output = program(1, 1, 0, path).env(name, "").output().unwrap();
        assert!(!output.status.success());
        assert!(log(&output).contains(expected), "{}", log(&output));
    }
}
