use std::collections::HashSet;
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};

use if_addrs::{IfAddr, Ifv4Addr, Interface};

/// Own addresses that seem to be in a home network, the likeliest first. Never empty.
///
/// The routing table alone cannot tell: Linux usually has no route for multicast, so the default
/// route decides, which may lead into a VPN or not exist at all.
pub(crate) fn home_ips() -> io::Result<Vec<Ipv4Addr>> {
    let routed = local_ip_towards(crate::MULTICAST_ADDR).ok();
    let ips = select_home_ips(&if_addrs::get_if_addrs()?, routed);
    if ips.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            "no network interface looks like a home network",
        ));
    }
    Ok(ips)
}

/// See [`home_ips`]. `routed` is the address that the routing table selects for multicast; it only
/// decides which of several candidates comes first.
fn select_home_ips(interfaces: &[Interface], routed: Option<Ipv4Addr>) -> Vec<Ipv4Addr> {
    let mut candidates: Vec<_> = interfaces
        .iter()
        .filter(|interface| interface.is_oper_up() && !is_virtual(&interface.name))
        .filter_map(shared_network)
        .filter(|addr| addr.ip.is_private())
        .collect();
    // The broadcast address stands for the ability to broadcast, which some tunnels lack. An
    // address that was set by hand can be without one too, so it is not a condition.
    if candidates.iter().any(|addr| addr.broadcast.is_some()) {
        candidates.retain(|addr| addr.broadcast.is_some());
    }
    // Stable, so the order of the system is kept otherwise.
    candidates.sort_by_key(|addr| Some(addr.ip) != routed);
    unique(candidates.iter().map(|addr| addr.ip))
}

/// The IPv4 address of an interface to a network that can have other hosts, which excludes
/// loopback and point-to-point links such as most VPNs.
fn shared_network(interface: &Interface) -> Option<&Ifv4Addr> {
    match &interface.addr {
        IfAddr::V4(addr) if !addr.is_loopback() && !interface.is_p2p && addr.prefixlen <= 30 => {
            Some(addr)
        }
        _ => None,
    }
}

/// Whether the name is one that container, virtual machine or VPN software gives to its interfaces.
/// They have private addresses and can broadcast, like a home network.
fn is_virtual(name: &str) -> bool {
    const PREFIXES: [&str; 22] = [
        "docker",
        "podman",
        "cni",
        "flannel",
        "cali",
        "veth",
        "virbr",
        "lxcbr",
        "lxdbr",
        "incusbr",
        "vmnet",
        "vboxnet",
        "tun",
        "tap",
        "utun",
        "wg",
        "tailscale",
        "zt",
        "feth",
        // Windows. With a virtual switch of one's own, "vEthernet" can be the home network.
        "vEthernet (WSL",
        "vEthernet (Default Switch)",
        "VMware Network Adapter",
    ];
    // Docker's own networks are `br-` and 12 hexadecimal digits. Other bridges, such as `br0` and
    // `br-lan`, usually are the home network. macOS counts those for virtual machines from 100.
    let is_docker_network = |id: &str| id.len() == 12 && id.bytes().all(|b| b.is_ascii_hexdigit());
    PREFIXES.iter().any(|prefix| name.starts_with(prefix))
        || name.strip_prefix("br-").is_some_and(is_docker_network)
        || name.strip_prefix("bridge").is_some_and(|n| n.len() == 3)
}

/// Local address of the interface that the routing table selects for `target`. Sends nothing.
///
/// A VPN that takes over the default route is selected too, so this does not find the home network;
/// see [`Client::interface_ips`](crate::Client::interface_ips) for that.
fn local_ip_towards(target: Ipv4Addr) -> io::Result<Ipv4Addr> {
    // Connecting a UDP socket only performs the route lookup.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect((target, crate::PORT))?;
    match socket.local_addr()?.ip() {
        std::net::IpAddr::V4(ip) => Ok(ip),
        std::net::IpAddr::V6(_) => Err(io::ErrorKind::AddrNotAvailable.into()),
    }
}

/// Every host address of the /24 networks around the given addresses, without duplicates.
fn subnet_hosts(around: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    let hosts = around.iter().flat_map(|ip| {
        let [a, b, c, _] = ip.octets();
        (1..=254).map(move |d| Ipv4Addr::new(a, b, c, d))
    });
    unique(hosts)
}

/// Upper limit for [`sweep_candidates`]. At the default pace, this many take 10 to 15 seconds, also
/// on a Raspberry Pi 5.
const MAX_CANDIDATES: usize = 2048;
/// Larger subnets are only searched in the block of this size around each given address.
const WIDEST_PREFIX: u8 = 22;

/// Addresses worth asking one by one, at most 2048, without this host's own.
///
/// Known neighbours come first, then the /24 around each address in `around`, then the rest of
/// its local subnet. Of a subnet larger than a /22, only the /22 around the address is included.
/// An address outside every local subnet contributes just its /24.
pub async fn sweep_candidates(around: &[Ipv4Addr], port: u16) -> Vec<SocketAddrV4> {
    let interfaces = if_addrs::get_if_addrs().unwrap_or_else(|error| {
        tracing::warn!(%error, "cannot list the network interfaces");
        Vec::new()
    });
    let subnets = local_subnets(&interfaces);
    select_candidates(&arp_neighbours().await, around, &subnets)
        .into_iter()
        .map(|ip| SocketAddrV4::new(ip, port))
        .collect()
}

/// An IPv4 address with the length of its network prefix.
#[derive(Debug, Clone, Copy)]
struct Subnet {
    ip: Ipv4Addr,
    prefix: u8,
}

impl Subnet {
    fn host_mask(self) -> u32 {
        u32::MAX.checked_shr(self.prefix.into()).unwrap_or(0)
    }

    fn first(self) -> u32 {
        self.ip.to_bits() & !self.host_mask()
    }

    fn last(self) -> u32 {
        self.ip.to_bits() | self.host_mask()
    }

    fn contains(self, ip: Ipv4Addr) -> bool {
        (self.first()..=self.last()).contains(&ip.to_bits())
    }

    /// Whether `ip` is this host itself, the network address or the broadcast address.
    fn reserves(self, ip: Ipv4Addr) -> bool {
        ip == self.ip || ip.to_bits() == self.first() || ip.to_bits() == self.last()
    }
}

fn local_subnets(interfaces: &[Interface]) -> Vec<Subnet> {
    let networks = interfaces.iter().filter_map(shared_network);
    let subnets = networks.map(|addr| Subnet {
        ip: addr.ip,
        prefix: addr.prefixlen,
    });
    subnets.collect()
}

fn select_candidates(
    neighbours: &[Ipv4Addr],
    around: &[Ipv4Addr],
    subnets: &[Subnet],
) -> Vec<Ipv4Addr> {
    let home_of = |ip: Ipv4Addr| {
        let homes = subnets.iter().filter(|subnet| subnet.contains(ip));
        homes.max_by_key(|subnet| subnet.prefix)
    };
    let nearest = around.iter().flat_map(|ip| {
        let home = home_of(*ip);
        let hosts = subnet_hosts(&[*ip]).into_iter();
        hosts.filter(move |host| home.is_none_or(|subnet| subnet.contains(*host)))
    });
    let rest = around.iter().flat_map(|ip| {
        let block = home_of(*ip).map(|home| Subnet {
            ip: *ip,
            prefix: home.prefix.max(WIDEST_PREFIX),
        });
        let addresses = block.map(|block| block.first()..=block.last());
        addresses.into_iter().flatten().map(Ipv4Addr::from_bits)
    });
    let all = neighbours.iter().copied().chain(nearest).chain(rest);
    let mut hosts = unique(all.filter(|ip| !subnets.iter().any(|subnet| subnet.reserves(*ip))));
    hosts.truncate(MAX_CANDIDATES);
    hosts
}

fn unique(ips: impl Iterator<Item = Ipv4Addr>) -> Vec<Ipv4Addr> {
    let mut seen = HashSet::new();
    ips.filter(|ip| seen.insert(*ip)).collect()
}

/// Private addresses in the system's ARP table. Any failure gives an empty list.
///
/// Only Linux is supported. macOS silently hides the table from programs that Apple did not sign, and
/// Windows gives it only to unsafe code. Without it, the search has the same result in another order.
async fn arp_neighbours() -> Vec<Ipv4Addr> {
    read_arp_table().await.unwrap_or_else(|error| {
        tracing::debug!(%error, "cannot read the ARP table");
        Vec::new()
    })
}

#[cfg(target_os = "linux")]
async fn read_arp_table() -> io::Result<Vec<Ipv4Addr>> {
    // procfs is served from memory, so this does not block.
    std::fs::read_to_string("/proc/net/arp").map(|text| parse_proc_arp(&text))
}

#[cfg(not(target_os = "linux"))]
async fn read_arp_table() -> io::Result<Vec<Ipv4Addr>> {
    Ok(Vec::new())
}

/// Lines look like `192.0.2.1  0x1  0x2  a4:00:00:00:00:01  *  eth0`; flags 0 marks a failed lookup.
#[cfg(any(target_os = "linux", test))]
fn parse_proc_arp(text: &str) -> Vec<Ipv4Addr> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let ip: Ipv4Addr = fields.next()?.parse().ok()?;
            let flags = fields.nth(1)?;
            (flags != "0x0" && ip.is_private()).then_some(ip)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnets_are_merged_and_exclude_network_and_broadcast() {
        let hosts = subnet_hosts(&[
            Ipv4Addr::new(192, 0, 2, 7),
            Ipv4Addr::new(192, 0, 2, 200),
            Ipv4Addr::new(198, 51, 100, 1),
        ]);
        assert_eq!(hosts.len(), 508);
        assert_eq!(hosts[0], Ipv4Addr::new(192, 0, 2, 1));
        assert_eq!(hosts[507], Ipv4Addr::new(198, 51, 100, 254));
    }

    #[test]
    fn route_lookup_on_loopback() {
        assert_eq!(
            local_ip_towards(Ipv4Addr::LOCALHOST).unwrap(),
            Ipv4Addr::LOCALHOST
        );
    }

    #[test]
    fn linux_arp_table() {
        let text = "IP address       HW type     Flags       HW address            Mask     Device\n\
            192.168.1.1      0x1         0x2         02:00:00:00:00:01     *        eth0\n\
            192.168.1.9      0x1         0x0         00:00:00:00:00:00     *        eth0\n\
            203.0.113.5      0x1         0x2         02:00:00:00:00:02     *        eth1\n\
            garbage\n";
        assert_eq!(parse_proc_arp(text), [Ipv4Addr::new(192, 168, 1, 1)]);
        assert!(parse_proc_arp("").is_empty());
    }

    fn interface(name: &str, ip: [u8; 4], prefix: u8) -> Interface {
        let subnet = Subnet {
            ip: ip.into(),
            prefix,
        };
        Interface {
            name: name.into(),
            addr: IfAddr::V4(Ifv4Addr {
                ip: subnet.ip,
                netmask: Ipv4Addr::from_bits(!subnet.host_mask()),
                prefixlen: prefix,
                broadcast: Some(Ipv4Addr::from_bits(subnet.last())),
            }),
            index: None,
            oper_status: if_addrs::IfOperStatus::Up,
            is_p2p: false,
            mac_addr: None,
            #[cfg(windows)]
            adapter_name: String::new(),
        }
    }

    fn without_broadcast(mut interface: Interface) -> Interface {
        if let IfAddr::V4(addr) = &mut interface.addr {
            addr.broadcast = None;
        }
        interface
    }

    fn tunnel(name: &str, ip: [u8; 4], prefix: u8) -> Interface {
        Interface {
            is_p2p: true,
            ..without_broadcast(interface(name, ip, prefix))
        }
    }

    fn down(interface: Interface) -> Interface {
        Interface {
            // What is reported for an interface that is not running.
            oper_status: if_addrs::IfOperStatus::Unknown,
            ..interface
        }
    }

    const LAN: [u8; 4] = [192, 168, 1, 20];
    const VPN: [u8; 4] = [10, 8, 0, 2];

    #[track_caller]
    fn assert_home(interfaces: &[Interface], routed: Option<[u8; 4]>, expected: &[[u8; 4]]) {
        let expected: Vec<_> = expected.iter().copied().map(Ipv4Addr::from).collect();
        let actual = select_home_ips(interfaces, routed.map(Ipv4Addr::from));
        assert_eq!(actual, expected);
    }

    #[test]
    fn the_home_network_is_found_whatever_the_routes_say() {
        let lo = || interface("lo", [127, 0, 0, 1], 8);
        // Linux with a VPN that has the default route.
        for vpn in [
            tunnel("wg0", VPN, 24),
            tunnel("corporate", VPN, 24),
            interface("tap0", VPN, 24),
        ] {
            let interfaces = [lo(), vpn, interface("eth0", LAN, 24)];
            assert_home(&interfaces, Some(VPN), &[LAN]);
        }
        // Linux without a default route.
        assert_home(&[lo(), interface("eth0", LAN, 24)], None, &[LAN]);
        // macOS, where multicast has a route to the LAN.
        let interfaces = [
            interface("lo0", [127, 0, 0, 1], 8),
            interface("bridge100", [192, 168, 64, 1], 24),
            interface("en0", LAN, 24),
            tunnel("utun6", VPN, 24),
        ];
        assert_home(&interfaces, Some(LAN), &[LAN]);
        // There may be no home network at all.
        assert_home(&[lo(), tunnel("wg0", VPN, 24)], Some(VPN), &[]);
        assert_home(&[], None, &[]);
    }

    #[test]
    fn container_bridges_are_not_the_home_network() {
        let interfaces = [
            interface("docker0", [172, 17, 0, 1], 16),
            interface("br-0123456789ab", [172, 18, 0, 1], 16),
            interface("virbr0", [192, 168, 122, 1], 24),
            interface("vEthernet (WSL (Hyper-V firewall))", [172, 19, 0, 1], 20),
            interface("wlan0", LAN, 24),
        ];
        assert_home(&interfaces, None, &[LAN]);
        for bridge in ["br0", "br-lan", "bridge0", "vEthernet (LAN)"] {
            assert_home(&[interface(bridge, LAN, 24)], None, &[LAN]);
        }
    }

    #[test]
    fn every_interface_in_a_home_network_is_a_candidate() {
        let wifi = [192, 168, 1, 21];
        let interfaces = [interface("eth0", LAN, 24), interface("wlan0", wifi, 24)];
        assert_home(&interfaces, None, &[LAN, wifi]);
        assert_home(&interfaces, Some(wifi), &[wifi, LAN]);
        assert_home(&interfaces, Some(VPN), &[LAN, wifi]);
    }

    #[test]
    fn unusable_addresses_are_not_candidates() {
        let interfaces = [
            down(interface("eth0", [192, 168, 1, 19], 24)),
            interface("eth1", [169, 254, 7, 7], 16),
            interface("eth2", [203, 0, 113, 5], 24),
            without_broadcast(interface("odd0", VPN, 24)),
            interface("wlan0", LAN, 24),
        ];
        assert_home(&interfaces, None, &[LAN]);
        // An address set by hand may lack a broadcast address.
        assert_home(
            &[without_broadcast(interface("eth0", LAN, 24))],
            None,
            &[LAN],
        );
    }

    #[test]
    fn tunnels_are_not_local_subnets() {
        let interfaces = [
            interface("lo", [127, 0, 0, 1], 8),
            // Would count as the closest subnet of an address in the home network below.
            tunnel("wg0", [192, 168, 1, 200], 28),
            interface("eth0", LAN, 24),
        ];
        let subnets = local_subnets(&interfaces);
        assert_eq!(subnets.len(), 1);
        assert_eq!((subnets[0].ip, subnets[0].prefix), (LAN.into(), 24));
    }

    const ME: Ipv4Addr = Ipv4Addr::new(172, 16, 4, 10);

    fn select(prefix: u8, around: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
        select_candidates(&[], around, &[Subnet { ip: ME, prefix }])
    }

    fn ip(c: u8, d: u8) -> Ipv4Addr {
        Ipv4Addr::new(172, 16, c, d)
    }

    #[test]
    fn small_subnets_are_searched_completely() {
        let hosts = select(24, &[ME]);
        assert_eq!(hosts.len(), 253);
        assert_eq!((hosts[0], hosts[252]), (ip(4, 1), ip(4, 254)));
        assert!(!hosts.contains(&ME));

        let hosts = select(28, &[ME]);
        assert_eq!(
            (hosts.len(), hosts[0], hosts[12]),
            (13, ip(4, 1), ip(4, 14))
        );

        let hosts = select(22, &[ME]);
        assert_eq!(hosts.len(), 1021);
        assert!(hosts[..253].iter().all(|host| host.octets()[2] == 4));
        // These are ordinary hosts inside a /22; only its two ends are reserved.
        assert!(hosts.contains(&ip(4, 255)) && hosts.contains(&ip(5, 0)));
        assert!(!hosts.contains(&ip(4, 0)) && !hosts.contains(&ip(7, 255)));
    }

    #[test]
    fn large_subnets_are_searched_near_the_given_addresses() {
        // The device is in another /24 than this host, but in the same /22.
        let hosts = select(16, &[ME]);
        assert_eq!(hosts.len(), 1023);
        assert!(hosts.contains(&ip(6, 77)));
        assert!(!hosts.contains(&ip(8, 1)));

        // The last address was in another /22 of the same subnet.
        let hosts = select(16, &[ip(200, 5), ME]);
        assert_eq!(hosts.len(), 2047);
        assert_eq!((hosts[0], hosts[254]), (ip(200, 1), ip(4, 1)));
        assert!(hosts[507..].contains(&ip(203, 255)));
    }

    #[test]
    fn address_outside_local_subnets_keeps_its_24() {
        let elsewhere = Ipv4Addr::new(192, 168, 1, 50);
        let hosts = select(24, &[elsewhere, ME]);
        assert_eq!(hosts.len(), 254 + 253);
        assert_eq!(hosts[0], Ipv4Addr::new(192, 168, 1, 1));
        assert!(hosts.contains(&elsewhere));
        assert_eq!(select_candidates(&[], &[elsewhere], &[]).len(), 254);
    }

    #[test]
    fn overlaps_are_merged_with_neighbours_first() {
        let subnets = [
            Subnet { ip: ME, prefix: 16 },
            Subnet {
                ip: ip(5, 9),
                prefix: 24,
            },
        ];
        let around = [ME, ip(5, 9), ip(5, 20), ME];
        let hosts = select_candidates(&[ip(6, 6), ME, ip(4, 3)], &around, &subnets);
        assert_eq!(hosts[..3], [ip(6, 6), ip(4, 3), ip(4, 1)]);
        // The /22 without both own addresses and the ends of the inner /24.
        assert_eq!(hosts.len(), 1024 - 4);
        assert_eq!(unique(hosts.iter().copied()).len(), hosts.len());
    }

    #[test]
    fn number_of_candidates_is_limited() {
        let around = [ip(100, 1), ip(150, 1), ip(200, 1), ME];
        let hosts = select(16, &around);
        assert_eq!(hosts.len(), MAX_CANDIDATES);
        // The nearest addresses survive the limit.
        for near in [ip(100, 9), ip(150, 9), ip(200, 9), ip(4, 9)] {
            assert!(hosts.contains(&near));
        }
    }
}
