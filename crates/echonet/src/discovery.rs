use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use socket2::SockRef;
use tokio::time::Instant;

use crate::client::{Client, Error, GetReply};
use crate::frame::GetRequest;
use crate::types::{Eoj, Epc, UniqueId};

const NODE_PROFILE_CLASS: u16 = 0x0EF0;
const NICHICON: [u8; 3] = [0x00, 0x00, 0x6C];
/// Residential solar power generation, storage battery and multiple input PCS.
const ESS_CLASSES: [u16; 3] = [0x0279, 0x027D, 0x02A5];
const NODE_EPCS: [Epc; 3] = [Epc::INSTANCE_LIST, Epc::MANUFACTURER, Epc::UNIQUE_ID];
const MULTICAST_ROUNDS: usize = 2;
/// How much longer than planned the requests to `candidates` may take. A full send buffer holds
/// them up. On a Raspberry Pi 5 this cost two seconds with 2046 addresses; the rest is a reserve.
const SWEEP_SLACK: Duration = Duration::from_secs(30);

/// What to look for and where.
#[derive(Debug, Clone)]
pub struct DiscoverOptions {
    /// Unique ID of the wanted device. The search stops as soon as it has answered.
    pub known_id: Option<UniqueId>,
    /// Where the device was last seen. Asked first.
    pub last_addr: Option<SocketAddrV4>,
    /// Addresses to ask one by one if multicast is not enough;
    /// see [`sweep_candidates`](crate::sweep_candidates).
    pub candidates: Vec<SocketAddrV4>,
    /// Multicast destination, or `None` to skip this step. Tests use a loopback address.
    pub multicast: Option<SocketAddrV4>,
    /// How long to collect answers after each of the two multicast requests.
    pub multicast_wait: Duration,
    /// Pause between the requests to `candidates`, during which answers are read. Going below the
    /// default risks losing requests: most addresses are unused, and the system keeps only about
    /// a thousand unresolved ones at a time. Linux may take longer than this pause, because
    /// requests to unresolved addresses fill the send buffer.
    pub sweep_delay: Duration,
    /// How long to collect answers after the last request to `candidates`.
    pub sweep_wait: Duration,
}

impl Default for DiscoverOptions {
    fn default() -> Self {
        Self {
            known_id: None,
            last_addr: None,
            candidates: Vec::new(),
            multicast: Some(SocketAddrV4::new(crate::MULTICAST_ADDR, crate::PORT)),
            multicast_wait: Duration::from_secs(2),
            sweep_delay: Duration::from_millis(5),
            sweep_wait: Duration::from_secs(3),
        }
    }
}

/// An ECHONET Lite node that answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Where to send requests.
    pub addr: SocketAddrV4,
    /// Unique ID, if the node discloses one.
    pub unique_id: Option<UniqueId>,
    /// Manufacturer code, if the node discloses one.
    pub manufacturer: Option<[u8; 3]>,
    /// Objects in this node.
    pub instances: Vec<Eoj>,
}

impl Node {
    fn new(addr: SocketAddrV4, reply: &GetReply) -> Self {
        let list = reply.get(Epc::INSTANCE_LIST).unwrap_or_default();
        let (count, objects) = list.split_first().map_or((0, list), |(n, rest)| (*n, rest));
        Self {
            addr,
            unique_id: reply.get(Epc::UNIQUE_ID).map(UniqueId::new),
            manufacturer: reply
                .get(Epc::MANUFACTURER)
                .and_then(|code| code.try_into().ok()),
            instances: objects
                .as_chunks::<3>()
                .0
                .iter()
                .take(count.into())
                .map(|bytes| Eoj::from_bytes(*bytes))
                .collect(),
        }
    }

    /// Whether the node answered everything that a search asks. A device that is starting up may not.
    fn is_complete(&self) -> bool {
        self.unique_id.is_some() && self.manufacturer.is_some() && !self.instances.is_empty()
    }

    /// Takes over a later answer from the same address. What is missing there stays as it was.
    fn update(&mut self, later: Self) {
        self.unique_id = later.unique_id.or(self.unique_id.take());
        self.manufacturer = later.manufacturer.or(self.manufacturer);
        if !later.instances.is_empty() {
            self.instances = later.instances;
        }
    }

    /// Whether this is a Nichicon energy storage system.
    pub fn is_nichicon_ess(&self) -> bool {
        self.manufacturer == Some(NICHICON)
            && self
                .instances
                .iter()
                .any(|eoj| ESS_CLASSES.contains(&eoj.class()))
    }
}

/// Conclusion of a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The known device, or without a known ID the only Nichicon ESS.
    Found(Node),
    /// The known device did not answer, but these Nichicon ESS with other IDs did. Using one of
    /// them instead is a decision for the user.
    DifferentDevice(Vec<Node>),
    /// No ID was given and several Nichicon ESS answered.
    Ambiguous(Vec<Node>),
    /// No Nichicon ESS answered, or with a known ID, none that told its ID.
    NotFound,
}

/// Result of [`Client::discover`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovery {
    /// Conclusion about the wanted device.
    pub outcome: Outcome,
    /// Every node that answered before the search ended, of any manufacturer.
    pub nodes: Vec<Node>,
}

/// Nodes found so far and the requests they may still be answering.
struct Search {
    known_id: Option<UniqueId>,
    /// Transaction ID and the address asked, or `None` for multicast.
    pending: HashMap<u16, Option<SocketAddrV4>>,
    nodes: Vec<Node>,
}

impl Search {
    fn add(&mut self, node: Node) {
        if let Some(known) = self.nodes.iter_mut().find(|known| known.addr == node.addr) {
            known.update(node);
        } else {
            tracing::debug!(addr = %node.addr, ess = node.is_nichicon_ess(), "node answered");
            self.nodes.push(node);
        }
    }

    /// Whether an address needs no further question.
    fn is_settled(&self, addr: SocketAddrV4) -> bool {
        let mut nodes = self.nodes.iter();
        nodes.any(|node| node.addr == addr && node.is_complete())
    }

    /// The known device, preferably at an address where it answered everything.
    fn known_node(&self) -> Option<&Node> {
        let id = self.known_id.as_ref()?;
        let matches = |node: &&Node| node.unique_id.as_ref() == Some(id);
        let mut complete = self.nodes.iter().filter(|node| node.is_complete());
        complete
            .find(matches)
            .or_else(|| self.nodes.iter().find(matches))
    }

    /// Whether the search can end early.
    fn is_done(&self) -> bool {
        self.known_node().is_some_and(Node::is_complete)
    }

    fn finish(self) -> Discovery {
        let outcome = if let Some(node) = self.known_node() {
            Outcome::Found(node.clone())
        } else {
            // One device can have two addresses, for example on Wi-Fi and Ethernet.
            let mut ids = HashSet::new();
            let mut ess: Vec<Node> = self
                .nodes
                .iter()
                .filter(|node| node.is_nichicon_ess())
                .filter(|node| match &node.unique_id {
                    Some(id) => ids.insert(id),
                    // It may be the known device, so it must not be called a different one.
                    None => self.known_id.is_none(),
                })
                .cloned()
                .collect();
            match (ess.len(), &self.known_id) {
                (0, _) => Outcome::NotFound,
                (_, Some(_)) => Outcome::DifferentDevice(ess),
                (1, None) => Outcome::Found(ess.remove(0)),
                (_, None) => Outcome::Ambiguous(ess),
            }
        };
        Discovery {
            outcome,
            nodes: self.nodes,
        }
    }
}

impl Client {
    /// Asks one address which device it is. `Ok(None)` means that nothing answered.
    pub async fn identify(&self, addr: SocketAddrV4) -> Result<Option<Node>, Error> {
        let reply = self.get(addr, Eoj::NODE, &NODE_EPCS).await?;
        Ok(reply.map(|reply| Node::new(addr, &reply)))
    }

    /// Searches for devices: last address, then multicast twice, then `candidates` one by one.
    ///
    /// An address that answered incompletely is asked again by the later steps. With a known ID the
    /// search ends as soon as that device has answered completely. Without one it always runs
    /// to the end, so that several devices are noticed. Other requests on this client wait until
    /// the search is over. Unreachable addresses are not errors.
    pub async fn discover(&self, options: DiscoverOptions) -> Result<Discovery, Error> {
        let _turn = self.turn.lock().await;
        let mut search = Search {
            known_id: options.known_id,
            pending: HashMap::new(),
            nodes: Vec::new(),
        };

        if let Some(addr) = options.last_addr {
            match self.request(addr, Eoj::NODE, &NODE_EPCS, 0).await {
                Ok(Some(reply)) => search.add(Node::new(addr, &reply)),
                Ok(None) => {}
                // The address may belong to a network this host has left; keep searching.
                Err(error) => tracing::debug!(%addr, %error, "cannot ask the last address"),
            }
        }

        if let Some(group) = options.multicast {
            let interfaces = self.interface_ips().unwrap_or_else(|error| {
                tracing::warn!(%error, "no network interface for multicast");
                Vec::new()
            });
            for _ in 0..MULTICAST_ROUNDS {
                if search.is_done() {
                    return Ok(search.finish());
                }
                if !self.ask_group(&mut search, group, &interfaces).await? {
                    break;
                }
                let deadline = Instant::now() + options.multicast_wait;
                self.collect(&mut search, deadline).await?;
            }
        }

        let mut swept = false;
        let total = options.candidates.len();
        let planned = options.sweep_delay * total.try_into().unwrap_or(u32::MAX);
        let limit = Instant::now() + planned + SWEEP_SLACK;
        for (index, addr) in options.candidates.into_iter().enumerate() {
            if search.is_done() {
                return Ok(search.finish());
            }
            if search.is_settled(addr) {
                continue;
            }
            if Instant::now() >= limit {
                let left = total - index;
                tracing::warn!(left, total, "asking each address takes too long; giving up");
                break;
            }
            self.ask(&mut search, addr, Some(addr), limit).await?;
            swept = true;
            let deadline = Instant::now() + options.sweep_delay;
            self.collect(&mut search, deadline).await?;
        }
        if swept {
            let deadline = Instant::now() + options.sweep_wait;
            self.collect(&mut search, deadline).await?;
        }
        Ok(search.finish())
    }

    /// Asks everyone at once, through each of the interfaces with these own addresses. Returns
    /// `false` if none of them can be used.
    async fn ask_group(
        &self,
        search: &mut Search,
        group: SocketAddrV4,
        interfaces: &[Ipv4Addr],
    ) -> Result<bool, Error> {
        let deadline = Instant::now() + self.config.timeout;
        if !group.ip().is_multicast() {
            self.ask(search, group, None, deadline).await?;
            return Ok(true);
        }
        let mut asked = false;
        for ip in interfaces {
            match self.select_interface(*ip) {
                Ok(()) => {
                    self.ask(search, group, None, deadline).await?;
                    asked = true;
                }
                Err(error) => tracing::warn!(%ip, %error, "cannot use an interface for multicast"),
            }
        }
        Ok(asked)
    }

    /// Lets the following multicast packets leave through one interface and stay in its network.
    fn select_interface(&self, ip: Ipv4Addr) -> io::Result<()> {
        let socket = SockRef::from(&self.socket);
        socket.set_multicast_if_v4(&ip)?;
        socket.set_multicast_ttl_v4(1)
    }

    async fn ask(
        &self,
        search: &mut Search,
        to: SocketAddrV4,
        asked: Option<SocketAddrV4>,
        deadline: Instant,
    ) -> Result<(), Error> {
        let tid = self.next_tid();
        let request = GetRequest::new(tid, Eoj::NODE, &NODE_EPCS)?;
        search.pending.insert(tid, asked);
        // One failed address says nothing about the others.
        if let Err(error) = self.send(&request, to, deadline).await {
            tracing::debug!(%to, %error, "cannot send discovery request");
        }
        Ok(())
    }

    async fn collect(&self, search: &mut Search, deadline: Instant) -> Result<(), Error> {
        while !search.is_done()
            && let Some((frame, from)) = self.receive(deadline).await?
        {
            if frame.seoj.class() != NODE_PROFILE_CLASS || !frame.esv.is_get_answer() {
                continue;
            }
            let addr = match search.pending.get(&frame.tid) {
                Some(Some(asked)) if asked.ip() == from.ip() => *asked,
                Some(None) => self.device_addr(*from.ip()),
                _ => continue,
            };
            search.add(Node::new(addr, &GetReply::new(&NODE_EPCS, frame)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClientConfig;
    use std::slice::from_ref;

    fn node(host: u8, id: Option<u8>, manufacturer: [u8; 3], class: u16) -> Node {
        Node {
            addr: SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, host), crate::PORT),
            unique_id: id.map(|id| UniqueId::new([id])),
            manufacturer: Some(manufacturer),
            instances: vec![Eoj::new(class, 1)],
        }
    }

    fn outcome(known_id: Option<u8>, nodes: &[Node]) -> Outcome {
        let search = Search {
            known_id: known_id.map(|id| UniqueId::new([id])),
            pending: HashMap::new(),
            nodes: nodes.to_vec(),
        };
        search.finish().outcome
    }

    #[test]
    fn other_equipment_is_not_an_ess() {
        assert!(node(1, None, NICHICON, 0x027D).is_nichicon_ess());
        assert!(!node(1, None, NICHICON, 0x0130).is_nichicon_ess());
        assert!(!node(1, None, [0, 0, 1], 0x027D).is_nichicon_ess());
        assert_eq!(
            outcome(None, &[node(1, None, [0, 0, 1], 0x027D)]),
            Outcome::NotFound
        );
    }

    #[test]
    fn one_device_with_two_addresses_is_not_ambiguous() {
        let nodes = [
            node(1, Some(7), NICHICON, 0x027D),
            node(2, Some(7), NICHICON, 0x027D),
        ];
        assert_eq!(outcome(None, &nodes), Outcome::Found(nodes[0].clone()));
        assert_eq!(outcome(Some(7), &nodes), Outcome::Found(nodes[0].clone()));
        assert_eq!(
            outcome(Some(8), &nodes),
            Outcome::DifferentDevice(vec![nodes[0].clone()])
        );
    }

    /// The system refuses to send to port 0, so tests can use the real group and everything but the
    /// packet itself is real.
    const GROUP: SocketAddrV4 = SocketAddrV4::new(crate::MULTICAST_ADDR, 0);

    async fn client_on(interface: Ipv4Addr) -> Client {
        let client = Client::bind(ClientConfig {
            local: SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0),
            interface: Some(interface),
            ..ClientConfig::default()
        });
        let client = client.await.unwrap();
        // The usual default is 1, which would hide that nobody sets it.
        let socket = SockRef::from(&client.socket);
        socket.set_multicast_ttl_v4(9).unwrap();
        client
    }

    #[tokio::test]
    async fn multicast_leaves_through_the_configured_interface() {
        let client = client_on(Ipv4Addr::LOCALHOST).await;
        let options = DiscoverOptions {
            multicast: Some(GROUP),
            multicast_wait: Duration::ZERO,
            ..DiscoverOptions::default()
        };
        let result = client.discover(options).await.unwrap();
        assert_eq!(result.outcome, Outcome::NotFound);
        let socket = SockRef::from(&client.socket);
        assert_eq!(socket.multicast_if_v4().unwrap(), Ipv4Addr::LOCALHOST);
        assert_eq!(socket.multicast_ttl_v4().unwrap(), 1);
    }

    #[tokio::test]
    async fn multicast_goes_to_every_usable_interface() {
        let client = client_on(Ipv4Addr::LOCALHOST).await;
        let missing = Ipv4Addr::new(192, 0, 2, 7);
        for (interfaces, requests) in [
            (vec![missing, Ipv4Addr::LOCALHOST, Ipv4Addr::LOCALHOST], 2),
            (vec![missing], 0),
            (vec![], 0),
        ] {
            let mut search = Search {
                known_id: None,
                pending: HashMap::new(),
                nodes: Vec::new(),
            };
            let asked = client.ask_group(&mut search, GROUP, &interfaces).await;
            assert_eq!(asked.unwrap(), requests > 0);
            assert_eq!(search.pending.len(), requests);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_sweep_that_is_held_up_ends() {
        let loopback = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);
        let client = Client::bind(ClientConfig {
            local: loopback,
            ..ClientConfig::default()
        });
        let client = client.await.unwrap();
        let silent = std::net::UdpSocket::bind(loopback).unwrap();
        let addr = SocketAddrV4::new(*loopback.ip(), silent.local_addr().unwrap().port());
        let options = DiscoverOptions {
            multicast: None,
            candidates: vec![addr; 1000],
            ..DiscoverOptions::default()
        };
        let planned = options.sweep_delay * 1000 + options.sweep_wait;
        let start = Instant::now();
        let hold_up = async {
            loop {
                tokio::time::advance(Duration::from_secs(1)).await;
            }
        };
        tokio::select! {
            result = client.discover(options) => {
                assert_eq!(result.unwrap().outcome, Outcome::NotFound);
            }
            () = hold_up => {}
        }
        let elapsed = start.elapsed();
        assert!(elapsed >= planned, "{elapsed:?}");
        let latest = planned + SWEEP_SLACK + Duration::from_secs(5);
        assert!(elapsed <= latest, "{elapsed:?}");
    }

    #[test]
    fn later_answers_complete_earlier_ones() {
        let full = node(1, Some(7), NICHICON, 0x027D);
        let empty = Node {
            unique_id: None,
            manufacturer: None,
            instances: Vec::new(),
            ..full.clone()
        };
        let without_id = Node {
            unique_id: None,
            ..full.clone()
        };
        let only_id = Node {
            unique_id: full.unique_id.clone(),
            ..empty.clone()
        };
        for answers in [
            [&without_id, &full],
            [&full, &without_id],
            [&empty, &full],
            [&full, &empty],
            [&without_id, &only_id],
            [&only_id, &without_id],
        ] {
            let mut search = Search {
                known_id: full.unique_id.clone(),
                pending: HashMap::new(),
                nodes: Vec::new(),
            };
            search.add(answers[0].clone());
            let first_is_enough = answers[0] == &full;
            assert_eq!(search.is_done(), first_is_enough);
            assert_eq!(search.is_settled(full.addr), first_is_enough);
            search.add(answers[1].clone());
            assert!(search.is_done() && search.is_settled(full.addr));
            assert_eq!(search.finish().outcome, Outcome::Found(full.clone()));
        }
    }

    #[test]
    fn a_device_without_an_id_is_not_called_different() {
        let silent = node(1, None, NICHICON, 0x027D);
        let other = node(2, Some(8), NICHICON, 0x027D);
        assert_eq!(outcome(Some(7), from_ref(&silent)), Outcome::NotFound);
        assert_eq!(
            outcome(Some(7), &[silent.clone(), other.clone()]),
            Outcome::DifferentDevice(vec![other])
        );
        assert_eq!(
            outcome(None, from_ref(&silent)),
            Outcome::Found(silent.clone())
        );
    }

    #[test]
    fn the_address_with_the_complete_answer_is_preferred() {
        let full = node(2, Some(7), NICHICON, 0x027D);
        let partial = Node {
            instances: Vec::new(),
            ..node(1, Some(7), NICHICON, 0x027D)
        };
        assert_eq!(
            outcome(Some(7), &[partial.clone(), full.clone()]),
            Outcome::Found(full)
        );
        assert_eq!(
            outcome(Some(7), from_ref(&partial)),
            Outcome::Found(partial.clone())
        );
    }

    #[test]
    fn instance_list_tolerates_a_wrong_count() {
        let reply = |list: &[u8]| GetReply {
            values: [(Epc::INSTANCE_LIST, list.to_vec())].into(),
            refused: Vec::new(),
        };
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1);
        let instances = |list: &[u8]| Node::new(addr, &reply(list)).instances;
        assert_eq!(instances(&[1, 2, 0x7D, 1]), [Eoj::new(0x027D, 1)]);
        assert_eq!(instances(&[9, 2, 0x7D, 1, 2]), [Eoj::new(0x027D, 1)]);
        assert!(instances(&[]).is_empty());
    }
}
