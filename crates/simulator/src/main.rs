//! Command line front end of the simulated device.

use std::io::BufRead;
use std::net::SocketAddrV4;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use nichikon_echonet::{Epc, UniqueId};
use nichikon_simulator::{Power, Simulator, SimulatorConfig};

const COMMANDS: &str = "\
Commands on standard input:
  pv <W> | battery <W> | house <W>   change a power flow (battery: + charges, - discharges)
  load <W> <seconds>                 let the house use more for a short time, like a kettle
  soc <percent>                      set the battery level
  set <object> <property> <hex>      fix a property, for example: set 027D01 E4 64
  refuse <object> <property>         refuse to read a property
  restore <object> <property>        undo set or refuse
  drop <percent>                     lose this share of the requests
  offline | online                   disconnect or reconnect the device
  uid <hex>                          change the unique ID
  status                             show power, counters and requests";

/// Simulated Nichicon ESS-T6XG1 that answers ECHONET Lite read requests.
#[derive(Debug, Parser)]
#[command(version, after_help = COMMANDS)]
struct Args {
    /// Address to listen on
    #[arg(long, default_value = "127.0.0.1:13610")]
    bind: SocketAddrV4,
    /// Unique ID in hexadecimal; a made-up one by default
    #[arg(long)]
    unique_id: Option<UniqueId>,
    /// Send answers to this port instead of the source port of the request
    #[arg(long)]
    reply_port: Option<u16>,
    /// Percentage of requests that stay unanswered
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u8).range(..=100))]
    drop_percent: u8,
    /// Seed that decides which requests are dropped
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// Simulated seconds per real second
    #[arg(long, default_value_t = 1.0, value_parser = parse_speed)]
    speed: f64,
    /// Solar generation in watts
    #[arg(long)]
    pv: Option<u16>,
    /// Battery power in watts: positive charges, negative discharges
    #[arg(long, allow_negative_numbers = true)]
    battery: Option<i16>,
    /// Household consumption in watts
    #[arg(long)]
    house: Option<u16>,
    /// Start disconnected
    #[arg(long)]
    offline: bool,
}

fn parse_speed(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(speed) if (0.0..=100_000.0).contains(&speed) => Ok(speed),
        _ => Err("expected a number from 0 to 100000".into()),
    }
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    let args = Args::parse();
    let defaults = SimulatorConfig::default();
    let simulator = Simulator::start(SimulatorConfig {
        bind: args.bind,
        unique_id: args.unique_id.unwrap_or(defaults.unique_id),
        reply_port: args.reply_port,
        drop_percent: args.drop_percent,
        seed: args.seed,
        speed: args.speed,
    })
    .await?;
    let power = simulator.power();
    simulator.set_power(Power {
        pv_w: args.pv.unwrap_or(power.pv_w),
        battery_w: args.battery.unwrap_or(power.battery_w),
        house_w: args.house.unwrap_or(power.house_w),
    });
    simulator.set_online(!args.offline);
    println!("listening on {}", simulator.addr());

    let simulator = Arc::new(simulator);
    let console = Arc::clone(&simulator);
    // A plain thread, because a pending read of standard input cannot be cancelled and would keep
    // the runtime from shutting down.
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if !line.trim().is_empty() {
                match execute(&console, &line) {
                    Ok(message) => println!("{message}"),
                    Err(message) => println!("error: {message}"),
                }
            }
        }
    });
    tokio::signal::ctrl_c().await
}

fn execute(simulator: &Simulator, line: &str) -> Result<String, String> {
    fn number<T: std::str::FromStr>(text: &str) -> Result<T, String> {
        text.parse().map_err(|_| format!("invalid value {text}"))
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    let mut power = simulator.power();
    match words[..] {
        ["pv", watts] => power.pv_w = number(watts)?,
        ["battery", watts] => power.battery_w = number(watts)?,
        ["house", watts] => power.house_w = number(watts)?,
        ["load", watts, seconds] => {
            simulator.switch_on(number(watts)?, Duration::from_secs(number(seconds)?));
        }
        ["soc", percent] => simulator.set_charge_percent(number(percent)?),
        ["set", eoj, epc, value] => {
            let value = hex::decode(value).map_err(|error| error.to_string())?;
            if !(1..=255).contains(&value.len()) {
                return Err("a value has 1 to 255 bytes".into());
            }
            simulator.set_property(number(eoj)?, number::<Epc>(epc)?, value);
        }
        ["refuse", eoj, epc] => simulator.refuse_property(number(eoj)?, number(epc)?),
        ["restore", eoj, epc] => simulator.restore_property(number(eoj)?, number(epc)?),
        ["drop", percent] => simulator.set_drop_percent(number(percent)?),
        ["offline"] => simulator.set_online(false),
        ["online"] => simulator.set_online(true),
        ["uid", id] => simulator.set_unique_id(number(id)?),
        ["status"] => {
            return Ok(format!(
                "{power:?}, grid {} W\n{:?}\n{} Get requests, {} rejected datagrams",
                power.grid_w(),
                simulator.counters(),
                simulator.get_count(),
                simulator.rejected().len(),
            ));
        }
        _ => return Err(format!("unknown command\n{COMMANDS}")),
    }
    if matches!(words[0], "pv" | "battery" | "house") {
        simulator.set_power(power);
    }
    Ok("ok".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nichikon_simulator::{BATTERY, PCS};

    #[test]
    fn arguments_are_consistent() {
        use clap::CommandFactory;
        Args::command().debug_assert();
        let args = Args::parse_from(["simulator", "--battery", "-500", "--speed", "60"]);
        assert_eq!((args.battery, args.speed), (Some(-500), 60.0));
        assert!(Args::try_parse_from(["simulator", "--drop-percent", "101"]).is_err());
    }

    #[tokio::test]
    async fn console_commands() {
        let simulator = Simulator::start(SimulatorConfig::default()).await.unwrap();
        execute(&simulator, "pv 3000").unwrap();
        execute(&simulator, "battery 1000").unwrap();
        assert_eq!(simulator.power().grid_w(), 3000 - 1000 - 265);
        let flow = || simulator.property(PCS, Epc(0xF5)).unwrap()[4..8].to_vec();
        execute(&simulator, "load 1200 40").unwrap();
        assert_eq!(flow(), 1465_u32.to_be_bytes());
        simulator.advance(Duration::from_secs(40));
        assert_eq!(flow(), 265_u32.to_be_bytes());
        execute(&simulator, "set 027D01 E4 64").unwrap();
        assert_eq!(simulator.property(BATTERY, Epc(0xE4)), Some(vec![100]));
        execute(&simulator, "refuse 027D01 E4").unwrap();
        assert_eq!(simulator.property(BATTERY, Epc(0xE4)), None);
        execute(&simulator, "restore 027D01 E4").unwrap();
        assert_eq!(simulator.property(BATTERY, Epc(0xE4)), Some(vec![34]));
        assert!(
            execute(&simulator, "status")
                .unwrap()
                .contains("grid 1735 W")
        );
        for line in [
            "set 027D01 E4",
            "set 027D01 E4 6",
            "pv -1",
            "load 1200",
            "uid",
            "nonsense",
        ] {
            assert!(execute(&simulator, line).is_err(), "{line}");
        }
    }
}
