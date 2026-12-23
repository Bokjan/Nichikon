//! Access to the device in the home network.

use std::net::SocketAddrV4;
use std::time::Duration;

use nichikon_echonet::{
    Client, DiscoverOptions, Eoj, Epc, Error, GetReply, Node, Outcome, UniqueId, sweep_candidates,
};

/// What the collector needs from the home network. All operations only read.
///
/// Failures on this side are logged by the implementation and look like a silent device, because
/// the reaction is the same: keep trying.
pub trait Device {
    /// Asks one address which device it is.
    fn identify(&self, addr: SocketAddrV4) -> impl Future<Output = Option<Node>>;

    /// Reads several properties of one object. `None` means that there was no answer.
    fn get(
        &self,
        addr: SocketAddrV4,
        eoj: Eoj,
        epcs: &[Epc],
    ) -> impl Future<Output = Option<GetReply>>;

    /// Like [`get`](Self::get), but without a second attempt.
    fn get_once(
        &self,
        addr: SocketAddrV4,
        eoj: Eoj,
        epcs: &[Epc],
    ) -> impl Future<Output = Option<GetReply>>;

    /// Searches everywhere: the last address, multicast, then each address of the network.
    fn search(
        &self,
        known_id: Option<UniqueId>,
        last_addr: Option<SocketAddrV4>,
    ) -> impl Future<Output = Outcome>;
}

/// Which addresses may be contacted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// The whole home network, including multicast.
    Network,
    /// Nothing but these addresses.
    Only(Vec<SocketAddrV4>),
}

/// A device that is reached through ECHONET Lite: the real one or the simulator.
#[derive(Debug)]
pub struct EchonetDevice {
    client: Client,
    reach: Reach,
    search_wait: Duration,
}

impl EchonetDevice {
    /// Wraps a client.
    pub fn new(client: Client, reach: Reach) -> Self {
        Self {
            client,
            reach,
            search_wait: DiscoverOptions::default().sweep_wait,
        }
    }

    /// Changes how long a search waits for the last answers.
    pub fn with_search_wait(mut self, wait: Duration) -> Self {
        self.search_wait = wait;
        self
    }

    fn allows(&self, addr: SocketAddrV4) -> bool {
        match &self.reach {
            Reach::Network => true,
            Reach::Only(addrs) => addrs.contains(&addr),
        }
    }

    async fn search_options(
        &self,
        known_id: Option<UniqueId>,
        last_addr: Option<SocketAddrV4>,
    ) -> DiscoverOptions {
        let last_addr = last_addr.filter(|addr| self.allows(*addr));
        match &self.reach {
            Reach::Only(addrs) => DiscoverOptions {
                known_id,
                last_addr,
                candidates: addrs.clone(),
                multicast: None,
                sweep_wait: self.search_wait,
                ..DiscoverOptions::default()
            },
            Reach::Network => {
                let mut around = self.client.interface_ips().unwrap_or_else(|error| {
                    tracing::warn!(%error, "no usable network interface");
                    Vec::new()
                });
                // In a large network, only the surroundings of these are searched. A device that
                // got a new address is most likely to be close to the old one.
                around.extend(last_addr.map(|addr| *addr.ip()));
                let port = self.client.device_addr([0, 0, 0, 0].into()).port();
                DiscoverOptions {
                    known_id,
                    last_addr,
                    candidates: sweep_candidates(&around, port).await,
                    sweep_wait: self.search_wait,
                    ..DiscoverOptions::default()
                }
            }
        }
    }
}

impl Device for EchonetDevice {
    async fn identify(&self, addr: SocketAddrV4) -> Option<Node> {
        if !self.allows(addr) {
            return None;
        }
        logged(self.client.identify(addr).await)?
    }

    async fn get(&self, addr: SocketAddrV4, eoj: Eoj, epcs: &[Epc]) -> Option<GetReply> {
        logged(self.client.get(addr, eoj, epcs).await)?
    }

    async fn get_once(&self, addr: SocketAddrV4, eoj: Eoj, epcs: &[Epc]) -> Option<GetReply> {
        logged(self.client.get_once(addr, eoj, epcs).await)?
    }

    async fn search(&self, known_id: Option<UniqueId>, last_addr: Option<SocketAddrV4>) -> Outcome {
        let options = self.search_options(known_id, last_addr).await;
        logged(self.client.discover(options).await)
            .map_or(Outcome::NotFound, |discovery| discovery.outcome)
    }
}

fn logged<T>(result: Result<T, Error>) -> Option<T> {
    result
        .inspect_err(|error| {
            let cause = std::error::Error::source(error).map(ToString::to_string);
            tracing::warn!(%error, cause, "cannot use the home network");
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use nichikon_echonet::{ClientConfig, MULTICAST_ADDR, PORT};
    use nichikon_simulator::{Simulator, SimulatorConfig};

    use super::*;

    async fn device(reach: Reach) -> EchonetDevice {
        // Bound to loopback, so nothing could leave this computer even by mistake.
        let config = ClientConfig {
            local: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
            ..ClientConfig::default()
        };
        EchonetDevice::new(Client::bind(config).await.unwrap(), reach)
    }

    #[tokio::test]
    async fn a_search_covers_the_surroundings_of_the_last_address_too() {
        let device = device(Reach::Network).await;
        let id = UniqueId::new([1]);
        let last: SocketAddrV4 = "192.0.2.77:3610".parse().unwrap();
        assert!(device.allows(last));
        let options = device.search_options(Some(id.clone()), Some(last)).await;
        assert_eq!(options.known_id, Some(id));
        assert_eq!(options.last_addr, Some(last));
        assert_eq!(
            options.multicast,
            Some(SocketAddrV4::new(MULTICAST_ADDR, PORT))
        );
        let includes = |options: &DiscoverOptions, ip: [u8; 4]| {
            let addr = SocketAddrV4::new(ip.into(), PORT);
            options.candidates.contains(&addr)
        };
        // Close to the last address, and close to this computer.
        assert!(includes(&options, [192, 0, 2, 1]));
        assert!(includes(&options, [192, 0, 2, 254]));
        assert!(includes(&options, [127, 0, 0, 200]));

        let options = device.search_options(None, None).await;
        assert!(!includes(&options, [192, 0, 2, 1]));
        assert!(includes(&options, [127, 0, 0, 200]));
    }

    #[tokio::test]
    async fn what_is_asked_for_once_is_not_repeated() {
        let simulator = Simulator::start(SimulatorConfig::default()).await.unwrap();
        let config = ClientConfig {
            local: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
            timeout: Duration::from_millis(50),
            ..ClientConfig::default()
        };
        let client = Client::bind(config).await.unwrap();
        let addr = simulator.addr();
        let device = EchonetDevice::new(client, Reach::Only(vec![addr]));
        let epcs = [Epc(0x80)];
        let reply = device.get_once(addr, Eoj::NODE, &epcs).await.unwrap();
        assert_eq!(reply.get(epcs[0]), Some(&[0x30][..]));
        simulator.set_online(false);
        assert_eq!(device.get_once(addr, Eoj::NODE, &epcs).await, None);
        assert_eq!(simulator.get_count(), 2);
        assert_eq!(device.get(addr, Eoj::NODE, &epcs).await, None);
        assert_eq!(simulator.get_count(), 4);
    }

    #[tokio::test]
    async fn a_search_can_be_limited_to_given_addresses() {
        let only: SocketAddrV4 = "192.0.2.1:3610".parse().unwrap();
        let other: SocketAddrV4 = "192.0.2.77:3610".parse().unwrap();
        let device = device(Reach::Only(vec![only])).await;
        let options = device.search_options(None, Some(other)).await;
        assert_eq!(options.candidates, [only]);
        assert_eq!((options.last_addr, options.multicast), (None, None));
        // These return without sending anything.
        assert_eq!(device.identify(other).await, None);
        assert_eq!(device.get(other, Eoj::NODE, &[Epc(0x80)]).await, None);
    }
}
