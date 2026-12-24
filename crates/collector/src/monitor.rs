//! Keeps track of the device: where it is, whether it answers, and what the server should know.

use std::io;
use std::net::{IpAddr, SocketAddrV4};
use std::time::Duration;

use nichikon_echonet::{Eoj, Epc, Node, Outcome, UniqueId};
use nichikon_protocol::{
    DeviceState, HexBytes, ObjectCode, RawValues, SerialNumber, Status, SwitchDevice, properties,
};
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout, timeout_at};

use crate::clock::Clock;
use crate::device::Device;
use crate::plan::Plan;
use crate::rest;
use crate::schedule::Purpose;
use crate::state::{Remembered, StateFile};
use crate::uplink::{DeviceInfo, Event};

/// Pause after the first search without success. It doubles each time, for a device that has not been
/// found yet only after [`EAGER`].
const FIRST_PAUSE: Duration = Duration::from_secs(60);
/// A device that is off for the night should not cause a sweep every few minutes.
const LONGEST_PAUSE: Duration = Duration::from_secs(60 * 60);
/// Time in which a new device is searched for without longer pauses. Somebody is probably installing it
/// and waiting for it to appear.
const EAGER: Duration = Duration::from_secs(15 * 60);
/// A device that stops answering is only asked at its last address for this long, because it is
/// more likely to be restarting than to have moved.
const PATIENCE: Duration = Duration::from_secs(150);

/// Time for asking the device what it is called. It must not cost the next full minute.
const LABEL_LIMIT: Duration = Duration::from_secs(5);
/// Time after which the device is asked again for what it did not tell.
const LABEL_PAUSE: Duration = Duration::from_secs(60 * 60);

const PRODUCT_CODE: Epc = Epc(0x8C);
const SERIAL_NUMBER: Epc = Epc(properties::SERIAL_NUMBER.get());

enum Link {
    Up(Plan),
    Down {
        search_at: Instant,
        /// Pause if the next search fails too.
        pause: Duration,
    },
}

/// What a device tells about itself for people.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Labels {
    product_code: Option<String>,
    serial_number: Option<SerialNumber>,
}

impl Labels {
    fn are_complete(&self) -> bool {
        self.product_code.is_some() && self.serial_number.is_some()
    }
}

/// The device as the collector knows it.
pub(crate) struct Monitor<'a, C, D> {
    clock: &'a C,
    device: &'a D,
    file: StateFile,
    known: Option<Remembered>,
    /// Whether the file says the same as `known`.
    is_saved: bool,
    /// Attempts to make it so that failed.
    failures: u32,
    /// Whether the file names the device in `known`, even if with an old address.
    is_certain: bool,
    /// What the uplink was told last.
    announced: Option<DeviceInfo>,
    labels: Labels,
    /// When to ask for them again if one is missing.
    labels_at: Instant,
    link: Link,
    /// Until when a device that has never been found is searched for without longer pauses. `None` for
    /// one that was found before.
    eager_until: Option<Instant>,
    /// The last device that answered instead of the one in `known`.
    other: Option<(Remembered, Labels)>,
    status: Option<Status>,
    events: mpsc::Sender<Event>,
}

impl<'a, C: Clock, D: Device> Monitor<'a, C, D> {
    pub(crate) fn new(
        clock: &'a C,
        device: &'a D,
        file: StateFile,
        known: Option<Remembered>,
        events: mpsc::Sender<Event>,
    ) -> Self {
        Self {
            clock,
            device,
            file,
            is_saved: known.is_some(),
            is_certain: known.is_some(),
            announced: None,
            eager_until: known.is_none().then(|| Instant::now() + EAGER),
            other: None,
            known,
            failures: 0,
            labels: Labels::default(),
            labels_at: Instant::now(),
            link: Link::Down {
                search_at: Instant::now(),
                pause: FIRST_PAUSE,
            },
            status: None,
            events,
        }
    }

    pub(crate) fn is_up(&self) -> bool {
        matches!(self.link, Link::Up(_))
    }

    /// The unique ID of the device in use.
    pub(crate) fn device_id(&self) -> Option<HexBytes> {
        self.known.as_ref().and_then(device_id)
    }

    /// Tells the uplink which device is in use, and whether that is certain.
    async fn announce(&mut self) {
        let Some(id) = self.device_id() else {
            return;
        };
        let info = DeviceInfo {
            id,
            product_code: self.labels.product_code.clone(),
            serial_number: self.labels.serial_number.clone(),
            is_certain: self.is_certain,
        };
        if self.announced.as_ref() != Some(&info) {
            self.announced = Some(info.clone());
            // The receiver only disappears when the program ends.
            let _ = self.events.send(Event::Device(info)).await;
        }
    }

    /// Tries to reach a device that is not up: a full search if one is due, otherwise a single
    /// question to the last address.
    pub(crate) async fn reconnect(&mut self) {
        if !self.is_saved {
            self.save();
            self.announce().await;
        }
        let Link::Down { search_at, pause } = self.link else {
            return;
        };
        if Instant::now() >= search_at {
            self.search(pause).await;
        } else if let Some(known) = &self.known {
            let node = self.device.identify(known.addr).await;
            if let Some(node) = node.filter(|node| node.unique_id.as_ref() == Some(&known.id)) {
                self.adopt(node).await;
            }
        }
    }

    /// Whether a new device should be searched for now, without waiting for the next full minute.
    pub(crate) fn is_eager(&self) -> bool {
        matches!(self.link, Link::Down { search_at, .. } if Instant::now() >= search_at)
            && self.eager_until.is_some_and(|until| Instant::now() < until)
    }

    /// Replaces the device by another one, because its owner says so. Only the file is changed.
    ///
    /// Nothing happens if the device to forget is not the one in use: the message was late or came twice.
    /// Nothing happens either if the file cannot be written. Otherwise the old device would come back
    /// with the next start, and nobody would know why. The server asks again when it hears that the
    /// other device is still not in use.
    pub(crate) async fn switch(&mut self, switch: &SwitchDevice) {
        let to = UniqueId::new(switch.to.as_bytes());
        let Some(known) = &self.known else {
            return;
        };
        if known.id.as_bytes() != switch.from.as_bytes() || known.id == to {
            tracing::debug!("not changing the device: another one is in use");
            return;
        }
        let other = self.other.take().filter(|(other, _)| other.id == to);
        // Without a better idea, the search begins where the old one was.
        let addr = other.map_or(known.addr, |(other, _)| other.addr);
        let device = Remembered { id: to, addr };
        if let Err(error) = self.file.save(&device) {
            tracing::error!(
                %error,
                file = %self.file.path().display(),
                "the device was replaced, but this cannot be stored; still waiting for the old one"
            );
            return;
        }
        tracing::warn!(old = ?known.id, new = ?device.id, "changing to another device");
        self.known = Some(device);
        self.is_saved = true;
        self.is_certain = true;
        self.failures = 0;
        self.labels = Labels::default();
        self.eager_until = Some(Instant::now() + EAGER);
        self.link = Link::Down {
            search_at: Instant::now(),
            pause: FIRST_PAUSE,
        };
        self.announce().await;
    }

    /// Reads the required values. `None` means that the device is not up, perhaps only since now.
    pub(crate) async fn read(&mut self, purpose: Purpose) -> Option<RawValues> {
        let Link::Up(plan) = &mut self.link else {
            return None;
        };
        let values = plan.read(self.device, purpose).await;
        if values.is_empty() {
            tracing::warn!(addr = %plan.addr(), "the device does not answer");
            self.link = Link::Down {
                search_at: Instant::now() + PATIENCE,
                pause: FIRST_PAUSE,
            };
            return None;
        }
        Some(values)
    }

    /// Adds what else the device tells about itself to the values of a reading that began at the
    /// given time. This can be cancelled at any moment, and what was read until then has been added.
    pub(crate) async fn read_rest(&mut self, started: Instant, values: &mut RawValues) {
        let deadline = started + rest::TIME_LIMIT;
        let Link::Up(plan) = &mut self.link else {
            return;
        };
        plan.add_rest(self.device, deadline, values).await;
        let (addr, objects) = (plan.addr(), plan.objects());
        let is_due = !self.labels.are_complete() && Instant::now() >= self.labels_at;
        if !is_due || Instant::now() >= deadline {
            return;
        }
        // Set before asking, so that this also holds if there is no time for an answer.
        self.labels_at = Instant::now() + LABEL_PAUSE;
        let labels = read_labels(self.device, addr, objects, &mut self.labels);
        let _ = timeout_at(deadline, labels).await;
    }

    /// Tells the server if the product code or the serial number has become known since the device
    /// was found. The state itself is still the same, and so is its time.
    pub(crate) async fn report_labels(&mut self) {
        let Some(mut status) = self.status.clone().filter(|_| self.is_up()) else {
            return;
        };
        add_labels(&mut status, &self.labels);
        if self.status.as_ref() != Some(&status) {
            self.announce().await;
            self.report(status).await;
        }
    }

    async fn search(&mut self, pause: Duration) {
        tracing::info!("searching for the device");
        let known = self.known.clone();
        let (id, addr) = known.map(|known| (known.id, known.addr)).unzip();
        let outcome = self.device.search(id, addr).await;
        if let Outcome::Found(node) = outcome {
            if self.adopt(node).await {
                return;
            }
        } else {
            self.explain(outcome).await;
        }
        tracing::info!(minutes = pause.as_secs() / 60, "next search after a pause");
        let search_at = Instant::now() + pause;
        let is_eager = self.eager_until.is_some_and(|until| search_at < until);
        self.link = Link::Down {
            search_at,
            pause: if is_eager {
                pause
            } else {
                (pause * 2).min(LONGEST_PAUSE)
            },
        };
    }

    /// Reports a search that did not lead to a device that may be used.
    async fn explain(&mut self, outcome: Outcome) {
        let mut status = self.new_status(DeviceState::NotFound);
        match outcome {
            Outcome::DifferentDevice(nodes) => {
                tracing::error!(
                    addresses = addresses(&nodes),
                    file = %self.file.path().display(),
                    "the remembered device is missing, but another storage system answers; \
                     if the device was replaced, change to the new one in the settings of the home, \
                     or delete the file and restart the collector"
                );
                status.state = DeviceState::OtherDeviceFound;
                // The same one as before if there are several, so that it does not change while
                // somebody is looking at it.
                let is_last = |node: &&Node| {
                    let last = self.other.as_ref().map(|(other, _)| &other.id);
                    last.is_some() && node.unique_id.as_ref() == last
                };
                let node = nodes.iter().find(is_last).or(nodes.first());
                if let Some(node) = node {
                    status.ip = Some(IpAddr::V4(*node.addr.ip()));
                    self.note_other(node).await;
                }
                if let Some((other, labels)) = &self.other {
                    status.device_id = device_id(other);
                    add_labels(&mut status, labels);
                }
                status.detail = Some(format!(
                    "another device answers at {}; delete {} to use it",
                    addresses(&nodes),
                    self.file
                        .path()
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy(),
                ));
            }
            Outcome::Ambiguous(nodes) => {
                tracing::error!(
                    addresses = addresses(&nodes),
                    "several storage systems answer; set DEVICE_IP to the address of the one to \
                     use and restart the collector"
                );
                status.detail = Some(format!(
                    "several devices answer: {}; set DEVICE_IP to choose one",
                    addresses(&nodes)
                ));
            }
            Outcome::Found(_) | Outcome::NotFound => {
                tracing::warn!(
                    "no storage system found; if it is switched on and in the same network, a \
                     firewall on this computer may be blocking its answers: allow inbound UDP \
                     port 3610"
                );
                status.device_id = self.known.as_ref().and_then(device_id);
            }
        }
        self.report(status).await;
    }

    /// Remembers which device answers instead of the one in use, and asks what it is called, so that its
    /// owner can recognise it.
    async fn note_other(&mut self, node: &Node) {
        let Some(id) = node.unique_id.clone() else {
            return;
        };
        let last = self.other.take().filter(|(other, _)| other.id == id);
        let mut labels = last.map(|(_, labels)| labels).unwrap_or_default();
        if let Some(plan) = Plan::new(node.addr, id.clone(), &node.instances) {
            let asking = read_labels(self.device, plan.addr(), plan.objects(), &mut labels);
            let _ = timeout(LABEL_LIMIT, asking).await;
        }
        let addr = node.addr;
        self.other = Some((Remembered { id, addr }, labels));
    }

    /// Starts using a node. Returns `false` if it did not tell enough about itself.
    async fn adopt(&mut self, node: Node) -> bool {
        let Some(id) = node.unique_id else {
            tracing::warn!(addr = %node.addr, "the device does not tell its unique ID");
            return false;
        };
        let Some(plan) = Plan::new(node.addr, id.clone(), &node.instances) else {
            tracing::warn!(addr = %node.addr, "the device does not list its objects");
            return false;
        };
        // What is still missing then is asked for again later.
        let asking = read_labels(self.device, plan.addr(), plan.objects(), &mut self.labels);
        let _ = timeout(LABEL_LIMIT, asking).await;
        self.labels_at = Instant::now() + LABEL_PAUSE;
        let device = Remembered {
            id,
            addr: node.addr,
        };
        let moved = self.known.as_ref().is_some_and(|k| k.addr != device.addr);
        tracing::info!(addr = %device.addr, id = ?device.id, moved, "using the device");
        self.link = Link::Up(plan);
        self.eager_until = None;
        self.other = None;

        let state = if moved {
            DeviceState::IpChanged
        } else {
            DeviceState::Found
        };
        let mut status = self.new_status(state);
        status.device_id = device_id(&device);
        add_labels(&mut status, &self.labels);
        status.ip = Some(IpAddr::V4(*device.addr.ip()));
        let is_same = self.known.as_ref().is_some_and(|k| k.id == device.id);
        self.is_certain &= is_same;
        self.is_saved &= self.known.as_ref() == Some(&device);
        self.known = Some(device);
        self.save();
        self.announce().await;
        // Not if the file has just become readable and names another device.
        if self.is_up() {
            self.report(status).await;
        }
        true
    }

    /// Brings the file up to date, which may take several attempts if the disk has a problem.
    fn save(&mut self) {
        if self.is_saved {
            return;
        }
        let saved = self.file.load();
        if let (Ok(Some(saved)), Some(known)) = (&saved, &self.known) {
            self.is_certain = saved.id == known.id;
        }
        let result = match (saved, &self.known) {
            // Somebody may have decided for this one before the file became unreadable.
            (Ok(Some(saved)), Some(known)) if saved.id != known.id => {
                tracing::error!(
                    addr = %known.addr,
                    remembered = %saved.addr,
                    "the file with the device to use can be read again and names another one than \
                     the one in use; changing to it"
                );
                self.known = Some(saved);
                self.labels = Labels::default();
                self.link = Link::Down {
                    search_at: Instant::now(),
                    pause: FIRST_PAUSE,
                };
                Ok(true)
            }
            (Ok(Some(saved)), None) => {
                self.known = Some(saved);
                Ok(true)
            }
            // What cannot be read must not be overwritten.
            (Err(error), _) if error.kind() != io::ErrorKind::InvalidData => Err(error),
            (_, Some(known)) => self.file.save(known).map(|()| true),
            (_, None) => Ok(false),
        };
        match result {
            Ok(is_saved) => {
                self.is_saved = is_saved;
                self.is_certain = is_saved;
                self.failures = 0;
            }
            Err(error) => {
                // This is tried every minute.
                if self.failures.is_multiple_of(60) {
                    tracing::error!(
                        %error,
                        file = %self.file.path().display(),
                        "cannot remember which device to use; trying again"
                    );
                }
                self.failures += 1;
            }
        }
    }

    fn new_status(&self, state: DeviceState) -> Status {
        Status {
            ts: self.clock.now(),
            state,
            device_id: None,
            product_code: None,
            serial_number: None,
            ip: None,
            detail: None,
        }
    }

    /// Passes a status on if it says something new.
    async fn report(&mut self, status: Status) {
        let is_working =
            |s: &Status| matches!(s.state, DeviceState::Found | DeviceState::IpChanged);
        let unchanged = self.status.as_ref().is_some_and(|last| {
            // "IP changed" stays the last word until something else happens.
            let same_state = last.state == status.state
                || (is_working(last) && status.state == DeviceState::Found);
            same_state
                && (&last.device_id, last.ip, &last.detail)
                    == (&status.device_id, status.ip, &status.detail)
                // They can become known later than the device.
                && (&last.product_code, &last.serial_number)
                    == (&status.product_code, &status.serial_number)
        });
        if !unchanged {
            self.status = Some(status.clone());
            let _ = self.events.send(Event::Status(status)).await;
        }
    }
}

/// Asks a device for its product code and serial number, unless they are known. An object that does not
/// answer gets its second chance after the others, which may know them as well.
async fn read_labels<D: Device>(
    device: &D,
    addr: SocketAddrV4,
    objects: Vec<Eoj>,
    labels: &mut Labels,
) {
    let objects = in_order_of_labels(objects);
    let mut silent = Vec::new();
    for (index, object) in objects.iter().chain(&objects).enumerate() {
        if labels.are_complete() {
            return;
        }
        if index >= objects.len() && !silent.contains(object) {
            continue;
        }
        let epcs = [PRODUCT_CODE, SERIAL_NUMBER];
        let request = device.get_once(addr, *object, &epcs);
        let Some(reply) = timeout(rest::REQUEST_LIMIT, request).await.ok().flatten() else {
            silent.push(*object);
            continue;
        };
        if labels.product_code.is_none() {
            labels.product_code = reply.get(PRODUCT_CODE).and_then(product_code);
        }
        if labels.serial_number.is_none() {
            labels.serial_number = reply.get(SERIAL_NUMBER).and_then(SerialNumber::new);
        }
    }
}

fn add_labels(status: &mut Status, labels: &Labels) {
    status.product_code.clone_from(&labels.product_code);
    status.serial_number.clone_from(&labels.serial_number);
}

/// The PCS and the solar object have the serial number of the whole system. The battery has none of
/// its own, and nothing is known about other objects.
fn in_order_of_labels(mut objects: Vec<Eoj>) -> Vec<Eoj> {
    objects.sort_by_key(|eoj| match ObjectCode::from_bytes(eoj.bytes()).class() {
        properties::PCS => 0,
        properties::SOLAR => 1,
        _ => 2,
    });
    objects
}

fn product_code(value: &[u8]) -> Option<String> {
    let text = str::from_utf8(value).ok()?;
    let text = text.trim_end_matches(['\0', ' ']);
    (!text.is_empty() && !text.contains(char::is_control)).then(|| text.to_owned())
}

pub(crate) fn device_id(device: &Remembered) -> Option<HexBytes> {
    HexBytes::new(device.id.as_bytes()).ok()
}

/// The first few addresses; a status text has limited space.
fn addresses(nodes: &[Node]) -> String {
    let addrs: Vec<_> = nodes
        .iter()
        .map(|node: &Node| -> SocketAddrV4 { node.addr })
        .take(4)
        .map(|addr| addr.ip().to_string())
        .collect();
    addrs.join(", ")
}
