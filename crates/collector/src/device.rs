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
                let interface = self.client.interface_ip();
                if let Err(error) = &interface {
                    tracing::warn!(%error, "no usable network interface");
                }
                let around: Vec<_> = interface.into_iter().collect();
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
