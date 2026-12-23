//! Keeps track of the device: where it is, whether it answers, and what the server should know.

use std::io;
use std::net::{IpAddr, SocketAddrV4};
use std::time::Duration;

use nichikon_echonet::{Epc, Node, Outcome};
use nichikon_protocol::{DeviceState, HexBytes, RawValues, Status};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::clock::Clock;
use crate::device::Device;
use crate::plan::Plan;
use crate::schedule::Purpose;
use crate::state::{Remembered, StateFile};
use crate::uplink::{DeviceInfo, Event};

/// Pause after the first search without success. It doubles each time.
const FIRST_PAUSE: Duration = Duration::from_secs(60);
/// A device that is off for the night should not cause a sweep every few minutes.
const LONGEST_PAUSE: Duration = Duration::from_secs(60 * 60);
/// A device that stops answering is only asked at its last address for this long, because it is
/// more likely to be restarting than to have moved.
const PATIENCE: Duration = Duration::from_secs(150);

const PRODUCT_CODE: Epc = Epc(0x8C);

enum Link {
    Up(Plan),
    Down {
        search_at: Instant,
        /// Pause if the next search fails too.
        pause: Duration,
    },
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
    product_code: Option<String>,
    link: Link,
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
            known,
            failures: 0,
            product_code: None,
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
            product_code: self.product_code.clone(),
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

    /// Reads all values. `None` means that the device is not up, perhaps only since now.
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
        self.link = Link::Down {
            search_at: Instant::now() + pause,
            pause: (pause * 2).min(LONGEST_PAUSE),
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
                     if the device was replaced, delete the file and restart the collector"
                );
                let first = nodes.first();
                status.state = DeviceState::OtherDeviceFound;
                status.device_id = first
                    .and_then(|node| node.unique_id.as_ref())
                    .and_then(|id| HexBytes::new(id.as_bytes()).ok());
                status.ip = first.map(|node| IpAddr::V4(*node.addr.ip()));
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
        if self.product_code.is_none() {
            self.product_code = self.read_product_code(&plan).await;
        }
        let device = Remembered {
            id,
            addr: node.addr,
        };
        let moved = self.known.as_ref().is_some_and(|k| k.addr != device.addr);
        tracing::info!(addr = %device.addr, id = ?device.id, moved, "using the device");
        self.link = Link::Up(plan);

        let state = if moved {
            DeviceState::IpChanged
        } else {
            DeviceState::Found
        };
        let mut status = self.new_status(state);
        status.device_id = device_id(&device);
        status.product_code.clone_from(&self.product_code);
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
                self.product_code = None;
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

    async fn read_product_code(&self, plan: &Plan) -> Option<String> {
        let reply = self
            .device
            .get(plan.addr(), plan.any_object(), &[PRODUCT_CODE])
            .await?;
        let text = str::from_utf8(reply.get(PRODUCT_CODE)?).ok()?;
        let text = text.trim_end_matches(['\0', ' ']);
        (!text.is_empty() && !text.contains(char::is_control)).then(|| text.to_owned())
    }

    fn new_status(&self, state: DeviceState) -> Status {
        Status {
            ts: self.clock.now(),
            state,
            device_id: None,
            product_code: None,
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
        });
        if !unchanged {
            self.status = Some(status.clone());
            let _ = self.events.send(Event::Status(status)).await;
        }
    }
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
