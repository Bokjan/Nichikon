//! Reads whatever else the device gives, after everything that is required.
//!
//! What to do with it is up to the server. If a property turns out to be useful later, no collector
//! has to be updated, and the past values may still be there.
//!
//! None of this is needed today, so it must not cost or delay anything that is. It gets only the
//! time that is left early in a reading, and it may be interrupted at any moment: by the end of
//! that time, by the next live reading, or by the end of the program. Therefore every value is
//! added to the sample at once, and [`Rest`] is up to date before each request.
//!
//! In each reading, every object has a turn. It is asked for its properties in the order of a list,
//! with as many in one request as it can answer. What it gives moves to the end of the list. So
//! whatever has waited longest comes first, and an interrupted turn is continued by the next one.
//!
//! How many it can answer is found out by trying:
//!
//! * If a request fails, half as many are asked for, down to a single property. If that fails too,
//!   the property is the reason. It is set aside and tried alone now and then.
//! * If a request is answered in full, twice as many are asked for. If that number was not answered
//!   before and fails, the smaller one is used again, and the larger one is tried now and then.
//!
//! A request fails if there is no answer, or one without any value. A silent one is made a second
//! time before that, because a lost packet is more likely than anything else. If an answer has only
//! a part of the values, the others are asked for once more. If that gives none of them, they are
//! set aside.
//!
//! Silence takes time that others may need. So it ends the turn if it is repeated too often, and at
//! once if the turn before gave nothing.
//!
//! "Now and then" is after a pause that doubles each time, from five minutes to an hour. The object
//! itself gets such pauses if it has given nothing in several turns, whatever the reason. What was
//! set aside in these turns is not to blame then, and is on the list again. Whatever else is due is
//! tried after the list in such a turn, in case that nothing on the list will ever be given again.
//!
//! All this has a price: a device that gives nothing for a while, and then only what comes after many
//! properties without an answer, takes hours until it gives everything.

use std::mem;
use std::net::SocketAddrV4;
use std::time::Duration;

use nichikon_echonet::{Eoj, Epc, GetReply, decode_property_map};
use nichikon_protocol::{
    self as protocol, HexBytes, MAX_RAW_BYTES, ObjectCode, RawValues,
    properties::{is_reportable, required_for},
    raw_size,
};
use tokio::time::{Instant, timeout_at};

use crate::device::Device;

/// Nothing more is read once a reading has taken this long.
pub(crate) const TIME_LIMIT: Duration = Duration::from_secs(10);
/// Time for the answer to one request. The known device takes 20 ms.
pub(crate) const REQUEST_LIMIT: Duration = Duration::from_secs(1);
const FIRST_PAUSE: Duration = Duration::from_secs(5 * 60);
const LAST_PAUSE: Duration = Duration::from_secs(60 * 60);
/// Requests without an answer that end a turn. After a turn that gave nothing, one is enough.
const SILENCES: u32 = 4;
/// Turns in a row without a value before the object gets a pause. It takes seven requests to get
/// from 128 properties, the most there can be, to one.
const FRUITLESS_TURNS: u32 = 10;
/// How long a property map is used. An update of the firmware may change it.
const MAP_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Time until it is asked for again if that failed.
const MAP_RETRY: Duration = Duration::from_secs(60 * 60);

/// A time in which something is not tried. It doubles until it is replaced by a new one.
#[derive(Debug)]
struct Pause {
    until: Option<Instant>,
    next: Duration,
}

impl Pause {
    fn new() -> Self {
        Self {
            until: None,
            next: FIRST_PAUSE,
        }
    }

    fn start(&mut self) {
        self.until = Some(Instant::now() + self.next);
        self.next = (self.next * 2).min(LAST_PAUSE);
    }

    fn is_over(&self) -> bool {
        self.until.is_none_or(|until| until <= Instant::now())
    }
}

/// A property that is not on the list, because it failed.
#[derive(Debug)]
struct Aside {
    epc: Epc,
    pause: Pause,
    /// Whether the object has given others since then, so that it is not to blame itself.
    is_certain: bool,
}

/// What is known about the properties of one object that are not required.
#[derive(Debug)]
pub(crate) struct Rest {
    eoj: Eoj,
    /// What to ask for. The next request begins with the first one.
    epcs: Vec<Epc>,
    aside: Vec<Aside>,
    /// How many to ask for in one request.
    size: usize,
    /// The most that were answered since a request of the usual size failed, or 0.
    proven: usize,
    /// A number that failed, although smaller ones were answered, and when to try it again.
    too_many: (usize, Pause),
    /// When to read the property map again. `None` until it has been read.
    map_at: Option<Instant>,
    /// Turns in a row without a value, including the present one.
    fruitless: u32,
    pause: Pause,
    /// Requests without an answer in this turn.
    silences: u32,
    /// Whether the log says that the object gives nothing.
    is_reported: bool,
}

impl Rest {
    pub(crate) fn new(eoj: Eoj) -> Self {
        Self {
            eoj,
            epcs: Vec::new(),
            aside: Vec::new(),
            size: usize::MAX,
            proven: 0,
            too_many: (usize::MAX, Pause::new()),
            map_at: None,
            fruitless: 0,
            pause: Pause::new(),
            silences: 0,
            is_reported: false,
        }
    }

    pub(crate) fn eoj(&self) -> Eoj {
        self.eoj
    }

    /// Adds what the object gives to the values, with at most `limit` properties in one request.
    pub(crate) async fn read<D: Device>(
        &mut self,
        device: &D,
        addr: SocketAddrV4,
        limit: usize,
        deadline: Instant,
        values: &mut RawValues,
    ) {
        if !self.begin() {
            return;
        }
        let eoj = self.eoj;
        // `None` if the time is up, which says nothing about the object.
        let mut ask = async |epcs: &[Epc]| {
            // A request would be sent even if the time was up already.
            if Instant::now() >= deadline {
                return None;
            }
            let end = deadline.min(Instant::now() + REQUEST_LIMIT);
            let reply = timeout_at(end, device.get_once(addr, eoj, epcs)).await;
            if let Ok(Some(reply)) = &reply {
                add(values, eoj, reply);
            } else if Instant::now() >= deadline {
                return None;
            }
            Some(reply.ok().flatten())
        };
        // The list may take all the time there is, so it comes last. But if the last turn gave
        // nothing, this one may consist of a single request, and that has to be for the list.
        let is_list_first = self.fruitless > 1 && !self.epcs.is_empty();
        if !is_list_first && self.ask_for_others(&mut ask).await.is_none() {
            return;
        }
        if self.ask_for_list(limit, &mut ask).await.is_none() {
            return;
        }
        // Perhaps nothing on the list will ever be answered again, but something else would be.
        if is_list_first
            && self.fruitless > FRUITLESS_TURNS
            && self.ask_for_others(&mut ask).await.is_none()
        {
            return;
        }
        if self.fruitless >= FRUITLESS_TURNS && !self.is_reported {
            self.is_reported = true;
            tracing::info!(
                object = %self.eoj,
                "a part of the device gives no values besides the required ones, or not in time; \
                 trying again now and then"
            );
        }
    }

    /// Asks for the property map and for what is set aside, as far as they are due. `None` if the time
    /// is up.
    async fn ask_for_others(
        &mut self,
        ask: &mut impl AsyncFnMut(&[Epc]) -> Option<Option<GetReply>>,
    ) -> Option<()> {
        if self.map_at.is_none_or(|at| at <= Instant::now()) {
            // In advance, like all pauses here, because this may be interrupted.
            self.map_at = self.map_at.map(|_| Instant::now() + MAP_RETRY);
            let reply = ask(&[Epc::GET_MAP]).await?;
            self.learn_map(reply.as_ref());
        }
        // One at a time, and more only as long as they are answered.
        while let Some(epc) = self.next_aside() {
            let reply = ask(&[epc]).await?;
            if !self.learn_aside(epc, reply.as_ref()) {
                break;
            }
        }
        Some(())
    }

    /// Asks for what is on the list, until all of it had its turn or the object was silent too
    /// often. `None` if the time is up.
    async fn ask_for_list(
        &mut self,
        limit: usize,
        ask: &mut impl AsyncFnMut(&[Epc]) -> Option<Option<GetReply>>,
    ) -> Option<()> {
        let mut left = self.epcs.len();
        // How many of the first ones were missing in the last answer.
        let mut missing = 0;
        let mut is_repeated = false;
        while left > 0 && !self.is_over() {
            let most = if missing > 0 { missing } else { left };
            let count = self.size.min(limit).min(most);
            let question = self.epcs[..count].to_vec();
            let reply = ask(&question).await?;
            is_repeated = reply.is_none() && !is_repeated && self.fruitless <= 1;
            if is_repeated {
                // Most likely a packet was lost.
                self.silences += 1;
                continue;
            }
            let is_second_time = missing > 0;
            missing = 0;
            left -= match reply {
                Some(reply) if question.iter().any(|epc| reply.get(*epc).is_some()) => {
                    let given = self.learn_answer(&question, &reply);
                    missing = count - given;
                    given
                }
                Some(_) if is_second_time => self.set_aside(count),
                reply => self.learn_failure(count, reply.is_none()),
            };
        }
        Some(())
    }

    /// Begins a turn, unless there is a pause.
    fn begin(&mut self) -> bool {
        if !self.pause.is_over() {
            return false;
        }
        self.silences = 0;
        self.fruitless += 1;
        if self.fruitless >= FRUITLESS_TURNS {
            self.pause.start();
            let doubtful = self.aside.extract_if(.., |aside| !aside.is_certain);
            self.epcs.extend(doubtful.map(|aside| aside.epc));
        }
        true
    }

    /// Whether the object was silent too often to go on with this turn.
    fn is_over(&self) -> bool {
        let limit = if self.fruitless > 1 { 1 } else { SILENCES };
        self.silences >= limit
    }

    fn learn_value(&mut self) {
        self.fruitless = 0;
        self.pause = Pause::new();
        for aside in &mut self.aside {
            aside.is_certain = true;
        }
        if mem::take(&mut self.is_reported) {
            tracing::info!(
                object = %self.eoj,
                "the part of the device gives additional values again"
            );
        }
    }

    fn learn_map(&mut self, reply: Option<&GetReply>) {
        self.silences += u32::from(reply.is_none());
        let map = reply.and_then(|reply| reply.get(Epc::GET_MAP));
        let mut new = map.and_then(|map| rest(self.eoj, map)).unwrap_or_default();
        if new.is_empty() {
            return;
        }
        self.map_at = Some(Instant::now() + MAP_AGE);
        self.epcs.retain(|epc| new.contains(epc));
        self.aside.retain(|aside| new.contains(&aside.epc));
        let aside: Vec<_> = self.aside.iter().map(|aside| aside.epc).collect();
        new.retain(|epc| !self.epcs.contains(epc) && !aside.contains(epc));
        self.epcs.splice(..0, new);
    }

    /// The property set aside that has been due for the longest time, if there is any. Its next
    /// pause begins.
    fn next_aside(&mut self) -> Option<Epc> {
        let due = self.aside.iter_mut().filter(|aside| aside.pause.is_over());
        let aside = due.min_by_key(|aside| aside.pause.until)?;
        aside.pause.start();
        Some(aside.epc)
    }

    /// Returns whether there was a value.
    fn learn_aside(&mut self, epc: Epc, reply: Option<&GetReply>) -> bool {
        self.silences += u32::from(reply.is_none());
        let is_given = reply.is_some_and(|reply| reply.get(epc).is_some());
        if is_given {
            self.learn_value();
            self.aside.retain(|aside| aside.epc != epc);
            self.epcs.push(epc);
        }
        is_given
    }

    /// Takes in values for some or all of the first properties, and returns how many.
    fn learn_answer(&mut self, question: &[Epc], reply: &GetReply) -> usize {
        self.learn_value();
        let count = question.len();
        let is_given = |epc: &Epc| reply.get(*epc).is_some();
        let (given, missing): (Vec<_>, Vec<_>) = question.iter().copied().partition(is_given);
        self.epcs.splice(..count, missing);
        self.epcs.extend(&given);

        self.proven = self.proven.max(count);
        if count >= self.too_many.0 {
            self.too_many = (usize::MAX, Pause::new());
        }
        // The last request of a turn may be smaller, and then it says nothing about larger ones.
        if given.len() == self.size {
            let size = self.size.saturating_mul(2);
            if size < self.too_many.0 || self.too_many.1.is_over() {
                self.size = size;
            }
        }
        given.len()
    }

    /// Takes in that a request for this many properties failed, and returns how many of them are
    /// not to be asked for any more in this turn.
    fn learn_failure(&mut self, count: usize, is_silent: bool) -> usize {
        self.silences += u32::from(is_silent || count == 1);
        if count == 1 {
            self.proven = 0;
            return self.set_aside(1);
        }
        if self.proven == 0 || count <= self.proven {
            self.proven = 0;
        } else {
            if count < self.too_many.0 {
                self.too_many = (count, Pause::new());
            }
            self.too_many.1.start();
        }
        self.size = count.div_ceil(2);
        0
    }

    /// Takes the first properties off the list, and returns how many.
    fn set_aside(&mut self, count: usize) -> usize {
        for epc in self.epcs.drain(..count) {
            let mut pause = Pause::new();
            pause.start();
            self.aside.push(Aside {
                epc,
                pause,
                is_certain: false,
            });
        }
        count
    }
}

/// The properties in a map that are not read anyway and may be reported, in order. `None` if the
/// map is damaged.
fn rest(eoj: Eoj, map: &[u8]) -> Option<Vec<Epc>> {
    let class = ObjectCode::from_bytes(eoj.bytes()).class();
    let is_wanted = |epc: &Epc| {
        protocol::Epc::new(epc.0)
            .is_ok_and(|epc| is_reportable(epc) && required_for(class).all(|other| other != epc))
    };
    let mut epcs = decode_property_map(map).ok()?;
    epcs.retain(is_wanted);
    epcs.sort();
    epcs.dedup();
    Some(epcs)
}

/// Adds values as long as the server will take the sample.
fn add(values: &mut RawValues, eoj: Eoj, reply: &GetReply) {
    let object = ObjectCode::from_bytes(eoj.bytes());
    for (epc, value) in &reply.values {
        let (Ok(epc), Ok(value)) = (protocol::Epc::new(epc.0), HexBytes::new(value.clone())) else {
            continue;
        };
        if !is_reportable(epc) {
            continue;
        }
        values.entry(object).or_default().insert(epc, value);
        if raw_size(values) > MAX_RAW_BYTES {
            tracing::debug!(%object, %epc, "leaving out a value, because the sample is full");
            if let Some(of_object) = values.get_mut(&object) {
                of_object.remove(&epc);
                if of_object.is_empty() {
                    values.remove(&object);
                }
            }
        }
    }
}

#[cfg(test)]
mod model;

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    use jiff::Timestamp;
    use nichikon_echonet::{Node, Outcome, UniqueId};
    use nichikon_protocol::REQUIRED_PROPERTIES;

    use super::*;
    use crate::plan::Plan;
    use crate::schedule::Purpose;

    const BATTERY: Eoj = Eoj::new(0x027D, 1);
    const SOLAR: Eoj = Eoj::new(0x0279, 1);
    const PCS: Eoj = Eoj::new(0x02A5, 1);
    /// An air conditioner, of which nothing is required.
    const OTHER: Eoj = Eoj::new(0x0130, 1);

    const SECOND: Duration = Duration::from_secs(1);
    const MINUTE: Duration = Duration::from_secs(60);

    /// A device whose objects all have the same properties beyond the required ones.
    struct Talkative {
        map: RefCell<Option<Vec<u8>>>,
        value: Vec<u8>,
        /// Time that every answer takes to a request that is repeated, and to one that is not.
        delays: Cell<[Duration; 2]>,
        /// Requests with more properties than this are not answered.
        ignore: usize,
        /// This object answers only what is repeated.
        silent: Cell<Option<Eoj>>,
        /// This one answers only what is not repeated.
        reversed: Option<Eoj>,
        /// These hold only for requests that are not repeated: number of the next ones that get
        /// lost, most properties in one that is answered, most values in an answer, most properties
        /// in one that is answered with values, properties that keep one from being answered, and
        /// properties without a value.
        lose: Cell<u32>,
        ignore_once: Cell<usize>,
        truncate: Cell<usize>,
        refuse_beyond: Cell<usize>,
        mute: RefCell<Vec<Epc>>,
        refused: RefCell<Vec<Epc>>,
        /// Requests that are not repeated, with their time.
        once: RefCell<Vec<(Instant, Eoj, Vec<Epc>)>>,
    }

    impl Default for Talkative {
        fn default() -> Self {
            Self {
                map: RefCell::new(Some(map(&[0x80, 0xB0]))),
                value: vec![1],
                delays: Cell::default(),
                ignore: 255,
                silent: Cell::default(),
                reversed: None,
                lose: Cell::default(),
                ignore_once: Cell::new(255),
                truncate: Cell::new(255),
                refuse_beyond: Cell::new(255),
                mute: RefCell::default(),
                refused: RefCell::default(),
                once: RefCell::default(),
            }
        }
    }

    impl Talkative {
        async fn answer(&self, epcs: &[Epc]) -> Option<GetReply> {
            let value = |epc: &Epc| match *epc {
                Epc::GET_MAP => self.map.borrow().clone(),
                _ => Some(self.value.clone()),
            };
            Some(GetReply {
                values: epcs
                    .iter()
                    .filter_map(|epc| Some((*epc, value(epc)?)))
                    .collect(),
                refused: Vec::new(),
            })
        }

        /// What was asked for once since the last call, without the times.
        fn asked(&self) -> Vec<(Eoj, Vec<u8>)> {
            let codes = |epcs: Vec<Epc>| epcs.into_iter().map(|epc| epc.0).collect();
            let asked = self.once.take().into_iter();
            asked.map(|(_, eoj, epcs)| (eoj, codes(epcs))).collect()
        }
    }

    impl Device for Talkative {
        async fn identify(&self, addr: SocketAddrV4) -> Option<Node> {
            Some(Node {
                addr,
                unique_id: Some(UniqueId::new([1])),
                manufacturer: None,
                instances: Vec::new(),
            })
        }

        async fn get(&self, _: SocketAddrV4, eoj: Eoj, epcs: &[Epc]) -> Option<GetReply> {
            tokio::time::sleep(self.delays.get()[0]).await;
            if epcs.len() > self.ignore || self.reversed == Some(eoj) {
                tokio::time::sleep(6 * SECOND).await;
                return None;
            }
            self.answer(epcs).await
        }

        async fn get_once(&self, _: SocketAddrV4, eoj: Eoj, epcs: &[Epc]) -> Option<GetReply> {
            let request = (Instant::now(), eoj, epcs.to_vec());
            self.once.borrow_mut().push(request);
            tokio::time::sleep(self.delays.get()[1]).await;
            let is_lost = self.lose.get() > 0;
            self.lose.set(self.lose.get().saturating_sub(1));
            let is_mute = epcs.iter().any(|epc| self.mute.borrow().contains(epc));
            let limit = self.ignore.min(self.ignore_once.get());
            if self.silent.get() == Some(eoj) || is_lost || is_mute || epcs.len() > limit {
                tokio::time::sleep(3 * SECOND).await;
                return None;
            }
            let given = epcs.iter().take(self.truncate.get()).copied();
            let refused = self.refused.borrow().clone();
            let is_too_much = epcs.len() > self.refuse_beyond.get();
            let given = given.filter(|epc| !is_too_much && !refused.contains(epc));
            let given: Vec<_> = given.collect();
            self.answer(&given).await
        }

        async fn search(&self, _: Option<UniqueId>, _: Option<SocketAddrV4>) -> Outcome {
            Outcome::NotFound
        }
    }

    /// A property map in its short form.
    fn map(epcs: &[u8]) -> Vec<u8> {
        [&[epcs.len() as u8], epcs].concat()
    }

    /// A property map in its long form, which has a bit for each code.
    fn long_map(epcs: impl IntoIterator<Item = u8>) -> Vec<u8> {
        let mut map = vec![0; 17];
        for epc in epcs {
            map[0] += 1;
            map[1 + usize::from(epc & 0x0F)] |= 1 << ((epc >> 4) - 8);
        }
        map
    }

    fn plan() -> Plan {
        plan_of(&[BATTERY, Eoj::NODE, OTHER, SOLAR, PCS])
    }

    fn plan_of(instances: &[Eoj]) -> Plan {
        let id = UniqueId::new([1]);
        Plan::new("192.0.2.1:3610".parse().unwrap(), id, instances).unwrap()
    }

    async fn read(device: &Talkative, plan: &mut Plan) -> RawValues {
        let deadline = Instant::now() + TIME_LIMIT;
        let purpose = Purpose::Minute(Timestamp::UNIX_EPOCH);
        let mut values = plan.read(device, purpose).await;
        plan.add_rest(device, deadline, &mut values).await;
        values
    }

    /// Reads once a minute, and returns how many of the 32 properties of [`many`] each sample has
    /// of the solar object, and how many requests it took.
    async fn read_often(device: &Talkative, plan: &mut Plan, count: usize) -> Vec<(usize, usize)> {
        let mut counts = Vec::new();
        for _ in 0..count {
            let next = Instant::now() + MINUTE;
            device.once.take();
            let values = read(device, plan).await;
            assert!(is_complete(&values));
            let of_solar = values[&ObjectCode::from_bytes(SOLAR.bytes())].keys();
            let given = of_solar.filter(|epc| many().contains(&epc.get())).count();
            let asked = device.once.take();
            let requests = asked.iter().filter(|(_, eoj, _)| *eoj == SOLAR).count();
            counts.push((given, requests));
            tokio::time::sleep_until(next).await;
        }
        counts
    }

    /// A lot of properties, none of which is required of anything.
    fn many() -> std::ops::RangeInclusive<u8> {
        0xA0..=0xBF
    }

    const MANY: usize = 32;

    /// A device with a solar object and many properties, and a plan that knows it already.
    async fn with_many() -> (Talkative, Plan) {
        let device = Talkative {
            map: RefCell::new(Some(long_map(many()))),
            ..Talkative::default()
        };
        let mut plan = plan_of(&[BATTERY, SOLAR, PCS]);
        let counts = read_often(&device, &mut plan, 2).await;
        assert_eq!(counts, [(MANY, 2), (MANY, 1)]);
        (device, plan)
    }

    fn required() -> BTreeMap<ObjectCode, Vec<protocol::Epc>> {
        let mut required = BTreeMap::<_, Vec<_>>::new();
        for (class, epc) in REQUIRED_PROPERTIES {
            required.entry(class.instance(1)).or_default().push(*epc);
        }
        required
    }

    /// Whether a sample has all required values.
    fn is_complete(values: &RawValues) -> bool {
        required().iter().all(|(object, epcs)| {
            let given = values.get(object);
            given.is_some_and(|given| epcs.iter().all(|epc| given.contains_key(epc)))
        })
    }

    /// Whether a sample has a value that is not required.
    fn has_rest(values: &RawValues, eoj: Eoj) -> bool {
        let given = values.get(&ObjectCode::from_bytes(eoj.bytes()));
        given.is_some_and(|given| given.contains_key(&protocol::Epc::new(0xB0).unwrap()))
    }

    #[tokio::test(start_paused = true)]
    async fn everything_else_is_added_in_a_second_step() {
        let device = Talkative::default();
        // 88 is required of the others.
        *device.map.borrow_mut() = Some(map(&[0x80, 0x83, 0x88, 0x8D, 0x9D, 0x9E, 0x9F, 0xB0]));
        let mut plan = plan();
        let live = plan.read(&device, Purpose::Live).await;
        assert_eq!(live.len(), 3);
        assert!(is_complete(&live));
        assert_eq!(device.asked(), []);

        let objects = [BATTERY, SOLAR, PCS, OTHER];
        let rest = |eoj| match eoj {
            OTHER => vec![0x80, 0x88, 0xB0],
            _ => vec![0x80, 0xB0],
        };
        let maps = objects.map(|eoj| [(eoj, vec![0x9F]), (eoj, rest(eoj))]);
        let mut expected = required();
        for eoj in objects {
            let epcs = expected
                .entry(ObjectCode::from_bytes(eoj.bytes()))
                .or_default();
            epcs.extend(
                rest(eoj)
                    .into_iter()
                    .map(|e| protocol::Epc::new(e).unwrap()),
            );
            epcs.sort();
        }
        for asked in [maps.concat(), objects.map(|eoj| (eoj, rest(eoj))).to_vec()] {
            let values = read(&device, &mut plan).await;
            let given = values
                .iter()
                .map(|(object, values)| (*object, values.keys().copied().collect()));
            assert_eq!(given.collect::<BTreeMap<_, Vec<_>>>(), expected);
            assert_eq!(device.asked(), asked);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_object_is_left_alone_for_longer_and_longer() {
        let device = Talkative::default();
        let mut plan = plan();
        // Once before the map is known, and once after that.
        // In the first turn after a value, the silence is not expected. When all properties have been
        // set aside, there is nothing to ask for in some of the turns.
        let before = vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        let after = vec![0, 0, 0, 0, 1, 6, 7, 9];
        for mut expected in [before, after] {
            device.silent.set(Some(SOLAR));
            device.once.take();
            let begin = Instant::now();
            for minute in 0..24 * 60 {
                tokio::time::sleep_until(begin + MINUTE * minute).await;
                let values = read(&device, &mut plan).await;
                assert!(is_complete(&values), "{minute}");
                assert!(!has_rest(&values, SOLAR));
                for eoj in [BATTERY, PCS, OTHER] {
                    assert!(has_rest(&values, eoj), "{minute} {eoj}");
                }
            }
            let asked = device.once.take();
            let of_solar = asked.iter().filter(|(_, eoj, _)| *eoj == SOLAR);
            let minutes: Vec<_> = of_solar
                .map(|(time, ..)| (*time - begin).as_secs() / 60)
                .collect();
            expected.extend([14, 24, 44]);
            expected.extend((84..24 * 60).step_by(60));
            assert_eq!(minutes, expected);

            device.silent.set(None);
            tokio::time::sleep(LAST_PAUSE).await;
            assert!(has_rest(&read(&device, &mut plan).await, SOLAR));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_rest_gets_only_the_time_that_is_left() {
        let device = Talkative::default();
        let mut plan = plan();
        // The required values take 12 seconds.
        device.delays.set([4 * SECOND, Duration::ZERO]);
        assert!(is_complete(&read(&device, &mut plan).await));
        assert_eq!(device.asked(), []);

        // They take 7.5 seconds, so there are 2.5 left, which are not enough for the third request.
        device.delays.set([5 * SECOND / 2, 9 * SECOND / 10]);
        let begin = Instant::now();
        let values = read(&device, &mut plan).await;
        assert_eq!(begin.elapsed(), TIME_LIMIT);
        assert!(is_complete(&values));
        assert!(has_rest(&values, BATTERY));
        assert!(!has_rest(&values, SOLAR));
        assert_eq!(device.asked().len(), 3);

        // Nothing of that is held against the objects.
        device.delays.set([Duration::ZERO; 2]);
        let values = read(&device, &mut plan).await;
        for eoj in [BATTERY, SOLAR, PCS, OTHER] {
            assert!(has_rest(&values, eoj), "{eoj}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_object_that_always_runs_out_of_time_makes_room_for_the_others() {
        // There are 0.7 seconds left for the rest, and each request takes longer.
        let device = Talkative::default();
        device.delays.set([31 * SECOND / 10, 9 * SECOND / 10]);
        let mut plan = plan();
        let mut asked = Vec::new();
        for _ in 0..4 * FRUITLESS_TURNS {
            assert!(is_complete(&read(&device, &mut plan).await));
            asked.extend(device.asked().into_iter().map(|(eoj, _)| eoj));
        }
        // They take turns, and then all are paused, until the first one gets another chance.
        let expected = [BATTERY, SOLAR, PCS, OTHER];
        assert_eq!(asked, expected.repeat(FRUITLESS_TURNS as usize));
        read(&device, &mut plan).await;
        assert_eq!(device.asked(), []);
        tokio::time::sleep(FIRST_PAUSE).await;
        read(&device, &mut plan).await;
        assert_eq!(device.asked().len(), 1);
        // Once is enough for the next pause, which is longer.
        tokio::time::sleep(FIRST_PAUSE).await;
        for _ in 0..12 {
            read(&device, &mut plan).await;
        }
        let of_battery = |asked: Vec<(Eoj, Vec<u8>)>| asked.iter().any(|(eoj, _)| *eoj == BATTERY);
        assert!(!of_battery(device.asked()));

        device.delays.set([Duration::ZERO; 2]);
        tokio::time::sleep(LAST_PAUSE).await;
        assert!(has_rest(&read(&device, &mut plan).await, BATTERY));

        // Now and then does not count.
        for _ in 0..2 * FRUITLESS_TURNS {
            device.delays.set([31 * SECOND / 10, 9 * SECOND / 10]);
            read(&device, &mut plan).await;
            device.delays.set([Duration::ZERO; 2]);
            assert!(has_rest(&read(&device, &mut plan).await, BATTERY));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_that_takes_long_is_not_waited_for() {
        let device = Talkative::default();
        device.silent.set(Some(BATTERY));
        let begin = Instant::now();
        let values = read(&device, &mut plan()).await;
        assert_eq!(begin.elapsed(), SECOND);
        assert!(has_rest(&values, SOLAR));
    }

    #[tokio::test(start_paused = true)]
    async fn an_object_silent_about_required_values_is_not_asked_for_others() {
        let device = Talkative {
            reversed: Some(SOLAR),
            ..Talkative::default()
        };
        let mut plan = plan();
        // The first reading takes too long for any more.
        for _ in 0..3 {
            read(&device, &mut plan).await;
        }
        let asked = device.asked();
        assert!(asked.iter().any(|(eoj, _)| *eoj == PCS));
        assert!(asked.iter().all(|(eoj, _)| *eoj != SOLAR), "{asked:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn it_can_be_interrupted_at_any_moment() {
        let device = Talkative::default();
        device.delays.set([Duration::ZERO, SECOND / 100]);
        for millis in 0..100 {
            let mut plan = plan();
            let mut values = RawValues::new();
            let deadline = Instant::now() + TIME_LIMIT;
            let rest = plan.add_rest(&device, deadline, &mut values);
            let _ = tokio::time::timeout(Duration::from_millis(millis), rest).await;
            // Two requests for each object.
            assert!(values.len() as u64 >= (millis / 20).min(4), "{millis}");
            let values = read(&device, &mut plan).await;
            for eoj in [BATTERY, SOLAR, PCS, OTHER] {
                assert!(has_rest(&values, eoj), "{millis} {eoj}");
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_unusable_map_is_asked_for_again() {
        // There is none, it is damaged, or it has only what is required or never reported.
        for unusable in [None, Some(vec![5, 0x80]), Some(map(&[0x9F, 0x83]))] {
            let device = Talkative::default();
            let usable = device.map.replace(unusable);
            let mut plan = plan();
            let begin = Instant::now();
            for minute in 0..200 {
                tokio::time::sleep_until(begin + MINUTE * minute).await;
                assert_eq!(read(&device, &mut plan).await.len(), 3);
            }
            let asked = device.once.take();
            let of_other = asked.iter().filter(|(_, eoj, _)| *eoj == OTHER);
            let minutes: Vec<_> = of_other
                .map(|(time, ..)| (*time - begin).as_secs() / 60)
                .collect();
            assert_eq!(minutes, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 14, 24, 44, 84, 144]);

            device.map.replace(usable);
            tokio::time::sleep(LAST_PAUSE).await;
            assert!(has_rest(&read(&device, &mut plan).await, OTHER));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_changed_map_is_noticed_within_a_day() {
        let device = Talkative::default();
        let mut plan = plan();
        assert_eq!(count_of(&read(&device, &mut plan).await, OTHER), 2);
        let of_maps = |device: &Talkative| {
            let asked = device.asked().into_iter();
            asked.filter(|(_, epcs)| *epcs == [0x9F]).count()
        };
        assert_eq!(of_maps(&device), 4);
        device.map.replace(Some(map(&[0x80, 0xB0, 0xB1])));
        tokio::time::sleep(MAP_AGE - MINUTE).await;
        read(&device, &mut plan).await;
        assert_eq!(of_maps(&device), 0);
        tokio::time::sleep(MINUTE).await;
        assert_eq!(count_of(&read(&device, &mut plan).await, OTHER), 3);
        assert_eq!(of_maps(&device), 4);
        assert_eq!(count_of(&read(&device, &mut plan).await, OTHER), 3);
        assert_eq!(of_maps(&device), 0);

        // Without a usable answer, the old one stays in use.
        device.map.replace(Some(map(&[0x80, 0xB2, 0xB3, 0xB4])));
        for unusable in [None, Some(vec![5, 0x80]), Some(map(&[0x9F]))] {
            let usable = device.map.replace(unusable);
            tokio::time::sleep(MAP_AGE).await;
            for expected in [4, 0] {
                assert_eq!(count_of(&read(&device, &mut plan).await, OTHER), 3);
                assert_eq!(of_maps(&device), expected);
            }
            device.map.replace(usable);
        }
        tokio::time::sleep(LAST_PAUSE).await;
        assert_eq!(count_of(&read(&device, &mut plan).await, OTHER), 4);
    }

    fn count_of(values: &RawValues, eoj: Eoj) -> usize {
        values[&ObjectCode::from_bytes(eoj.bytes())].len()
    }

    #[tokio::test(start_paused = true)]
    async fn an_object_with_a_limit_gives_everything_in_smaller_parts() {
        for limit in [1, 3, 5, 31] {
            let (device, mut plan) = with_many().await;
            device.ignore_once.set(limit);
            let counts = read_often(&device, &mut plan, 200).await;
            let begin = counts.iter().position(|(given, _)| *given == MANY).unwrap();
            assert!(begin <= 5, "{limit}: {counts:?}");
            // Later attempts do not cost any value.
            let after = &counts[begin..];
            assert!(after.iter().all(|(given, _)| *given == MANY));
            let least = after.iter().map(|(_, requests)| *requests).min().unwrap();
            assert!(least <= 2 * MANY.div_ceil(limit), "{counts:?}");
            // Whether there still is a limit is tried less and less often.
            let tests = after
                .iter()
                .filter(|(_, requests)| *requests > least)
                .count();
            assert!((4..=7).contains(&tests), "{limit}: {counts:?}");

            device.ignore_once.set(255);
            read_often(&device, &mut plan, 61).await;
            let counts = read_often(&device, &mut plan, 1).await;
            assert_eq!(counts, [(MANY, 1)], "{limit}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn earlier_limits_do_not_make_the_next_one_last_longer() {
        let (device, mut plan) = with_many().await;
        // Long enough for the longest pause between two attempts at more.
        device.ignore_once.set(10);
        read_often(&device, &mut plan, 300).await;
        // A smaller limit for a short time.
        device.ignore_once.set(3);
        read_often(&device, &mut plan, 3).await;
        device.ignore_once.set(10);
        let counts = read_often(&device, &mut plan, 12).await;
        assert_eq!(counts[11], (MANY, 4), "{counts:?}");
        // The same limit again after some time without one.
        read_often(&device, &mut plan, 300).await;
        device.ignore_once.set(255);
        read_often(&device, &mut plan, 100).await;
        device.ignore_once.set(10);
        read_often(&device, &mut plan, 3).await;
        device.ignore_once.set(255);
        let counts = read_often(&device, &mut plan, 12).await;
        assert_eq!(counts[11], (MANY, 1), "{counts:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_truncated_answer_is_completed_at_once() {
        for limit in [1, 7, 31] {
            let (device, mut plan) = with_many().await;
            device.truncate.set(limit);
            let requests = MANY.div_ceil(limit);
            let counts = read_often(&device, &mut plan, 4).await;
            assert_eq!(counts, [(MANY, requests); 4]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn properties_without_an_answer_do_not_cost_the_others() {
        let cases = [vec![0xA0], vec![0xB7], vec![0xBF], vec![0xA3, 0xAC, 0xB5]];
        for mute in cases {
            let (device, mut plan) = with_many().await;
            let number = mute.len();
            device.mute.replace(mute.into_iter().map(Epc).collect());
            let counts = read_often(&device, &mut plan, 400).await;
            let all = MANY - number;
            let begin = counts.iter().position(|(given, _)| *given == all).unwrap();
            assert!(begin <= 5 + 2 * number, "{counts:?}");
            // The others are complete whenever that one is tried again, and are read at once.
            let after = &counts[begin..];
            assert!(after.iter().all(|(given, _)| *given == all), "{counts:?}");
            let single = after.iter().filter(|(_, requests)| *requests == 1).count();
            assert!(single >= 340, "{single}: {counts:?}");

            device.mute.take();
            read_often(&device, &mut plan, 62).await;
            assert_eq!(read_often(&device, &mut plan, 1).await[0].0, MANY);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn properties_without_a_value_are_tried_now_and_then() {
        let (device, mut plan) = with_many().await;
        let refused = [0xA1, 0xA2, 0xB0];
        device.refused.replace(refused.map(Epc).to_vec());
        let counts = read_often(&device, &mut plan, 200).await;
        assert!(counts.iter().all(|(given, _)| *given == MANY - 3));
        assert_eq!(counts[0].1, 2);
        let requests: usize = counts.iter().map(|(_, requests)| requests).sum();
        assert!(requests <= 200 + 40, "{counts:?}");
        device.refused.take();
        read_often(&device, &mut plan, 65).await;
        assert_eq!(read_often(&device, &mut plan, 1).await, [(MANY, 1)]);
    }

    #[tokio::test(start_paused = true)]
    async fn properties_that_have_a_value_again_come_back_together() {
        let (device, mut plan) = with_many().await;
        *device.refused.borrow_mut() = many().skip(1).map(Epc).collect();
        assert_eq!(read_often(&device, &mut plan, 1).await, [(1, 2)]);
        device.refused.take();
        let counts = read_often(&device, &mut plan, 7).await;
        let incomplete = counts.iter().filter(|(given, _)| *given < MANY).count();
        assert!(incomplete <= 5, "{counts:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn none_of_many_properties_without_a_value_is_forgotten() {
        let device = Talkative {
            map: RefCell::new(Some(long_map(0x80..=0xFF))),
            ..Talkative::default()
        };
        let mut plan = plan_of(&[BATTERY, SOLAR, PCS]);
        let refused = (0x80..=0xFF).filter(|epc| ![0x9F, 0xB0].contains(epc));
        *device.refused.borrow_mut() = refused.map(Epc).collect();
        read_often(&device, &mut plan, 600).await;
        for epc in [0x80, 0xBF, 0xFE] {
            device
                .refused
                .borrow_mut()
                .retain(|refused| refused.0 != epc);
            let mut minutes = 0..150;
            let epc = protocol::Epc::new(epc).unwrap();
            let object = ObjectCode::from_bytes(SOLAR.bytes());
            while !read(&device, &mut plan).await[&object].contains_key(&epc) {
                assert!(minutes.next().is_some(), "{epc}");
                tokio::time::sleep(MINUTE).await;
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn values_are_found_even_if_all_others_are_gone_for_good() {
        let swapped = Epc(*many().start());
        let others = || many().skip(1).map(Epc).collect::<Vec<_>>();
        for is_mute in [false, true] {
            // One that had no value before is the only one that has one now.
            let (device, mut plan) = with_many().await;
            device.refused.borrow_mut().push(swapped);
            read_often(&device, &mut plan, 300).await;
            device.refused.take();
            let gone = if is_mute {
                &device.mute
            } else {
                &device.refused
            };
            *gone.borrow_mut() = others();
            let counts = read_often(&device, &mut plan, 180).await;
            assert!(counts.iter().any(|(given, _)| *given == 1), "{is_mute}");

            // The same with one that is new in the map.
            let (device, mut plan) = with_many().await;
            let gone = if is_mute {
                &device.mute
            } else {
                &device.refused
            };
            *gone.borrow_mut() = many().map(Epc).collect();
            *device.map.borrow_mut() = Some(map(&[0x80]));
            let counts = read_often(&device, &mut plan, 26 * 60).await;
            // It is not one of those that are counted, but the only one that is asked for.
            assert_eq!(counts.last(), Some(&(0, 1)), "{is_mute}");
            let values = read(&device, &mut plan).await;
            let of_solar = &values[&ObjectCode::from_bytes(SOLAR.bytes())];
            assert!(of_solar.contains_key(&protocol::Epc::new(0x80).unwrap()));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn slow_objects_get_their_turns_although_all_readings_are_cut_off() {
        for millis in [600, 700, 800, 900, 950] {
            let device = Talkative::default();
            let mut plan = plan();
            read(&device, &mut plan).await;
            device
                .delays
                .set([Duration::ZERO, Duration::from_millis(millis)]);
            let objects = [BATTERY, SOLAR, PCS, OTHER];
            let mut last = [0; 4];
            for minute in 1..300 {
                let mut values = RawValues::new();
                let deadline = Instant::now() + TIME_LIMIT;
                let adding = plan.add_rest(&device, deadline, &mut values);
                assert!(tokio::time::timeout(2 * SECOND, adding).await.is_err());
                for (last, eoj) in last.iter_mut().zip(objects) {
                    if has_rest(&values, eoj) {
                        *last = minute;
                    }
                    assert!(minute - *last <= 3, "{millis} {minute} {eoj}");
                }
                tokio::time::sleep(58 * SECOND).await;
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_object_that_refuses_large_requests_gives_everything_at_once() {
        let (device, mut plan) = with_many().await;
        device.refuse_beyond.set(10);
        let counts = read_often(&device, &mut plan, 60).await;
        assert!(counts.iter().all(|(given, _)| *given == MANY), "{counts:?}");
        let requests: usize = counts.iter().map(|(_, requests)| requests).sum();
        assert!(requests <= 60 * 4 + 10, "{counts:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_lost_packet_has_no_lasting_effect() {
        let (device, mut plan) = with_many().await;
        device.lose.set(1);
        // The battery comes first.
        read_often(&device, &mut plan, 1).await;
        for silent in 1..=5 {
            device.silent.set(Some(SOLAR));
            let counts = read_often(&device, &mut plan, silent).await;
            assert!(counts.iter().all(|(given, _)| *given == 0));
            device.silent.set(None);
            let counts = read_often(&device, &mut plan, 10).await;
            // One may have been set aside.
            assert!(counts[0].0 >= MANY - 1, "{silent}: {counts:?}");
            assert_eq!(counts[9], (MANY, 1), "{silent}: {counts:?}");
        }
        // Nor has the loss of the very first one, which is asked for again a minute later.
        let mut plan = plan_of(&[SOLAR, BATTERY, PCS]);
        device.lose.set(1);
        let counts = read_often(&device, &mut plan, 3).await;
        assert_eq!(counts, [(0, 1), (MANY, 2), (MANY, 1)]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_log_says_once_that_an_object_gives_nothing() {
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        // While there is only one subscriber, other threads can switch messages off for it.
        let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry());
        let _guard = tracing::subscriber::set_default(subscriber);
        let (device, mut plan) = with_many().await;
        let counts = || {
            let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
            ["gives no values besides", "additional values again"]
                .map(|message| text.lines().filter(|line| line.contains(message)).count())
        };
        device.lose.set(1);
        read_often(&device, &mut plan, 5).await;
        assert_eq!(counts(), [0, 0]);
        for number in 1..=2 {
            device.silent.set(Some(SOLAR));
            read_often(&device, &mut plan, 300).await;
            assert_eq!(counts(), [number, number - 1]);
            device.silent.set(None);
            read_often(&device, &mut plan, 65).await;
            assert_eq!(counts(), [number, number]);
        }
        // All properties without a value.
        device.refused.replace(many().map(Epc).collect());
        read_often(&device, &mut plan, 100).await;
        assert_eq!(counts(), [5, 2]);
    }

    #[derive(Clone, Default)]
    struct Log(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, text: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(text)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn requests_are_not_larger_than_what_the_object_answers() {
        let epcs = 0xB0..=0xBF;
        let device = Talkative {
            map: RefCell::new(Some(long_map(epcs.clone()))),
            ignore: 5,
            ..Talkative::default()
        };
        let mut plan = plan();
        for _ in 0..200 {
            read(&device, &mut plan).await;
            tokio::time::sleep(MINUTE).await;
        }
        device.once.take();
        let required = required_for(protocol::properties::BATTERY).count();
        let all = required + epcs.count();
        let mut complete = 0;
        for _ in 0..61 {
            let values = read(&device, &mut plan).await;
            assert!(is_complete(&values));
            complete += usize::from(count_of(&values, BATTERY) == all);
            tokio::time::sleep(MINUTE).await;
        }
        // There is no time for the rest when the limit for the required ones is put to the test.
        assert!(complete >= 60, "{complete}");
        let asked = device.asked().into_iter();
        let sizes: Vec<_> = asked
            .filter(|(eoj, _)| *eoj == BATTERY)
            .map(|(_, epcs)| epcs.len())
            .collect();
        assert!(sizes.iter().all(|size| *size <= 5), "{sizes:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_sample_never_gets_too_large_for_the_server() {
        let device = Talkative {
            map: RefCell::new(Some(long_map(0x80..=0xFF))),
            value: vec![1; 60],
            ..Talkative::default()
        };
        let solar = (2..=20).map(|number| Eoj::new(0x0279, number));
        let instances: Vec<_> = [BATTERY, OTHER, SOLAR, PCS]
            .into_iter()
            .chain(solar)
            .collect();
        let mut plan = plan_of(&instances);
        let values = read(&device, &mut plan).await;
        assert!(is_complete(&values));
        assert!(values.len() <= protocol::MAX_OBJECTS_PER_SAMPLE);
        let size = raw_size(&values);
        assert!(
            (MAX_RAW_BYTES - 200..=MAX_RAW_BYTES).contains(&size),
            "{size}"
        );

        // Nor does it get more objects than allowed, however little they have to tell.
        let device = Talkative::default();
        let others = (2..=20).map(|number| Eoj::new(0x0130, number));
        let instances: Vec<_> = others.chain([BATTERY, SOLAR, PCS]).collect();
        let mut plan = plan_of(&instances);
        let values = read(&device, &mut plan).await;
        assert!(is_complete(&values));
        assert_eq!(values.len(), protocol::MAX_OBJECTS_PER_SAMPLE);
    }
}
