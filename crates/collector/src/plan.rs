//! Which requests make up one reading.
//!
//! The known device answers one request per object with every property. Splitting is a safety net
//! for devices or firmware with a lower limit, so it is kept simple: when a request is not
//! answered in full, the rest is asked for in smaller requests, and what worked is used from then
//! on. Lost packets can cause a split that is not needed, and a property can be unavailable only
//! for a while. Therefore everything learned is forgotten after an hour.

use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddrV4;
use std::time::Duration;

use nichikon_echonet::{Eoj, Epc, UniqueId};
use nichikon_protocol::{
    self as protocol, HexBytes, MAX_OBJECTS_PER_SAMPLE, ObjectCode, RawValues,
    properties::required_for,
};
use tokio::time::Instant;

use crate::device::Device;

/// Requests that one reading may use in addition to the planned ones.
const MAX_EXTRA_REQUESTS: usize = 8;
/// No further request is made for a reading that has taken this long.
const TIME_LIMIT: Duration = Duration::from_secs(20);
/// How long to use what was learned about the device.
const MEMORY: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Batch {
    eoj: Eoj,
    epcs: Vec<Epc>,
    /// Properties that the device does not give even when asked for them alone. They stay in the
    /// request, because this costs nothing and shows when they become available.
    refused: Vec<Epc>,
}

impl Batch {
    fn new(eoj: Eoj, epcs: Vec<Epc>) -> Self {
        Self {
            eoj,
            epcs,
            refused: Vec::new(),
        }
    }
}

/// The requests for one device.
#[derive(Debug)]
pub(crate) struct Plan {
    addr: SocketAddrV4,
    id: UniqueId,
    full: Vec<Batch>,
    batches: Vec<Batch>,
    learned: Option<Instant>,
}

/// State of one reading.
struct Reading<'a, D> {
    device: &'a D,
    addr: SocketAddrV4,
    started: Instant,
    extra: usize,
    values: RawValues,
}

/// What came of asking for properties in smaller groups.
#[derive(Default)]
struct Split {
    worked: Vec<Vec<Epc>>,
    failed: Vec<Epc>,
    /// Not asked for, because the reading reached its limits.
    open: Vec<Vec<Epc>>,
}

impl Plan {
    /// One request for each object that has required properties, or `None` if there is none.
    pub(crate) fn new(addr: SocketAddrV4, id: UniqueId, instances: &[Eoj]) -> Option<Self> {
        let full: Vec<Batch> = instances
            .iter()
            .filter_map(|eoj| {
                let class = ObjectCode::from_bytes(eoj.bytes()).class();
                let epcs: Vec<_> = required_for(class).map(|epc| Epc(epc.get())).collect();
                (!epcs.is_empty()).then(|| Batch::new(*eoj, epcs))
            })
            .take(MAX_OBJECTS_PER_SAMPLE)
            .collect();
        (!full.is_empty()).then(|| Self {
            addr,
            id,
            batches: full.clone(),
            full,
            learned: None,
        })
    }

    pub(crate) fn addr(&self) -> SocketAddrV4 {
        self.addr
    }

    /// An object that has the properties common to all device objects.
    pub(crate) fn any_object(&self) -> Eoj {
        self.full[0].eoj
    }

    async fn is_there<D: Device>(&self, device: &D) -> bool {
        let node = device.identify(self.addr).await;
        node.is_some_and(|node| node.unique_id.as_ref() == Some(&self.id))
    }

    /// Reads everything. The result is empty if the device does not answer.
    pub(crate) async fn read<D: Device>(&mut self, device: &D) -> RawValues {
        if self.learned.is_some_and(|since| since.elapsed() >= MEMORY) {
            self.batches = self.full.clone();
            self.learned = None;
        }
        let mut reading = Reading {
            device,
            addr: self.addr,
            started: Instant::now(),
            extra: MAX_EXTRA_REQUESTS,
            values: RawValues::new(),
        };
        let mut next = Vec::new();
        for (index, batch) in self.batches.iter().enumerate() {
            if reading.is_late() {
                next.extend_from_slice(&self.batches[index..]);
                break;
            }
            let missing: Vec<_> = match reading.ask(batch.eoj, &batch.epcs).await {
                Some(got) => {
                    let known = |epc: &Epc| got.contains(epc) || batch.refused.contains(epc);
                    batch.epcs.iter().copied().filter(|e| !known(e)).collect()
                }
                // Before asking a silent device for more, make sure that it is there at all.
                None if reading.values.is_empty() && !self.is_there(device).await => {
                    return RawValues::new();
                }
                None => batch.epcs.clone(),
            };
            if missing.is_empty() {
                next.push(batch.clone());
                continue;
            }
            let split = reading.split(batch.eoj, missing, batch.epcs.len()).await;
            tracing::info!(
                object = %batch.eoj,
                requested = batch.epcs.len(),
                unavailable = ?split.failed,
                "a request was not answered in full; using smaller ones"
            );
            let moved: Vec<_> = split.worked.iter().chain(&split.open).flatten().collect();
            let mut rest = batch.clone();
            rest.epcs.retain(|epc| !moved.contains(&epc));
            rest.refused.extend(split.failed);
            // A request that gives nothing is useless, and may be the one that is not answered.
            if rest.epcs.iter().any(|epc| !rest.refused.contains(epc)) {
                next.push(rest);
            }
            for epcs in split.worked.into_iter().chain(split.open) {
                next.push(Batch::new(batch.eoj, epcs));
            }
        }
        if next != self.batches {
            self.batches = next;
            self.learned.get_or_insert_with(Instant::now);
        }
        reading.values
    }
}

impl<D: Device> Reading<'_, D> {
    fn is_late(&self) -> bool {
        self.started.elapsed() >= TIME_LIMIT
    }

    /// Makes one request, keeps the values and returns their codes, or `None` without an answer.
    async fn ask(&mut self, eoj: Eoj, epcs: &[Epc]) -> Option<Vec<Epc>> {
        let reply = self.device.get(self.addr, eoj, epcs).await?;
        let mut got = Vec::new();
        let mut values = BTreeMap::new();
        for (epc, value) in reply.values {
            // Refuses empty values, which stand for a property that cannot be read.
            if let (Ok(code), Ok(value)) = (protocol::Epc::new(epc.0), HexBytes::new(value)) {
                values.insert(code, value);
                got.push(epc);
            }
        }
        if !values.is_empty() {
            let object = ObjectCode::from_bytes(eoj.bytes());
            self.values.entry(object).or_default().extend(values);
        }
        Some(got)
    }

    /// Asks for `missing`, which did not come with a request for `requested` properties.
    async fn split(&mut self, eoj: Eoj, missing: Vec<Epc>, requested: usize) -> Split {
        let mut split = Split::default();
        let mut queue = VecDeque::new();
        if missing.len() < requested {
            queue.push_back(missing);
        } else {
            halve(missing, &mut queue, &mut split.failed);
        }
        while let Some(epcs) = queue.pop_front() {
            if self.extra == 0 || self.is_late() {
                split.open.push(epcs);
                continue;
            }
            self.extra -= 1;
            let got = self.ask(eoj, &epcs).await.unwrap_or_default();
            if got.is_empty() {
                halve(epcs, &mut queue, &mut split.failed);
                continue;
            }
            let (got, rest): (Vec<_>, Vec<_>) = epcs.into_iter().partition(|e| got.contains(e));
            split.worked.push(got);
            if !rest.is_empty() {
                queue.push_front(rest);
            }
        }
        split
    }
}

/// Queues both halves of a failed request. A single property cannot be split any further.
fn halve(mut epcs: Vec<Epc>, queue: &mut VecDeque<Vec<Epc>>, failed: &mut Vec<Epc>) {
    if epcs.len() < 2 {
        failed.append(&mut epcs);
    } else {
        let second = epcs.split_off(epcs.len().div_ceil(2));
        queue.push_front(second);
        queue.push_front(epcs);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use nichikon_echonet::{GetReply, Node, Outcome};
    use nichikon_protocol::REQUIRED_PROPERTIES;

    use super::*;

    const BATTERY: Eoj = Eoj::new(0x027D, 1);
    const SOLAR: Eoj = Eoj::new(0x0279, 1);
    const PCS: Eoj = Eoj::new(0x02A5, 1);

    /// A device with limits that the simulator does not have.
    struct Picky {
        /// Properties per request; what is beyond is left out of the answer.
        truncate: usize,
        /// Requests with more properties than this are not answered.
        ignore: usize,
        refused: RefCell<Vec<Epc>>,
        present: bool,
        requests: RefCell<Vec<usize>>,
    }

    impl Default for Picky {
        fn default() -> Self {
            Self {
                truncate: 255,
                ignore: 255,
                refused: RefCell::default(),
                present: true,
                requests: RefCell::default(),
            }
        }
    }

    impl Device for Picky {
        async fn identify(&self, addr: SocketAddrV4) -> Option<Node> {
            self.requests.borrow_mut().push(0);
            self.present.then(|| Node {
                addr,
                unique_id: Some(id()),
                manufacturer: None,
                instances: Vec::new(),
            })
        }

        async fn get(&self, _: SocketAddrV4, _: Eoj, epcs: &[Epc]) -> Option<GetReply> {
            self.requests.borrow_mut().push(epcs.len());
            if !self.present || epcs.len() > self.ignore {
                tokio::time::sleep(Duration::from_secs(1)).await;
                return None;
            }
            let refused = self.refused.borrow();
            let given = epcs.iter().take(self.truncate);
            Some(GetReply {
                values: given
                    .filter(|epc| !refused.contains(epc))
                    .map(|epc| (*epc, vec![epc.0]))
                    .collect(),
                refused: Vec::new(),
            })
        }

        async fn search(&self, _: Option<UniqueId>, _: Option<SocketAddrV4>) -> Outcome {
            Outcome::NotFound
        }
    }

    impl Picky {
        /// Reads once and returns the number of values and the sizes of the requests.
        async fn read(&self, plan: &mut Plan) -> (usize, Vec<usize>) {
            let values = plan.read(self).await;
            let count = values.values().map(BTreeMap::len).sum();
            (count, self.requests.take())
        }
    }

    fn id() -> UniqueId {
        UniqueId::new([1])
    }

    fn plan() -> Plan {
        let instances = [BATTERY, SOLAR, Eoj::new(0x0130, 1), PCS];
        Plan::new("192.0.2.1:3610".parse().unwrap(), id(), &instances).unwrap()
    }

    const ALL: usize = REQUIRED_PROPERTIES.len();

    #[tokio::test(start_paused = true)]
    async fn one_request_per_object() {
        let device = Picky::default();
        let mut plan = plan();
        for _ in 0..2 {
            assert_eq!(device.read(&mut plan).await, (ALL, vec![8, 4, 6]));
        }
        assert!(Plan::new(plan.addr(), id(), &[Eoj::new(0x0130, 1)]).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_truncated_answer_is_completed_and_the_split_remembered() {
        let device = Picky {
            truncate: 3,
            ..Picky::default()
        };
        let mut plan = plan();
        let (count, requests) = device.read(&mut plan).await;
        assert_eq!((count, requests), (ALL, vec![8, 5, 2, 4, 1, 6, 3]));
        let (count, requests) = device.read(&mut plan).await;
        assert_eq!((count, requests), (ALL, vec![3, 3, 2, 3, 1, 3, 3]));
        // Later, the device gets another chance to answer everything at once.
        tokio::time::advance(MEMORY).await;
        assert_eq!(device.read(&mut plan).await.1[0], 8);
    }

    #[tokio::test(start_paused = true)]
    async fn an_ignored_request_is_split_and_the_split_remembered() {
        let device = Picky {
            ignore: 4,
            ..Picky::default()
        };
        let mut plan = plan();
        let (count, requests) = device.read(&mut plan).await;
        assert_eq!((count, requests), (ALL, vec![8, 0, 4, 4, 4, 6, 3, 3]));
        let (count, requests) = device.read(&mut plan).await;
        assert_eq!((count, requests), (ALL, vec![4, 4, 4, 3, 3]));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_property_is_asked_for_once_more_only() {
        let device = Picky::default();
        device.refused.borrow_mut().extend([Epc(0xE4), Epc(0xE1)]);
        let mut plan = plan();
        let (count, requests) = device.read(&mut plan).await;
        assert_eq!((count, requests), (ALL - 2, vec![8, 1, 4, 1, 6]));
        assert_eq!(device.read(&mut plan).await, (ALL - 2, vec![8, 4, 6]));
        // It is noticed without further requests when the property becomes available.
        device.refused.borrow_mut().clear();
        assert_eq!(device.read(&mut plan).await, (ALL, vec![8, 4, 6]));
    }

    #[tokio::test(start_paused = true)]
    async fn extra_requests_are_limited_and_progress_is_kept() {
        let device = Picky {
            ignore: 1,
            ..Picky::default()
        };
        let mut plan = plan();
        let mut counts = Vec::new();
        for _ in 0..6 {
            let (count, requests) = device.read(&mut plan).await;
            assert!(requests.len() <= ALL + 1 + MAX_EXTRA_REQUESTS);
            counts.push(count);
        }
        assert_eq!(counts.last(), Some(&ALL), "{counts:?}");
        assert_eq!(device.read(&mut plan).await.1, vec![1; ALL]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_absent_device_is_not_asked_for_more() {
        let device = Picky {
            present: false,
            ..Picky::default()
        };
        assert_eq!(device.read(&mut plan()).await, (0, vec![8, 0]));
    }
}
