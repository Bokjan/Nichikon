//! Reads whatever else the device gives, after everything that is required.
//!
//! What to do with it is up to the server. If a property turns out to be useful later, no collector
//! has to be updated, and the past values may still be there.
//!
//! None of this is needed today, so it must not cost or delay anything that is. It gets only the
//! time that is left early in a reading, no request is repeated, and an object that does not answer
//! is left alone for a while.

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
/// How long an object is left alone after the first request without an answer.
const FIRST_PAUSE: Duration = Duration::from_secs(5 * 60);
/// The longest time it is left alone.
const LAST_PAUSE: Duration = Duration::from_secs(60 * 60);

/// What one object gives beyond the required properties.
#[derive(Debug)]
pub(crate) struct Rest {
    eoj: Eoj,
    /// What to ask for. `None` until the object has told which properties it has.
    epcs: Option<Vec<Epc>>,
    /// The object is not asked before this time.
    paused_until: Option<Instant>,
    next_pause: Duration,
}

/// What became of a request.
enum Answer {
    Reply(GetReply),
    Silence,
    /// The time is up, which says nothing about the object.
    TooLate,
}

impl Rest {
    pub(crate) fn new(eoj: Eoj) -> Self {
        Self {
            eoj,
            epcs: None,
            paused_until: None,
            next_pause: FIRST_PAUSE,
        }
    }

    pub(crate) fn eoj(&self) -> Eoj {
        self.eoj
    }

    /// Adds what the object gives to the values, with at most `size` properties in one request.
    pub(crate) async fn read<D: Device>(
        &mut self,
        device: &D,
        addr: SocketAddrV4,
        size: Option<usize>,
        deadline: Instant,
        values: &mut RawValues,
    ) {
        if self.paused_until.is_some_and(|end| Instant::now() < end) {
            return;
        }
        let ask = async |epcs: &[Epc]| {
            // A request would be sent even if the time was up already.
            if Instant::now() >= deadline {
                return Answer::TooLate;
            }
            match timeout_at(deadline, device.get_once(addr, self.eoj, epcs)).await {
                Ok(Some(reply)) => Answer::Reply(reply),
                Ok(None) => Answer::Silence,
                Err(_) => Answer::TooLate,
            }
        };
        if self.epcs.is_none() {
            self.epcs = match ask(&[Epc::GET_MAP]).await {
                Answer::Reply(reply) => reply.get(Epc::GET_MAP).and_then(|map| rest(self.eoj, map)),
                Answer::Silence => None,
                Answer::TooLate => return,
            };
        }
        let Some(epcs) = &self.epcs else {
            self.pause();
            return;
        };
        for epcs in epcs.chunks(size.unwrap_or(usize::MAX).max(1)) {
            match ask(epcs).await {
                Answer::Reply(reply) => add(values, self.eoj, reply),
                Answer::Silence => {
                    self.pause();
                    return;
                }
                Answer::TooLate => return,
            }
        }
        self.paused_until = None;
        self.next_pause = FIRST_PAUSE;
    }

    fn pause(&mut self) {
        tracing::debug!(
            object = %self.eoj,
            minutes = self.next_pause.as_secs() / 60,
            "a part of the device does not tell more than what is required; asking again later"
        );
        self.paused_until = Some(Instant::now() + self.next_pause);
        self.next_pause = (self.next_pause * 2).min(LAST_PAUSE);
    }
}

/// The properties in a map that are not read anyway and may be reported. `None` if the map is
/// damaged.
fn rest(eoj: Eoj, map: &[u8]) -> Option<Vec<Epc>> {
    let class = ObjectCode::from_bytes(eoj.bytes()).class();
    let is_wanted = |epc: &Epc| {
        protocol::Epc::new(epc.0)
            .is_ok_and(|epc| is_reportable(epc) && required_for(class).all(|other| other != epc))
    };
    let mut epcs = decode_property_map(map).ok()?;
    epcs.retain(is_wanted);
    Some(epcs)
}

/// Adds values as long as the server will take the sample.
fn add(values: &mut RawValues, eoj: Eoj, reply: GetReply) {
    let object = ObjectCode::from_bytes(eoj.bytes());
    for (epc, value) in reply.values {
        let (Ok(epc), Ok(value)) = (protocol::Epc::new(epc.0), HexBytes::new(value)) else {
            continue;
        };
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

        async fn get(&self, _: SocketAddrV4, _: Eoj, epcs: &[Epc]) -> Option<GetReply> {
            tokio::time::sleep(self.delays.get()[0]).await;
            if epcs.len() > self.ignore {
                tokio::time::sleep(6 * SECOND).await;
                return None;
            }
            self.answer(epcs).await
        }

        async fn get_once(&self, _: SocketAddrV4, eoj: Eoj, epcs: &[Epc]) -> Option<GetReply> {
            let request = (Instant::now(), eoj, epcs.to_vec());
            self.once.borrow_mut().push(request);
            tokio::time::sleep(self.delays.get()[1]).await;
            if self.silent.get() == Some(eoj) || epcs.len() > self.ignore {
                tokio::time::sleep(3 * SECOND).await;
                return None;
            }
            self.answer(epcs).await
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
        let instances = [BATTERY, Eoj::NODE, OTHER, SOLAR, PCS];
        let id = UniqueId::new([1]);
        Plan::new("192.0.2.1:3610".parse().unwrap(), id, &instances).unwrap()
    }

    async fn read(device: &Talkative, plan: &mut Plan) -> RawValues {
        plan.read(device, Purpose::Minute(Timestamp::UNIX_EPOCH))
            .await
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
    async fn stored_readings_add_everything_else_and_live_ones_do_not() {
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
        for _ in 0..2 {
            device.silent.set(Some(SOLAR));
            device.once.take();
            let begin = Instant::now();
            for minute in 0..200 {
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
            // Each pause begins when the time for the answer is over, so it ends just after a
            // reading.
            assert_eq!(minutes, [0, 6, 17, 38, 79, 140]);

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

        // They take 6 seconds, so there are 4 left, which are not enough for the third request.
        device.delays.set([2 * SECOND, 3 * SECOND / 2]);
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
    async fn an_unreadable_map_is_asked_for_again() {
        for unreadable in [None, Some(vec![5, 0x80])] {
            let device = Talkative::default();
            let readable = device.map.replace(unreadable);
            let mut plan = plan();
            for _ in 0..2 {
                assert_eq!(read(&device, &mut plan).await.len(), 3);
            }
            let maps = [BATTERY, SOLAR, PCS, OTHER].map(|eoj| (eoj, vec![0x9F]));
            assert_eq!(device.asked(), maps);

            device.map.replace(readable);
            tokio::time::sleep(FIRST_PAUSE).await;
            assert!(has_rest(&read(&device, &mut plan).await, OTHER));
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
        let values = read(&device, &mut plan).await;
        assert!(is_complete(&values));
        let battery = &values[&ObjectCode::from_bytes(BATTERY.bytes())];
        let required = required_for(protocol::properties::BATTERY).count();
        assert_eq!(battery.len(), required + epcs.count());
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
        let addr = "192.0.2.1:3610".parse().unwrap();
        let mut plan = Plan::new(addr, UniqueId::new([1]), &instances).unwrap();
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
        let mut plan = Plan::new(addr, UniqueId::new([1]), &instances).unwrap();
        let values = read(&device, &mut plan).await;
        assert!(is_complete(&values));
        assert_eq!(values.len(), protocol::MAX_OBJECTS_PER_SAMPLE);
    }
}
