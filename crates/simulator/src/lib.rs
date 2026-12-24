//! A fake Nichicon ESS-T6XG1 that answers ECHONET Lite read requests.
//!
//! It starts from recorded answers of the real device and can lose packets, go offline, change its
//! identity and advance its energy counters. Like the real device, it answers from another port
//! than the one it listens on. It never writes: anything that is not a Get is recorded, so that
//! tests can prove that a client sent nothing else.

mod fixture;
mod model;

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use nichikon_echonet::{Eoj, Epc, Esv, Frame, UniqueId};
use tokio::net::UdpSocket;
use tokio::task::JoinHandle;

use model::EnergyModel;
pub use model::{Counters, Power};

/// Storage battery object of the simulated device.
pub const BATTERY: Eoj = Eoj::new(0x027D, 1);
/// Solar power generation object of the simulated device.
pub const SOLAR: Eoj = Eoj::new(0x0279, 1);
/// Multiple input PCS object of the simulated device.
pub const PCS: Eoj = Eoj::new(0x02A5, 1);

const SERIAL_NUMBER: Epc = Epc(0x8D);
const OPERATION_MODE: Epc = Epc(0xF0);
const MODE_SCHEDULE: Epc = Epc(0xF8);
const RESTRAINT: Epc = Epc(0xD1);

/// Initial settings of a [`Simulator`].
#[derive(Debug, Clone)]
pub struct SimulatorConfig {
    /// Address to listen on. Port 0 selects a free port.
    pub bind: SocketAddrV4,
    /// Identification number of the node profile. The device objects report other ones, as those
    /// of the real device do.
    pub unique_id: UniqueId,
    /// Send answers to this port instead of the source port of the request, as real devices do
    /// with port 3610.
    pub reply_port: Option<u16>,
    /// Percentage of requests that stay unanswered.
    pub drop_percent: u8,
    /// Seed that decides which requests are dropped.
    pub seed: u64,
    /// Simulated seconds per real second. With 0, time passes only in [`Simulator::advance`].
    pub speed: f64,
}

impl Default for SimulatorConfig {
    fn default() -> Self {
        Self {
            bind: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
            unique_id: made_up_id(b"SIMULATOR0001"),
            reply_port: None,
            drop_percent: 0,
            seed: 1,
            speed: 0.0,
        }
    }
}

/// An identification number in the usual format with a freely chosen device-specific part.
pub fn made_up_id(device: &[u8; 13]) -> UniqueId {
    let mut id = vec![0xFE, 0x00, 0x00, 0x6C];
    id.extend(device);
    UniqueId::new(id)
}

/// A datagram that was not a Get request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    /// Sender.
    pub from: SocketAddr,
    /// Service code, or `None` if the datagram is not a valid frame.
    pub esv: Option<Esv>,
    /// The complete datagram.
    pub payload: Vec<u8>,
}

/// A running simulated device. It stops when this handle is dropped.
#[derive(Debug)]
pub struct Simulator {
    addr: SocketAddrV4,
    state: Arc<Mutex<State>>,
    task: JoinHandle<()>,
}

impl Simulator {
    /// Starts a device in the current tokio runtime.
    pub async fn start(config: SimulatorConfig) -> io::Result<Self> {
        let socket = UdpSocket::bind(config.bind).await?;
        let addr = SocketAddrV4::new(*config.bind.ip(), socket.local_addr()?.port());
        let answers = UdpSocket::bind((*config.bind.ip(), 0)).await?;
        let state = Arc::new(Mutex::new(State {
            overrides: HashMap::new(),
            added: Vec::new(),
            unique_id: config.unique_id,
            model: EnergyModel::new(),
            speed: config.speed.max(0.0),
            updated: Instant::now(),
            online: true,
            drop_percent: config.drop_percent,
            drop_next: 0,
            random: config.seed,
            reply_port: config.reply_port,
            gets: 0,
            rejected: Vec::new(),
        }));
        let task = tokio::spawn(serve(socket, answers, Arc::clone(&state)));
        Ok(Self { addr, state, task })
    }

    /// Address to send requests to.
    pub fn addr(&self) -> SocketAddrV4 {
        self.addr
    }

    /// Fixes a property to a value, which hides the recorded or modelled one.
    ///
    /// # Panics
    ///
    /// If the value is empty or longer than the 255 bytes that a frame can carry.
    pub fn set_property(&self, eoj: Eoj, epc: Epc, value: impl Into<Vec<u8>>) {
        let value = value.into();
        assert!((1..=255).contains(&value.len()), "invalid property length");
        self.state().overrides.insert((eoj, epc), Some(value));
    }

    /// Adds an object with these properties, as another model might have. It appears in the list of
    /// the node, and gets a property map.
    ///
    /// # Panics
    ///
    /// If there are more properties than the short form of a map can hold.
    pub fn add_object(&self, eoj: Eoj, properties: &[(Epc, &[u8])]) {
        let mut map = vec![properties.len() as u8 + 1];
        map.extend(properties.iter().map(|(epc, _)| epc.0));
        map.push(Epc::GET_MAP.0);
        assert!(map.len() <= 16, "too many properties");
        let mut list = self
            .property(Eoj::NODE, Epc::INSTANCE_LIST)
            .unwrap_or(vec![0]);
        list[0] += 1;
        list.extend(eoj.bytes());
        self.state().added.push(eoj);
        self.set_property(Eoj::NODE, Epc::INSTANCE_LIST, list);
        self.set_property(eoj, Epc::GET_MAP, map);
        for (epc, value) in properties {
            self.set_property(eoj, *epc, *value);
        }
    }

    /// Makes the device refuse to read a property.
    pub fn refuse_property(&self, eoj: Eoj, epc: Epc) {
        self.state().overrides.insert((eoj, epc), None);
    }

    /// Undoes [`set_property`](Self::set_property) and [`refuse_property`](Self::refuse_property).
    pub fn restore_property(&self, eoj: Eoj, epc: Epc) {
        self.state().overrides.remove(&(eoj, epc));
    }

    /// The value that a request would return now, or `None` if it would be refused.
    pub fn property(&self, eoj: Eoj, epc: Epc) -> Option<Vec<u8>> {
        self.state().property(eoj, epc)
    }

    /// Power flows as they were set, without what is used for a short time.
    pub fn power(&self) -> Power {
        self.state().model.power
    }

    /// Changes the power flows. A battery that becomes full or empty sets its power to zero.
    pub fn set_power(&self, power: Power) {
        self.state().model.power = power;
    }

    /// Lets the house use this much more for some time, such as 1200 W for the 40 seconds that a kettle
    /// takes. Another one takes its place. The power comes from the grid.
    pub fn switch_on(&self, watts: u16, time: Duration) {
        self.state().model.switch_on(watts, time);
    }

    /// Present cumulative energy.
    pub fn counters(&self) -> Counters {
        self.state().model.counters()
    }

    /// Replaces the counters, for example with zeros to simulate a replaced device.
    pub fn set_counters(&self, counters: Counters) {
        self.state().model.set_counters(counters);
    }

    /// Sets the battery level, up to 100 percent. An empty battery reports 1 percent, because the
    /// recorded percentage and energy of the real device differ by about that much.
    pub fn set_charge_percent(&self, percent: u8) {
        self.state().model.set_charge_percent(percent.min(100));
    }

    /// Sets the operation mode of the battery, and the mode of automatic operation with its times.
    ///
    /// They are separate, because a real device that is charging manually still shows the mode it
    /// will return to. Both are given as the device sends them, so that they can be ones that
    /// nobody knows. Properties that repeat them in another form keep their recorded values.
    pub fn set_operation_mode(&self, mode: u8, schedule: [u8; 9]) {
        self.set_property(BATTERY, OPERATION_MODE, [mode]);
        self.set_property(BATTERY, MODE_SCHEDULE, schedule);
    }

    /// Sets the code that tells whether and why the solar output is restrained. The power stays as
    /// it is.
    pub fn set_restraint(&self, code: u8) {
        self.set_property(SOLAR, RESTRAINT, [code]);
    }

    /// Lets simulated time pass at the present power flows.
    pub fn advance(&self, time: Duration) {
        self.state().model.advance(time);
    }

    /// Sets the percentage of requests that stay unanswered.
    pub fn set_drop_percent(&self, percent: u8) {
        self.state().drop_percent = percent;
    }

    /// Leaves exactly the next `count` requests unanswered.
    pub fn drop_next(&self, count: u32) {
        self.state().drop_next = count;
    }

    /// Disconnects or reconnects the device. Energy keeps being counted while it is offline.
    pub fn set_online(&self, online: bool) {
        self.state().online = online;
    }

    /// Changes the identity, as if another device had taken over the address.
    pub fn set_unique_id(&self, id: UniqueId) {
        self.state().unique_id = id;
    }

    /// Sets a fixed port for answers, or `None` to answer to the source port.
    pub fn set_reply_port(&self, port: Option<u16>) {
        self.state().reply_port = port;
    }

    /// Number of Get requests that arrived, including those left unanswered.
    pub fn get_count(&self) -> u64 {
        self.state().gets
    }

    /// Everything that arrived and was not a Get request, even while offline.
    pub fn rejected(&self) -> Vec<Rejected> {
        self.state().rejected.clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    state.follow_clock();
    state
}

async fn serve(requests: UdpSocket, answers: UdpSocket, state: Arc<Mutex<State>>) {
    let mut buffer = [0; 4096];
    loop {
        match requests.recv_from(&mut buffer).await {
            Ok((len, from)) => {
                let answer = lock(&state).handle(&buffer[..len], from);
                if let Some((bytes, to)) = answer
                    && let Err(error) = answers.send_to(&bytes, to).await
                {
                    tracing::warn!(%to, %error, "cannot send answer");
                }
            }
            Err(error) => {
                tracing::warn!(%error, "cannot receive");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }
}

#[derive(Debug)]
struct State {
    /// Values fixed by the user; `None` means refused.
    overrides: HashMap<(Eoj, Epc), Option<Vec<u8>>>,
    /// Objects that the real device does not have.
    added: Vec<Eoj>,
    unique_id: UniqueId,
    model: EnergyModel,
    speed: f64,
    updated: Instant,
    online: bool,
    drop_percent: u8,
    drop_next: u32,
    random: u64,
    reply_port: Option<u16>,
    gets: u64,
    rejected: Vec<Rejected>,
}

impl State {
    fn follow_clock(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.updated);
        self.updated = now;
        if self.speed > 0.0 {
            self.model.advance(elapsed.mul_f64(self.speed));
        }
    }

    fn property(&self, eoj: Eoj, epc: Epc) -> Option<Vec<u8>> {
        let recorded = self.recorded_properties(eoj)?;
        if let Some(value) = self.overrides.get(&(eoj, epc)) {
            return value.clone();
        }
        match epc {
            Epc::UNIQUE_ID => return Some(id_of(&self.unique_id, eoj)),
            // The battery of the real device has no number of its own.
            SERIAL_NUMBER if eoj == BATTERY => return Some(b"------------".to_vec()),
            SERIAL_NUMBER if eoj != Eoj::NODE => return Some(b"SIMULATED001".to_vec()),
            _ => {}
        }
        self.model.value(eoj, epc).or_else(|| {
            let (_, value) = recorded.iter().find(|(code, _)| *code == epc.0)?;
            hex::decode(value).ok()
        })
    }

    /// `None` if there is no such object. One that was added has only what the user has set.
    fn recorded_properties(&self, eoj: Eoj) -> Option<&'static [(u8, &'static str)]> {
        let is_added = self.added.contains(&eoj);
        recorded_properties(eoj).or(is_added.then_some(&[]))
    }

    fn handle(&mut self, data: &[u8], from: SocketAddr) -> Option<(Vec<u8>, SocketAddr)> {
        let frame = Frame::decode(data);
        let request = match frame {
            Ok(frame) if frame.esv == Esv::GET => frame,
            other => {
                let esv = other.ok().map(|frame| frame.esv);
                tracing::warn!(%from, ?esv, "rejected a datagram that is not a Get request");
                self.rejected.push(Rejected {
                    from,
                    esv,
                    payload: data.to_vec(),
                });
                return None;
            }
        };
        self.gets += 1;
        if !self.online || self.loses_packet() {
            return None;
        }
        // The specification tells nodes to discard requests for objects they do not have.
        self.recorded_properties(request.deoj)?;
        if request.properties.is_empty() {
            return None;
        }
        let values: Vec<_> = request
            .properties
            .iter()
            .map(|p| (p.epc, self.property(request.deoj, p.epc)))
            .collect();
        let to = SocketAddr::new(from.ip(), self.reply_port.unwrap_or(from.port()));
        Some((encode_answer(&request, &values), to))
    }

    fn loses_packet(&mut self) -> bool {
        if self.drop_next > 0 {
            self.drop_next -= 1;
            return true;
        }
        // SplitMix64: small, and repeatable for a given seed.
        self.random = self.random.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.random;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % 100 < self.drop_percent.into()
    }
}

/// Identification number of one object. How those of the device objects are related is not known;
/// here they differ in the last byte, from the node profile and from each other.
fn id_of(node: &UniqueId, eoj: Eoj) -> Vec<u8> {
    let mut id = node.as_bytes().to_vec();
    if eoj != Eoj::NODE
        && let Some(last) = id.last_mut()
    {
        let [_, class, _] = eoj.bytes();
        *last ^= class;
    }
    id
}

fn recorded_properties(eoj: Eoj) -> Option<&'static [(u8, &'static str)]> {
    match eoj {
        Eoj::NODE => Some(fixture::NODE),
        BATTERY => Some(fixture::BATTERY),
        SOLAR => Some(fixture::SOLAR),
        PCS => Some(fixture::PCS),
        _ => None,
    }
}

/// The client library cannot encode answers on purpose, so this is separate from it.
fn encode_answer(request: &Frame, values: &[(Epc, Option<Vec<u8>>)]) -> Vec<u8> {
    let complete = values.iter().all(|(_, value)| value.is_some());
    let esv = if complete { Esv::GET_RES } else { Esv::GET_SNA };
    let mut out = vec![0x10, 0x81];
    out.extend(request.tid.to_be_bytes());
    out.extend(request.deoj.bytes());
    out.extend(request.seoj.bytes());
    // A frame has at most 255 properties and `values` mirrors one.
    out.extend([esv.0, values.len() as u8]);
    for (epc, value) in values {
        let value = value.as_deref().unwrap_or_default();
        out.extend([epc.0, value.len() as u8]);
        out.extend(value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nichikon_echonet::decode_property_map;

    #[tokio::test]
    async fn starts_with_the_recorded_values() {
        let simulator = Simulator::start(SimulatorConfig::default()).await.unwrap();
        for eoj in [Eoj::NODE, BATTERY, SOLAR, PCS] {
            for (epc, value) in recorded_properties(eoj).unwrap() {
                // These were recorded a few seconds apart and differ between objects.
                if matches!((eoj, epc), (SOLAR | PCS, 0xF5) | (PCS, 0xE7)) {
                    continue;
                }
                let actual = hex::encode_upper(simulator.property(eoj, Epc(*epc)).unwrap());
                assert_eq!(actual, *value, "{eoj} {epc:02X}");
            }
        }
    }

    #[tokio::test]
    async fn only_the_node_profile_has_the_id_of_the_device() {
        let config = SimulatorConfig::default();
        let simulator = Simulator::start(config.clone()).await.unwrap();
        let id = |eoj| simulator.property(eoj, Epc::UNIQUE_ID).unwrap();
        let mut ids = [Eoj::NODE, BATTERY, SOLAR, PCS].map(id).to_vec();
        assert_eq!(ids[0], config.unique_id.as_bytes());
        assert!(ids.iter().all(|id| id.len() == 17));
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 4);
    }

    #[tokio::test]
    async fn mode_and_restraint_can_be_set() {
        let simulator = Simulator::start(SimulatorConfig::default()).await.unwrap();
        let schedule = [1, 1, 0, 5, 59, 6, 0, 0, 50];
        simulator.set_operation_mode(3, schedule);
        simulator.set_restraint(0x41);
        let value = |eoj, epc| simulator.property(eoj, Epc(epc)).unwrap();
        assert_eq!(value(BATTERY, 0xF0), [3]);
        assert_eq!(value(BATTERY, 0xF8), schedule);
        assert_eq!(value(SOLAR, 0xD1), [0x41]);
    }

    #[tokio::test]
    async fn answers_exactly_the_properties_in_its_maps() {
        let simulator = Simulator::start(SimulatorConfig::default()).await.unwrap();
        for eoj in [Eoj::NODE, BATTERY, SOLAR, PCS] {
            let map = decode_property_map(&simulator.property(eoj, Epc::GET_MAP).unwrap()).unwrap();
            for epc in (0x80..=0xFF).map(Epc) {
                let readable = simulator.property(eoj, epc).is_some();
                assert_eq!(readable, map.contains(&epc), "{eoj} {epc}");
            }
        }
    }
}
