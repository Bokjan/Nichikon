//! Which requests make up one reading.
//!
//! The known device answers one request per object with every property. Smaller requests are a
//! safety net for devices or firmware that do not answer, or only in part, when they are asked for
//! too much at once. A lost packet looks just the same, and so does a device that is restarting.
//! What tells them apart is that a limit is there every time. Therefore
//!
//! * a reading makes up for what is missing with further, smaller requests, whatever the reason;
//! * only if that was necessary several times in a row, the next readings start with smaller
//!   requests;
//! * this is put to the test again soon, and then less and less often if it proves right.
//!
//! An object that does not answer at all must not hold up the others. Every object is asked once
//! before anything is made up for. If one stays silent nevertheless, each of the next readings
//! asks it only once, for fewer and fewer properties, and in the end just once a minute. It is asked
//! after the others and for different properties each time, in case only some have no answer. In
//! the same way, an object for which the time was too short begins with other properties next time.
//!
//! Every reading asks for every required property, also for those that the device did not give
//! before. After that, those that are stored add the [rest](crate::rest) of what the device has.
//! This is a separate step, so that the required values do not have to wait for it.

use std::collections::{BTreeMap, VecDeque};
use std::mem;
use std::net::SocketAddrV4;
use std::time::Duration;

use nichikon_echonet::{Eoj, Epc, UniqueId};
use nichikon_protocol::{
    self as protocol, HexBytes, MAX_OBJECTS_PER_SAMPLE, ObjectCode, RawValues,
    properties::required_for,
};
use tokio::time::Instant;

use crate::device::Device;
use crate::rest::Rest;
use crate::schedule::Purpose;

/// Requests that one reading may use in addition to the planned ones.
const MAX_EXTRA_REQUESTS: usize = 8;
/// No further request is made for a reading that has taken this long.
const TIME_LIMIT: Duration = Duration::from_secs(20);
/// Longest required value that is accepted. The longest one that is needed has 32 bytes. Whatever
/// sends more is not the device, or has a fault. With this limit, the required values never fill a
/// sample.
const MAX_VALUE_BYTES: usize = 64;
/// How many readings in a row must need smaller requests before they are planned. With one packet
/// in ten lost in each direction, this happens by chance about once in 20,000 readings of an object.
const STRIKES: u32 = 3;
/// How long to use what was learned about the device before testing it for the first time.
const FIRST_REVIEW: Duration = Duration::from_secs(60);
/// The longest time between two tests.
const LAST_REVIEW: Duration = Duration::from_secs(60 * 60);

/// When to doubt something that was learned: after a pause that doubles each time it proves right.
#[derive(Debug)]
struct Review {
    at: Option<Instant>,
    pause: Duration,
}

impl Review {
    fn new() -> Self {
        Self {
            at: None,
            pause: FIRST_REVIEW,
        }
    }

    /// Whether the time has come. If so, it is over until something is learned again.
    fn is_due(&mut self) -> bool {
        self.at.take_if(|at| *at <= Instant::now()).is_some()
    }

    /// Plans the next review if there is something to doubt.
    fn plan(&mut self, learned: bool) {
        if !learned {
            *self = Self::new();
        } else if self.at.is_none() {
            self.at = Some(Instant::now() + self.pause);
            self.pause = (self.pause * 2).min(LAST_REVIEW);
        }
    }
}

/// One object of the device and what was learned about it.
#[derive(Debug)]
struct Object {
    eoj: Eoj,
    /// What to ask for, in this order. It changes when a reading had to leave out some.
    epcs: Vec<Epc>,
    /// Properties to ask for in one request.
    size: usize,
    size_review: Review,
    /// Readings in a row for which `size` was too much.
    strikes: u32,
    /// Properties that the device answers without a value. They are still in every request, because
    /// this costs nothing and shows when they become available, but not worth a further one.
    unavailable: Vec<Epc>,
    unavailable_review: Review,
    /// Readings in a row in which the object did not answer any request.
    silent: u32,
    /// Whether live readings leave it out, because it has been silent for so long. Those that are
    /// stored are only a minute apart, so they always ask it.
    rests: bool,
    /// When the reading began that asked it last.
    asked: Option<Instant>,
}

impl Object {
    fn new(eoj: Eoj, epcs: Vec<Epc>) -> Self {
        Self {
            eoj,
            size: epcs.len(),
            epcs,
            size_review: Review::new(),
            strikes: 0,
            unavailable: Vec::new(),
            unavailable_review: Review::new(),
            silent: 0,
            rests: false,
            asked: None,
        }
    }

    /// The most properties that the object answers at once, as far as this is known.
    fn known_limit(&self) -> usize {
        if self.size < self.epcs.len() {
            self.size
        } else {
            usize::MAX
        }
    }

    /// Properties to ask for in one request, fewer with each reading without an answer.
    fn request_size(&self) -> usize {
        self.size.checked_shr(self.silent).unwrap_or(0).max(1)
    }

    /// Forgets for this reading what is due for a review. Returns the size to go back to if it
    /// proves right.
    fn review(&mut self) -> Option<usize> {
        if self.unavailable_review.is_due() {
            self.unavailable.clear();
        }
        if self.silent > 0 || !self.size_review.is_due() {
            return None;
        }
        Some(mem::replace(&mut self.size, self.epcs.len()))
    }

    fn learn(&mut self, found: Findings, doubted: Option<usize>) {
        if found.cut_short {
            self.epcs.rotate_left(1);
        }
        if !found.answered {
            self.size = doubted.unwrap_or(self.size);
            let asked_for_one = self.request_size() == 1;
            self.silent += 1;
            if self.silent == STRIKES {
                tracing::warn!(object = %self.eoj, "a part of the device does not answer");
            }
            self.rests = asked_for_one && self.silent >= STRIKES;
        } else if self.silent > 0 {
            // It may have been the size, or the object is back. The review will tell.
            if self.silent >= STRIKES {
                tracing::info!(object = %self.eoj, "the part of the device answers again");
            }
            self.size = self.request_size();
            self.silent = 0;
            self.rests = false;
        } else {
            self.learn_size(&found, doubted);
        }
        self.size_review.plan(self.size < self.epcs.len());

        if !found.unavailable.is_empty() {
            tracing::info!(
                object = %self.eoj,
                properties = ?found.unavailable,
                "the device gives no value for some properties"
            );
        }
        self.unavailable.retain(|epc| !found.got.contains(epc));
        self.unavailable.extend(found.unavailable);
        self.unavailable_review.plan(!self.unavailable.is_empty());
    }

    fn learn_size(&mut self, found: &Findings, doubted: Option<usize>) {
        let is_enough = found.limit.is_none() && !found.unanswered;
        if let Some(doubted) = doubted.filter(|_| !is_enough) {
            self.size = doubted;
        } else if let Some(limit) = found.limit {
            self.strikes += 1;
            if self.strikes == STRIKES {
                self.strikes = 0;
                self.size = limit;
                tracing::info!(
                    object = %self.eoj,
                    limit,
                    "the device does not answer larger requests in full; using smaller ones"
                );
            }
        } else if is_enough {
            self.strikes = 0;
        }
    }
}

/// The requests for one device.
#[derive(Debug)]
pub(crate) struct Plan {
    addr: SocketAddrV4,
    id: UniqueId,
    /// Those with required properties.
    objects: Vec<Object>,
    /// All of them, in the order in which they are asked.
    rest: Vec<Rest>,
}

impl Plan {
    /// One request for each object that has required properties, or `None` if there is none. What
    /// else the device has is found out later, so that this does not delay the first reading.
    pub(crate) fn new(addr: SocketAddrV4, id: UniqueId, instances: &[Eoj]) -> Option<Self> {
        let objects: Vec<_> = instances
            .iter()
            .filter_map(|eoj| {
                let class = ObjectCode::from_bytes(eoj.bytes()).class();
                let epcs: Vec<_> = required_for(class).map(|epc| Epc(epc.get())).collect();
                (!epcs.is_empty()).then(|| Object::new(*eoj, epcs))
            })
            .take(MAX_OBJECTS_PER_SAMPLE)
            .collect();
        let has_required = |eoj: &Eoj| objects.iter().any(|object| object.eoj == *eoj);
        let others = instances
            .iter()
            .filter(|eoj| !has_required(eoj) && eoj.class() != Eoj::NODE.class());
        // The limit leaves no room for others if there are too many that are required.
        let rest = objects.iter().map(|object| &object.eoj).chain(others);
        let rest = rest
            .take(MAX_OBJECTS_PER_SAMPLE)
            .map(|eoj| Rest::new(*eoj))
            .collect();
        (!objects.is_empty()).then_some(Self {
            addr,
            id,
            objects,
            rest,
        })
    }

    pub(crate) fn addr(&self) -> SocketAddrV4 {
        self.addr
    }

    /// All objects that the samples can have.
    pub(crate) fn objects(&self) -> Vec<Eoj> {
        self.rest.iter().map(Rest::eoj).collect()
    }

    /// Reads what is required. The result is empty if the device does not answer.
    pub(crate) async fn read<D: Device>(&mut self, device: &D, purpose: Purpose) -> RawValues {
        let mut reading = Reading {
            device,
            addr: self.addr,
            id: &self.id,
            started: Instant::now(),
            extra: MAX_EXTRA_REQUESTS,
            values: RawValues::new(),
        };
        let is_live = purpose == Purpose::Live;
        let objects = self.objects.iter_mut();
        let mut objects: Vec<_> = objects.filter(|o| !(is_live && o.rests)).collect();
        // Several silent objects can take all the time there is. So they come after the others, and
        // those that were left out the last time before those that were asked.
        objects.sort_by_key(|object| (object.silent > 0, object.asked));
        let mut asked = Vec::new();
        for object in objects {
            if reading.is_late() {
                break;
            }
            object.asked = Some(reading.started);
            let doubted = object.review();
            let Some(found) = reading.ask_as_planned(object).await else {
                return RawValues::new();
            };
            asked.push((object, doubted, found));
        }
        // An object that said nothing may use up all further requests, so it comes last.
        asked.sort_by_key(|(_, _, found)| !found.answered);
        for (object, doubted, mut found) in asked {
            reading.make_up(object, &mut found).await;
            object.learn(found, doubted);
        }
        reading.values
    }

    /// Adds what else the device has. This can be cancelled at any moment, and what was read until
    /// then has been added.
    pub(crate) async fn add_rest<D: Device>(
        &mut self,
        device: &D,
        deadline: Instant,
        values: &mut RawValues,
    ) {
        // If the first one takes all the time there is, the next reading begins with the others. If
        // a later one is cut off, the next reading begins with that one.
        for turn in 0..self.rest.len() {
            // An object that gets no time at all is not to blame.
            if Instant::now() >= deadline {
                return;
            }
            let index = if turn == 0 {
                self.rest.rotate_left(1);
                self.rest.len() - 1
            } else {
                0
            };
            let rest = &mut self.rest[index];
            let object = self.objects.iter().find(|object| object.eoj == rest.eoj());
            // Asking an object that has just been silent would only take time.
            if object.is_none_or(|object| object.silent == 0) {
                let limit = object.map_or(usize::MAX, Object::known_limit);
                rest.read(device, self.addr, limit, deadline, values).await;
            }
            if turn > 0 && Instant::now() < deadline {
                self.rest.rotate_left(1);
            }
        }
    }
}

/// State of one reading.
struct Reading<'a, D> {
    device: &'a D,
    addr: SocketAddrV4,
    id: &'a UniqueId,
    started: Instant,
    /// Further requests that may be made.
    extra: usize,
    values: RawValues,
}

/// What one reading says about an object.
#[derive(Default)]
struct Findings {
    got: Vec<Epc>,
    /// Properties that were asked for twice and answered without a value.
    unavailable: Vec<Epc>,
    /// The most properties that came at once, if smaller requests gave what a planned one did not.
    limit: Option<usize>,
    /// Whether a planned request was not answered at all.
    unanswered: bool,
    /// Whether any request was answered.
    answered: bool,
    /// Whether there was no time for some requests.
    cut_short: bool,
    gaps: Vec<Gap>,
}

/// What a planned request did not give.
struct Gap {
    /// Requests that may give it.
    queue: VecDeque<Vec<Epc>>,
    /// The most properties that came at once.
    most: usize,
}

impl<D: Device> Reading<'_, D> {
    fn is_late(&self) -> bool {
        self.started.elapsed() >= TIME_LIMIT
    }

    async fn is_there(&self) -> bool {
        let node = self.device.identify(self.addr).await;
        node.is_some_and(|node| node.unique_id.as_ref() == Some(self.id))
    }

    /// Makes the planned requests for one object, or returns `None` if the device is not there.
    async fn ask_as_planned(&mut self, object: &Object) -> Option<Findings> {
        let mut found = Findings::default();
        for planned in object.epcs.chunks(object.request_size()) {
            if self.is_late() {
                found.cut_short = true;
                break;
            }
            let answer = self.ask(object.eoj, planned).await;
            // Before asking a silent device for more, make sure that it is there at all.
            if answer.is_none() && self.values.is_empty() && !self.is_there().await {
                return None;
            }
            found.answered |= answer.is_some();
            if object.silent > 0 && !found.answered {
                // One question is enough to see that nothing has changed.
                found.cut_short = true;
                break;
            }
            found.unanswered |= answer.is_none();
            let is_answered = answer.is_some();
            let got = answer.unwrap_or_default();
            let mut missing = without(planned, &got);
            missing.retain(|epc| !object.unavailable.contains(epc));
            let mut queue = VecDeque::new();
            if !got.is_empty() {
                queue.push_back(missing);
            } else if is_answered && missing.len() == 1 {
                found.unavailable.extend(missing);
            } else {
                halve(missing, &mut queue);
            }
            let most = got.len();
            found.got.extend(got);
            found.gaps.push(Gap { queue, most });
        }
        Some(found)
    }

    /// Tries to get what is still missing with smaller requests.
    async fn make_up(&mut self, object: &Object, found: &mut Findings) {
        for Gap {
            mut queue,
            mut most,
        } in mem::take(&mut found.gaps)
        {
            let mut gained = false;
            while let Some(epcs) = queue.pop_front() {
                if epcs.is_empty() {
                    continue;
                }
                if self.extra == 0 || self.is_late() {
                    found.cut_short = true;
                    break;
                }
                self.extra -= 1;
                let answer = self.ask(object.eoj, &epcs).await;
                found.answered |= answer.is_some();
                match answer {
                    None => halve(epcs, &mut queue),
                    Some(got) if got.is_empty() => found.unavailable.extend(epcs),
                    Some(got) => {
                        gained = true;
                        most = most.max(got.len());
                        queue.push_front(without(&epcs, &got));
                        found.got.extend(got);
                    }
                }
            }
            if gained {
                found.limit = Some(found.limit.map_or(most, |limit| limit.min(most)));
            }
        }
    }

    /// Makes one request, keeps the values and returns their codes, or `None` without an answer.
    async fn ask(&mut self, eoj: Eoj, epcs: &[Epc]) -> Option<Vec<Epc>> {
        let reply = self.device.get(self.addr, eoj, epcs).await?;
        let mut got = Vec::new();
        let mut values = BTreeMap::new();
        for (epc, value) in reply.values {
            if value.len() > MAX_VALUE_BYTES {
                tracing::debug!(%eoj, %epc, bytes = value.len(), "ignoring an absurdly long value");
                continue;
            }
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
}

fn without(epcs: &[Epc], got: &[Epc]) -> Vec<Epc> {
    let missing = |epc: &Epc| !got.contains(epc);
    epcs.iter().copied().filter(missing).collect()
}

/// Queues both halves of a request without an answer. A single property has to wait for the next
/// reading.
fn halve(mut epcs: Vec<Epc>, queue: &mut VecDeque<Vec<Epc>>) {
    if epcs.len() > 1 {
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
        /// Requests of this reading that are lost, by position.
        lose: Vec<usize>,
        refused: RefCell<Vec<Epc>>,
        /// Objects that answer nothing.
        silent: Vec<Eoj>,
        /// Properties of one object that keep a request from being answered.
        mute: (Eoj, Vec<Epc>),
        present: bool,
        requests: RefCell<Vec<usize>>,
    }

    impl Default for Picky {
        fn default() -> Self {
            Self {
                truncate: 255,
                ignore: 255,
                lose: Vec::new(),
                refused: RefCell::default(),
                silent: Vec::new(),
                mute: (BATTERY, Vec::new()),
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

        async fn get(&self, _: SocketAddrV4, eoj: Eoj, epcs: &[Epc]) -> Option<GetReply> {
            let position = self.requests.borrow().len();
            self.requests.borrow_mut().push(epcs.len());
            let (object, mute) = &self.mute;
            let is_mute = *object == eoj && epcs.iter().any(|epc| mute.contains(epc));
            let is_lost = self.lose.contains(&position) || self.silent.contains(&eoj) || is_mute;
            if !self.present || is_lost || epcs.len() > self.ignore {
                // Two attempts, as in reality.
                tokio::time::sleep(Duration::from_secs(6)).await;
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

        /// It tells nothing about what else it has. That is tested with [`rest`](crate::rest).
        async fn get_once(&self, _: SocketAddrV4, _: Eoj, _: &[Epc]) -> Option<GetReply> {
            Some(GetReply::default())
        }

        async fn search(&self, _: Option<UniqueId>, _: Option<SocketAddrV4>) -> Outcome {
            Outcome::NotFound
        }
    }

    impl Picky {
        /// Reads once and returns the number of values and the sizes of the requests.
        async fn read(&self, plan: &mut Plan) -> (usize, Vec<usize>) {
            let minute = jiff::Timestamp::UNIX_EPOCH;
            self.read_for(Purpose::Minute(minute), plan).await
        }

        async fn read_for(&self, purpose: Purpose, plan: &mut Plan) -> (usize, Vec<usize>) {
            let values = plan.read(self, purpose).await;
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

    /// Number of properties that are read from an object.
    fn number_of(eoj: Eoj) -> usize {
        required_for(ObjectCode::from_bytes(eoj.bytes()).class()).count()
    }

    /// Sizes of the requests of a normal reading, one for each object.
    fn one_each() -> Vec<usize> {
        [BATTERY, SOLAR, PCS].map(number_of).to_vec()
    }

    /// Sizes of the two requests into which one is split.
    fn halves(size: usize) -> [usize; 2] {
        [size.div_ceil(2), size / 2]
    }

    #[tokio::test(start_paused = true)]
    async fn one_request_per_object() {
        let device = Picky::default();
        let mut plan = plan();
        for _ in 0..2 {
            assert_eq!(device.read(&mut plan).await, (ALL, one_each()));
        }
        assert!(Plan::new(plan.addr(), id(), &[Eoj::new(0x0130, 1)]).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_truncated_answer_is_completed_and_the_limit_learned() {
        let device = Picky {
            truncate: 3,
            ..Picky::default()
        };
        let mut plan = plan();
        for _ in 0..STRIKES {
            let (count, requests) = device.read(&mut plan).await;
            assert_eq!(
                (count, requests),
                (ALL, [one_each(), vec![10, 7, 4, 1, 2, 3]].concat())
            );
        }
        let (count, requests) = device.read(&mut plan).await;
        assert_eq!((count, requests), (ALL, vec![3, 3, 3, 3, 1, 3, 2, 3, 3]));
    }

    #[tokio::test(start_paused = true)]
    async fn an_ignored_request_is_split_and_the_limit_learned() {
        let device = Picky {
            ignore: 6,
            ..Picky::default()
        };
        let mut plan = plan();
        for _ in 0..STRIKES {
            let (count, requests) = device.read(&mut plan).await;
            assert_eq!((count, requests), (ALL, vec![13, 0, 5, 6, 7, 4, 3, 6]));
        }
        let (count, requests) = device.read(&mut plan).await;
        assert_eq!((count, requests), (ALL, vec![6, 6, 1, 5, 6]));
    }

    #[tokio::test(start_paused = true)]
    async fn a_real_limit_is_tested_less_and_less_often() {
        let device = Picky {
            ignore: 6,
            ..Picky::default()
        };
        let mut plan = plan();
        let begin = Instant::now();
        let mut tests = Vec::new();
        for _ in 0..60 * 24 {
            let (count, requests) = device.read(&mut plan).await;
            assert_eq!(count, ALL);
            if requests[0] == number_of(BATTERY) {
                tests.push(begin.elapsed().as_secs() / 60);
            }
            tokio::time::advance(Duration::from_secs(60)).await;
        }
        // The first ones are those that taught it.
        assert_eq!(tests[..STRIKES as usize], [0, 1, 2]);
        assert!((20..40).contains(&tests.len()), "{tests:?}");
        // A new firmware without the limit is noticed.
        let device = Picky::default();
        for _ in 0..61 {
            tokio::time::advance(Duration::from_secs(60)).await;
            device.read(&mut plan).await;
        }
        assert_eq!(device.read(&mut plan).await, (ALL, one_each()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_lost_packet_does_not_change_the_plan() {
        let mut device = Picky::default();
        let mut plan = plan();
        for lost in 0..12 {
            device.lose = vec![lost % 4, lost % 4 + 1];
            let (count, requests) = device.read(&mut plan).await;
            assert!((ALL - 1..=ALL).contains(&count), "{lost}: {count}");
            assert!(requests.len() <= 3 + 1 + 4, "{lost}: {requests:?}");
            device.lose.clear();
            let next = device.read(&mut plan).await;
            assert_eq!(next, (ALL, one_each()), "{lost}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_limit_learned_by_accident_is_forgotten_soon() {
        let [battery, solar, pcs] = [BATTERY, SOLAR, PCS].map(number_of);
        let mut device = Picky::default();
        let mut plan = plan();
        for _ in 0..STRIKES {
            device.lose = vec![0];
            device.read(&mut plan).await;
        }
        device.lose.clear();
        let (count, requests) = device.read(&mut plan).await;
        assert_eq!(
            (count, requests),
            (ALL, [&halves(battery)[..], &[solar, pcs]].concat())
        );
        tokio::time::advance(FIRST_REVIEW).await;
        for _ in 0..2 {
            assert_eq!(device.read(&mut plan).await, (ALL, one_each()));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_given_up_when_the_device_restarts() {
        let device = Picky::default();
        let mut plan = plan();
        let everything: Vec<_> = (0x80..=0xFF).map(Epc).collect();
        device.refused.borrow_mut().extend(everything);
        // The answers are there, but empty.
        let again = one_each().into_iter().flat_map(halves).collect();
        let (count, requests) = device.read(&mut plan).await;
        assert_eq!((count, requests), (0, [one_each(), again].concat()));
        assert_eq!(device.read(&mut plan).await, (0, one_each()));
        device.refused.borrow_mut().clear();
        assert_eq!(device.read(&mut plan).await, (ALL, one_each()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_truncated_property_is_not_taken_for_an_unavailable_one_for_long() {
        let device = Picky {
            truncate: 3,
            ..Picky::default()
        };
        let mut plan = plan();
        // While everything is refused, nothing shows that the device has a limit.
        let everything: Vec<_> = (0x80..=0xFF).map(Epc).collect();
        device.refused.borrow_mut().extend(everything);
        device.read(&mut plan).await;
        device.refused.borrow_mut().clear();
        tokio::time::advance(FIRST_REVIEW).await;
        assert_eq!(device.read(&mut plan).await.0, ALL);
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_property_is_asked_for_once_more_only() {
        let device = Picky::default();
        device.refused.borrow_mut().extend([Epc(0xE4), Epc(0xE1)]);
        let mut plan = plan();
        let (count, requests) = device.read(&mut plan).await;
        assert_eq!(
            (count, requests),
            (ALL - 2, [one_each(), vec![1, 1]].concat())
        );
        assert_eq!(device.read(&mut plan).await, (ALL - 2, one_each()));
        // It is noticed without further requests when the property becomes available.
        device.refused.borrow_mut().clear();
        assert_eq!(device.read(&mut plan).await, (ALL, one_each()));
    }

    #[tokio::test(start_paused = true)]
    async fn extra_requests_are_limited_and_progress_is_kept() {
        let device = Picky {
            ignore: 1,
            ..Picky::default()
        };
        let mut plan = plan();
        let mut counts = Vec::new();
        for _ in 0..3 * STRIKES {
            let (count, requests) = device.read(&mut plan).await;
            assert!(requests.len() <= ALL + 1 + MAX_EXTRA_REQUESTS);
            counts.push(count);
        }
        assert!(counts.is_sorted(), "{counts:?}");
        assert_eq!(device.read(&mut plan).await, (ALL, vec![1; ALL]));
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_object_does_not_hold_up_the_others() {
        for silent in [BATTERY, SOLAR, PCS] {
            let given = ALL - number_of(silent);
            let mut device = Picky {
                silent: vec![silent],
                ..Picky::default()
            };
            let mut plan = plan();
            let begin = Instant::now();
            for minute in 0..30 {
                let start = begin + Duration::from_secs(60 * minute);
                tokio::time::sleep_until(start).await;
                assert_eq!(device.read(&mut plan).await.0, given, "{silent} {minute}");
                let limit = if minute == 0 { 30 } else { 7 };
                assert!(start.elapsed() < Duration::from_secs(limit), "{minute}");
            }
            // Live readings do not wait for it.
            let live = Instant::now();
            for _ in 0..40 {
                tokio::time::advance(Duration::from_secs(2)).await;
                assert_eq!(device.read_for(Purpose::Live, &mut plan).await.0, given);
            }
            assert!(live.elapsed() < Duration::from_secs(81));
            // It is back in the next stored reading, however soon that is, and then in the live
            // ones. Nothing it was silent about is held against it.
            device.read(&mut plan).await;
            device.silent.clear();
            assert_eq!(device.read(&mut plan).await.0, ALL);
            assert_eq!(device.read_for(Purpose::Live, &mut plan).await.0, ALL);
            tokio::time::advance(FIRST_REVIEW).await;
            assert_eq!(device.read(&mut plan).await, (ALL, one_each()));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_property_without_an_answer_does_not_cost_the_others() {
        for object in [BATTERY, SOLAR, PCS] {
            let count = number_of(object);
            for position in 0..count {
                let mut plan = plan();
                let of_object = |o: &&Object| o.eoj == object;
                let epc = plan.objects.iter().find(of_object).unwrap().epcs[position];
                let device = Picky {
                    mute: (object, vec![epc]),
                    ..Picky::default()
                };
                let mut complete = 0;
                for _ in 0..60 {
                    let given = device.read(&mut plan).await.0;
                    complete += usize::from(given == ALL - 1);
                    tokio::time::advance(Duration::from_secs(50)).await;
                }
                // The others are those that find out the limit and later put it to the test. Each
                // of them begins with the next property, so there are more for a larger object.
                assert!(complete >= 60 - count, "{object} {epc}: {complete}");
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn several_properties_without_an_answer_do_not_cost_the_others_for_good() {
        for object in [BATTERY, SOLAR, PCS] {
            let count = number_of(object);
            for mask in (1_u32..1 << count).filter(|mask| (2..=3).contains(&mask.count_ones())) {
                let mut plan = plan();
                let of_object = |o: &&Object| o.eoj == object;
                let epcs = plan.objects.iter().find(of_object).unwrap().epcs.clone();
                let is_mute = |position: &usize| mask >> position & 1 == 1;
                let device = Picky {
                    mute: (
                        object,
                        (0..count).filter(is_mute).map(|p| epcs[p]).collect(),
                    ),
                    ..Picky::default()
                };
                let mut given = BTreeMap::new();
                for _ in 0..60 {
                    let minute = Purpose::Minute(jiff::Timestamp::UNIX_EPOCH);
                    let mut values = plan.read(&device, minute).await;
                    let object = ObjectCode::from_bytes(object.bytes());
                    for epc in values.remove(&object).unwrap_or_default().into_keys() {
                        *given.entry(epc).or_insert(0) += 1;
                    }
                    tokio::time::advance(Duration::from_secs(30)).await;
                }
                assert_eq!(given.len(), count - mask.count_ones() as usize, "{mask:b}");
                let least = given.values().min().unwrap();
                assert!(*least >= 10, "{object} {mask:b}: {given:?}");
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn many_silent_objects_do_not_hold_up_the_others_or_each_other() {
        let solar: Vec<_> = (1..=8).map(|number| Eoj::new(0x0279, number)).collect();
        let instances = [&[BATTERY], &solar[..], &[PCS]].concat();
        let mut plan = Plan::new("192.0.2.1:3610".parse().unwrap(), id(), &instances).unwrap();
        let mut device = Picky {
            silent: solar.clone(),
            ..Picky::default()
        };
        for minute in 0..60 {
            let given = device.read(&mut plan).await.0;
            assert!(
                minute < 3 || given == ALL - number_of(SOLAR),
                "{minute}: {given}"
            );
            tokio::time::advance(Duration::from_secs(30)).await;
        }
        // Whichever comes back is noticed soon, also the last one.
        for back in solar.into_iter().rev() {
            device.silent.retain(|silent| *silent != back);
            let before = device.read(&mut plan).await.0;
            let mut now = before;
            for _ in 0..3 {
                tokio::time::advance(Duration::from_secs(30)).await;
                now = now.max(device.read(&mut plan).await.0);
            }
            let expected = ALL + number_of(SOLAR) * (7 - device.silent.len());
            assert_eq!(now, expected, "{back}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_absent_device_is_not_asked_for_more() {
        let device = Picky {
            present: false,
            ..Picky::default()
        };
        assert_eq!(
            device.read(&mut plan()).await,
            (0, vec![number_of(BATTERY), 0])
        );
    }
}
