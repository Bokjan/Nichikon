//! Random devices with all kinds of limits and faults, to show that nothing keeps [`Rest`] from
//! getting what there is.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use nichikon_echonet::{Node, Outcome, UniqueId};

use super::*;

const OBJECT: Eoj = Eoj::new(0x0130, 1);
const MINUTE: Duration = Duration::from_secs(60);

/// Readings after which everything has to arrive. The longest pause is an hour.
const SETTLED: usize = 62;

/// SplitMix64: small, and repeatable for a given seed.
struct Random(Cell<u64>);

impl Random {
    /// A number from 0 to below the limit.
    fn below(&self, limit: u64) -> u64 {
        self.0.set(self.0.get().wrapping_add(0x9E37_79B9_7F4A_7C15));
        let mut z = self.0.get();
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % limit
    }
}

/// What a device does with a request for too many properties.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Excess {
    Ignored,
    Refused,
    Truncated,
}

/// One object. Everything about it is random.
struct Model {
    random: Random,
    /// All properties in its map.
    epcs: Vec<Epc>,
    limit: usize,
    excess: Excess,
    /// Properties that keep a request from being answered.
    mute: Vec<Epc>,
    /// Properties without a value.
    refused: Vec<Epc>,
    delay: Duration,
    /// Percentage of requests that get lost.
    loss: Cell<u64>,
    requests: Cell<usize>,
    /// End of the present reading.
    deadline: Cell<Instant>,
    given: RefCell<Vec<Epc>>,
}

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} properties, {} at once, others {:?}, {:?}, mute {:?}, refused {:?}",
            self.epcs.len(),
            self.limit,
            self.excess,
            self.delay,
            self.mute,
            self.refused
        )
    }
}

impl Model {
    fn new(seed: u64) -> Self {
        let random = Random(Cell::new(seed));
        let bad = [random.below(5) as usize, random.below(5) as usize];
        let count = (2 + random.below(60) as usize).max(bad[0] + bad[1] + 1);
        // In random order, and without the property maps.
        let mut others: Vec<_> = (0xA0..=0xFF).map(Epc).collect();
        let mut take = |count| -> Vec<Epc> {
            let next = |_| others.swap_remove(random.below(others.len() as u64) as usize);
            (0..count).map(next).collect()
        };
        let (mute, refused) = (take(bad[0]), take(bad[1]));
        let good = take(count - bad[0] - bad[1]);
        let excess = [Excess::Ignored, Excess::Refused, Excess::Truncated];
        Self {
            epcs: [&mute[..], &refused, &good].concat(),
            limit: 1 + random.below(70) as usize,
            excess: excess[random.below(3) as usize],
            mute,
            refused,
            delay: Duration::from_millis(20 + random.below(881)),
            loss: Cell::new(0),
            requests: Cell::new(0),
            deadline: Cell::new(Instant::now()),
            given: RefCell::default(),
            random,
        }
    }

    /// The object of a known device: nothing is wrong with it.
    fn healthy(seed: u64, count: u8) -> Self {
        Self {
            epcs: (0xA0..0xA0 + count).map(Epc).collect(),
            limit: usize::MAX,
            mute: Vec::new(),
            refused: Vec::new(),
            delay: Duration::from_millis(20),
            ..Self::new(seed)
        }
    }

    fn answerable(&self) -> Vec<Epc> {
        let bad = |epc: &&Epc| self.mute.contains(epc) || self.refused.contains(epc);
        self.epcs.iter().filter(|epc| !bad(epc)).copied().collect()
    }

    /// The fewest requests that give everything.
    fn fewest(&self) -> usize {
        self.answerable().len().div_ceil(self.limit)
    }

    fn map(&self) -> Vec<u8> {
        let mut map = vec![0; 17];
        for epc in &self.epcs {
            map[0] += 1;
            map[1 + usize::from(epc.0 & 0x0F)] |= 1 << ((epc.0 >> 4) - 8);
        }
        if self.epcs.len() < 16 {
            map = [self.epcs.len() as u8]
                .into_iter()
                .chain(self.epcs.iter().map(|e| e.0))
                .collect();
        }
        map
    }
}

impl Device for Model {
    async fn identify(&self, _: SocketAddrV4) -> Option<Node> {
        None
    }

    async fn get(&self, _: SocketAddrV4, _: Eoj, _: &[Epc]) -> Option<GetReply> {
        None
    }

    async fn get_once(&self, _: SocketAddrV4, _: Eoj, epcs: &[Epc]) -> Option<GetReply> {
        assert!(Instant::now() < self.deadline.get(), "too late");
        self.requests.set(self.requests.get() + 1);
        let is_too_much = epcs.len() > self.limit;
        if self.random.below(100) < self.loss.get()
            || epcs.iter().any(|epc| self.mute.contains(epc))
            || (is_too_much && self.excess == Excess::Ignored)
        {
            tokio::time::sleep(Duration::from_secs(3)).await;
            return None;
        }
        tokio::time::sleep(self.delay).await;
        let mut values = BTreeMap::new();
        if epcs == [Epc::GET_MAP] {
            values.insert(Epc::GET_MAP, self.map());
        } else if !(is_too_much && self.excess == Excess::Refused) {
            let given = epcs.iter().take(self.limit);
            let given = given.filter(|epc| !self.refused.contains(epc));
            values.extend(given.map(|epc| (*epc, vec![1])));
            self.given.borrow_mut().extend(values.keys());
        }
        Some(GetReply {
            values,
            refused: Vec::new(),
        })
    }

    async fn search(&self, _: Option<UniqueId>, _: Option<SocketAddrV4>) -> Outcome {
        Outcome::NotFound
    }
}

/// What a reading gave, and how many requests it took.
struct Reading {
    given: Vec<Epc>,
    requests: usize,
}

/// Reads once a minute, with at most `limit` properties in one request. If `is_hasty`, each reading
/// is interrupted at a random moment.
async fn read(
    model: &Model,
    rest: &mut Rest,
    count: usize,
    limit: usize,
    is_hasty: bool,
) -> Vec<Reading> {
    let mut readings = Vec::new();
    for _ in 0..count {
        let begin = Instant::now();
        model.deadline.set(begin + TIME_LIMIT);
        let mut values = RawValues::new();
        let addr = SocketAddrV4::new([192, 0, 2, 1].into(), 3610);
        let reading = rest.read(model, addr, limit, begin + TIME_LIMIT, &mut values);
        let end = if is_hasty {
            Duration::from_millis(model.random.below(10_000))
        } else {
            Duration::from_secs(60)
        };
        let _ = tokio::time::timeout(end, reading).await;
        assert!(begin.elapsed() <= TIME_LIMIT, "{model:?}");
        let mut given = model.given.take();
        given.sort();
        given.dedup();
        let requests = model.requests.take();
        readings.push(Reading { given, requests });
        tokio::time::sleep_until(begin + MINUTE).await;
    }
    readings
}

/// Checks what a device gives that has been healthy since the first of these readings.
fn check(model: &Model, readings: &[Reading], about: &str) {
    let all = model.answerable();
    let has = |reading: &Reading, epc| reading.given.contains(epc);
    for epc in &all {
        let has_arrived = readings[..SETTLED].iter().any(|reading| has(reading, epc));
        assert!(has_arrived, "{about}: {epc} is missing: {model:?}");
    }
    let settled = &readings[SETTLED..];
    // Twice the fewest requests, some for what is tried now and then, and what these cost if there
    // is no answer.
    let fewest = model.fewest();
    let time = model.delay * (2 * fewest + 2) as u32 + 3 * REQUEST_LIMIT;
    if time <= TIME_LIMIT {
        let is_complete = |reading: &Reading| reading.given.len() == all.len();
        assert!(settled.iter().all(is_complete), "{about}: {model:?}");
    } else {
        let needed = model.delay * 2 * fewest as u32;
        let turns = needed
            .div_duration_f64(TIME_LIMIT - 3 * REQUEST_LIMIT)
            .ceil();
        for epc in &all {
            let gaps = settled.split(|reading| has(reading, epc));
            let longest = gaps.map(<[_]>::len).max().unwrap();
            assert!(
                longest <= 2 * turns as usize,
                "{about}: {epc} {longest}: {model:?}"
            );
        }
    }
    let requests = settled.iter().map(|reading| reading.requests);
    let average = requests.sum::<usize>() as f64 / settled.len() as f64;
    let limit = (2 * fewest) as f64 + 0.5;
    assert!(average <= limit, "{about}: {average} requests: {model:?}");
}

#[tokio::test(start_paused = true)]
async fn everything_arrives_despite_limits_and_after_faults() {
    for seed in 0..120 {
        let model = Model::new(seed);
        let mut rest = Rest::new(OBJECT);
        let readings = read(&model, &mut rest, SETTLED + 40, usize::MAX, false).await;
        check(&model, &readings, "at the start");

        let is_hasty = model.random.below(2) == 0;
        let longest = if seed % 10 == 0 { 400 } else { 30 };
        let count = 1 + model.random.below(longest) as usize;
        let (about, loss, limit) = match model.random.below(3) {
            0 => ("after silence", 100, usize::MAX),
            1 => ("after lost packets", 5 + model.random.below(16), usize::MAX),
            _ => ("after a limit", 0, 1),
        };
        model.loss.set(loss);
        read(&model, &mut rest, count, limit, is_hasty).await;
        model.loss.set(0);
        let readings = read(&model, &mut rest, SETTLED + 40, usize::MAX, false).await;
        check(&model, &readings, about);
    }
}

/// Not even all of the time is enough for this device. Its last request is interrupted by the end of
/// the time, or ends together with it.
#[tokio::test(start_paused = true)]
async fn the_next_turn_goes_on_where_the_time_was_up() {
    for (millis, in_a_turn) in [(300, 33), (500, 20)] {
        let model = Model {
            limit: 1,
            delay: Duration::from_millis(millis),
            ..Model::healthy(1, 50)
        };
        let mut rest = Rest::new(OBJECT);
        // It finds out about the limit first.
        read(&model, &mut rest, 5, usize::MAX, false).await;
        rest.too_many.1.until = Some(Instant::now() + 100 * MINUTE);
        let readings = read(&model, &mut rest, 50, usize::MAX, false).await;
        let mut order = rest.epcs.clone();
        order.sort();
        assert_eq!(order, model.epcs, "nothing is set aside");
        for reading in &readings {
            assert_eq!(reading.given.len(), in_a_turn);
            assert!(reading.requests <= in_a_turn + 1);
        }
        for pair in readings.windows(2) {
            let is_new = |epc| !pair[0].given.contains(epc);
            let new = pair[1].given.iter().filter(|epc| is_new(epc)).count();
            assert_eq!(new, in_a_turn.min(50 - in_a_turn));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn lost_packets_cost_few_values() {
    for (loss, expected) in [(10, 0.999), (20, 0.99)] {
        let (mut given, mut all) = (0, 0);
        // What the battery, the solar object and the PCS of the known device give.
        for count in [34, 25, 11] {
            for seed in 0..5 {
                let model = Model::healthy(seed, count);
                let mut rest = Rest::new(OBJECT);
                read(&model, &mut rest, 1, usize::MAX, false).await;
                model.loss.set(loss);
                let readings = read(&model, &mut rest, 300, usize::MAX, false).await;
                given += readings.iter().map(|r| r.given.len()).sum::<usize>();
                all += readings.len() * usize::from(count);
            }
        }
        let share = given as f64 / all as f64;
        assert!(share >= expected, "{loss} %: {share}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_for_which_there_was_no_time_is_not_a_failure() {
    let model = Model::healthy(1, 20);
    let mut rest = Rest::new(OBJECT);
    read(&model, &mut rest, 1, usize::MAX, false).await;
    let addr = SocketAddrV4::new([192, 0, 2, 1].into(), 3610);
    for _ in 0..5 {
        let deadline = Instant::now() + model.delay / 2;
        model.deadline.set(deadline);
        let mut values = RawValues::new();
        rest.read(&model, addr, usize::MAX, deadline, &mut values)
            .await;
        assert!(values.is_empty());
    }
    model.requests.take();
    let readings = read(&model, &mut rest, 1, usize::MAX, false).await;
    assert_eq!((readings[0].given.len(), readings[0].requests), (20, 1));
}
