//! The real client against the simulated device, on loopback only.

use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use nichikon_echonet::{
    Client, ClientConfig, DiscoverOptions, Eoj, Epc, Esv, GetRequest, Outcome, UniqueId,
    decode_property_map,
};
use nichikon_simulator::{
    BATTERY, Counters, PCS, Power, SOLAR, Simulator, SimulatorConfig, made_up_id,
};

const LOOPBACK: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);

async fn client(config: ClientConfig) -> Client {
    let config = ClientConfig {
        local: LOOPBACK,
        ..config
    };
    Client::bind(config).await.unwrap()
}

fn fast(retries: u32) -> ClientConfig {
    ClientConfig {
        timeout: Duration::from_millis(100),
        retries,
        ..ClientConfig::default()
    }
}

async fn device(id: &[u8; 13]) -> Simulator {
    let config = SimulatorConfig {
        unique_id: made_up_id(id),
        ..SimulatorConfig::default()
    };
    Simulator::start(config).await.unwrap()
}

fn search(
    known_id: Option<UniqueId>,
    last: Option<&Simulator>,
    sweep: &[&Simulator],
) -> DiscoverOptions {
    DiscoverOptions {
        known_id,
        last_addr: last.map(Simulator::addr),
        candidates: sweep.iter().map(|s| s.addr()).collect(),
        multicast: None,
        multicast_wait: Duration::from_millis(100),
        sweep_wait: Duration::from_millis(100),
        ..DiscoverOptions::default()
    }
}

fn id(device: &[u8; 13]) -> Option<UniqueId> {
    Some(made_up_id(device))
}

#[tokio::test]
async fn reads_several_properties_at_once() {
    let device = device(b"DEVICE-A-0001").await;
    let client = client(fast(0)).await;
    let epcs = [Epc(0xE4), Epc(0xD3), Epc(0xCF)];
    let reply = client
        .get(device.addr(), BATTERY, &epcs)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reply.get(Epc(0xE4)), Some(&[0x22][..]));
    assert_eq!(reply.get(Epc(0xD3)), Some(&[0xFF, 0xFF, 0xFF, 0x18][..]));
    assert_eq!(reply.get(Epc(0xCF)), Some(&[0x43][..]));
    assert!(reply.refused.is_empty());
    assert_eq!(device.get_count(), 1);
    assert!(device.rejected().is_empty());
}

/// The device says itself what the house uses, together with the power of the grid. So however a load
/// is switched between two answers, the one that has them is right.
#[tokio::test]
async fn a_load_that_is_switched_during_a_reading_gives_no_false_power_of_the_house() {
    const FLOW: Epc = Epc(0xF5);
    let device = device(b"DEVICE-A-0001").await;
    let client = client(fast(0)).await;
    let read = async |object, epc| {
        let reply = client.get(device.addr(), object, &[epc]).await;
        reply.unwrap().unwrap().get(epc).unwrap().to_vec()
    };
    for watts in [0, 1200, 60_000] {
        let battery = read(BATTERY, Epc(0xD3)).await;
        let solar = read(SOLAR, Epc(0xE0)).await;
        device.switch_on(watts, Duration::from_secs(40));
        let flow = read(PCS, FLOW).await;
        let int = |bytes: &[u8]| i32::from_be_bytes(bytes.try_into().unwrap());
        let (grid, house) = (int(&flow[..4]), int(&flow[4..8]));
        assert_eq!(house, 265 + i32::from(watts));
        assert_eq!(int(&battery), -232);
        assert_eq!(solar, [0, 0]);
        assert_eq!(house, 232 - grid);
        device.advance(Duration::from_secs(40));
    }
}

#[tokio::test]
async fn large_answers_are_complete() {
    let device = device(b"DEVICE-A-0001").await;
    let client = client(fast(0)).await;
    // Close to the largest datagram that macOS sends.
    let epcs: Vec<_> = (0xA0..0xC0).map(Epc).collect();
    for epc in &epcs {
        device.set_property(BATTERY, *epc, [epc.0; 255]);
    }
    let reply = client.get(device.addr(), BATTERY, &epcs).await.unwrap();
    let values = reply.unwrap().values;
    assert_eq!(values.len(), epcs.len());
    assert!(values.iter().all(|(epc, value)| *value == [epc.0; 255]));
}

/// The other tests depend on this too, because the simulator always does it: the real device
/// answers from another port than the one it listens on.
#[tokio::test]
async fn answers_come_from_another_port() {
    let device = device(b"DEVICE-A-0001").await;
    let socket = tokio::net::UdpSocket::bind(LOOPBACK).await.unwrap();
    let request = GetRequest::new(1, BATTERY, &[Epc(0xE4)]).unwrap();
    socket
        .send_to(&request.encode(), device.addr())
        .await
        .unwrap();
    let (_, from) = socket.recv_from(&mut [0; 64]).await.unwrap();
    assert_eq!(from.ip(), *device.addr().ip());
    assert_ne!(from.port(), device.addr().port());

    let client = client(ClientConfig {
        device_port: device.addr().port(),
        ..fast(0)
    })
    .await;
    let reply = client.get(device.addr(), BATTERY, &[Epc(0xE4)]).await;
    assert!(reply.unwrap().is_some());
    // Each step of a search on its own.
    let steps = [
        search(None, Some(&device), &[]),
        search(None, None, &[&device]),
        DiscoverOptions {
            multicast: Some(device.addr()),
            ..search(None, None, &[])
        },
    ];
    for options in steps {
        let nodes = client.discover(options).await.unwrap().nodes;
        assert_eq!(nodes.len(), 1);
        // Where to send requests, not where the answer came from.
        assert_eq!(nodes[0].addr, device.addr());
    }
}

#[tokio::test]
async fn reads_everything_that_the_maps_announce() {
    let device = device(b"DEVICE-A-0001").await;
    let client = client(fast(0)).await;
    for eoj in [Eoj::NODE, BATTERY, SOLAR, PCS] {
        let map = client
            .get(device.addr(), eoj, &[Epc::GET_MAP])
            .await
            .unwrap()
            .unwrap();
        let epcs = decode_property_map(map.get(Epc::GET_MAP).unwrap()).unwrap();
        let reply = client
            .get(device.addr(), eoj, &epcs)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reply.values.len(), epcs.len());
    }
}

#[tokio::test]
async fn refused_properties_are_marked() {
    let device = device(b"DEVICE-A-0001").await;
    let client = client(fast(0)).await;
    device.refuse_property(SOLAR, Epc(0xE1));
    let epcs = [Epc(0xE0), Epc(0xE1), Epc(0xFE)];
    let reply = client
        .get(device.addr(), SOLAR, &epcs)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        reply.values.keys().copied().collect::<Vec<_>>(),
        [Epc(0xE0)]
    );
    assert_eq!(reply.refused, [Epc(0xE1), Epc(0xFE)]);
}

#[tokio::test]
async fn missing_object_is_silence() {
    let device = device(b"DEVICE-A-0001").await;
    let client = client(fast(0)).await;
    let reply = client
        .get(device.addr(), Eoj::new(0x0130, 1), &[Epc(0x80)])
        .await;
    assert_eq!(reply.unwrap(), None);
}

#[tokio::test]
async fn retries_overcome_packet_loss() {
    let device = device(b"DEVICE-A-0001").await;
    let patient = client(fast(2)).await;
    device.drop_next(2);
    let reply = patient
        .get(device.addr(), BATTERY, &[Epc(0xE4)])
        .await
        .unwrap();
    assert!(reply.is_some());
    assert_eq!(device.get_count(), 3);
    device.drop_next(3);
    let reply = patient
        .get(device.addr(), BATTERY, &[Epc(0xE4)])
        .await
        .unwrap();
    assert_eq!(reply, None);

    device.set_drop_percent(40);
    let before = device.get_count();
    let client = client(ClientConfig {
        timeout: Duration::from_millis(30),
        ..fast(15)
    })
    .await;
    for _ in 0..40 {
        let reply = client
            .get(device.addr(), BATTERY, &[Epc(0xE4)])
            .await
            .unwrap();
        assert!(reply.is_some());
    }
    assert!(device.get_count() - before > 40, "nothing was lost");
}

#[tokio::test]
async fn offline_then_online() {
    let device = device(b"DEVICE-A-0001").await;
    let client = client(fast(1)).await;
    device.set_online(false);
    let start = Instant::now();
    let reply = client
        .get(device.addr(), BATTERY, &[Epc(0xE4)])
        .await
        .unwrap();
    assert_eq!(reply, None);
    assert!(start.elapsed() >= Duration::from_millis(200));
    device.set_online(true);
    let reply = client
        .get(device.addr(), BATTERY, &[Epc(0xE4)])
        .await
        .unwrap();
    assert!(reply.is_some());
}

#[tokio::test]
async fn answers_can_go_to_a_fixed_port() {
    let device = device(b"DEVICE-A-0001").await;
    let client = client(fast(0)).await;
    let port = client.local_addr().unwrap().port();
    let other = UdpSocket::bind(LOOPBACK).unwrap();
    device.set_reply_port(Some(port));
    assert!(
        client
            .get(device.addr(), BATTERY, &[Epc(0xE4)])
            .await
            .unwrap()
            .is_some()
    );
    device.set_reply_port(Some(other.local_addr().unwrap().port()));
    assert_eq!(
        client
            .get(device.addr(), BATTERY, &[Epc(0xE4)])
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn counters_read_over_the_network_stay_balanced() {
    let device = device(b"DEVICE-A-0001").await;
    let client = client(fast(0)).await;
    let read = async || {
        let int = |bytes: &[u8]| i64::from(i32::from_be_bytes(bytes[..4].try_into().unwrap()));
        let get =
            async |eoj, epcs: &[Epc]| client.get(device.addr(), eoj, epcs).await.unwrap().unwrap();
        let battery = get(BATTERY, &[Epc(0xD3)]).await;
        let solar = get(SOLAR, &[Epc(0xE0)]).await;
        let pcs = get(PCS, &[Epc(0xE0), Epc(0xE3), Epc(0xF5), Epc(0xF6)]).await;
        let pv = solar.get(Epc(0xE0)).unwrap();
        let f5 = pcs.get(Epc(0xF5)).unwrap();
        let f6 = pcs.get(Epc(0xF6)).unwrap();
        let pv_w = i64::from(u16::from_be_bytes([pv[0], pv[1]]));
        let house_w = pv_w - int(battery.get(Epc(0xD3)).unwrap()) - int(f5);
        assert_eq!(house_w, int(&f5[4..]));
        int(f6) - int(&f6[4..]) + int(pcs.get(Epc(0xE3)).unwrap())
            - int(pcs.get(Epc(0xE0)).unwrap())
    };
    let mut before = read().await;
    for (pv_w, battery_w, house_w) in [(0, -232, 265), (5000, 2000, 700), (3000, -400, 500)] {
        device.set_power(Power {
            pv_w,
            battery_w,
            house_w,
        });
        device.advance(Duration::from_secs(3600));
        let after = read().await;
        assert!((after - before - i64::from(house_w)).abs() <= 5);
        before = after;
    }
    device.set_counters(Counters::default());
    assert_eq!(read().await, 0);
}

#[tokio::test]
async fn other_services_are_recorded_and_change_nothing() {
    let device = device(b"DEVICE-A-0001").await;
    let sender = UdpSocket::bind(LOOPBACK).unwrap();
    sender
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    // Written out by hand: the library offers no way to build these.
    let mut frame = hex::decode("1081000105FF01027D016101DA0142").unwrap();
    device.set_online(false);
    for esv in [0x60, 0x61, 0x73] {
        frame[10] = esv;
        sender.send_to(&frame, device.addr()).unwrap();
    }
    sender.send_to(b"noise", device.addr()).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let services: Vec<_> = device.rejected().iter().map(|r| r.esv).collect();
    assert_eq!(
        services,
        [Some(Esv(0x60)), Some(Esv(0x61)), Some(Esv(0x73)), None]
    );
    assert_eq!(device.rejected()[2].payload, frame);
    assert_eq!(device.property(BATTERY, Epc(0xDA)), Some(vec![0x46]));
    assert_eq!(device.get_count(), 0);
}

#[tokio::test]
async fn known_id_at_the_last_address_ends_the_search() {
    let wanted = device(b"DEVICE-A-0001").await;
    let other = device(b"DEVICE-B-0001").await;
    let client = client(fast(0)).await;
    let options = search(id(b"DEVICE-A-0001"), Some(&wanted), &[&other]);
    let result = client.discover(options).await.unwrap();
    let Outcome::Found(node) = result.outcome else {
        panic!("{result:?}")
    };
    assert_eq!(
        (node.addr, node.unique_id),
        (wanted.addr(), id(b"DEVICE-A-0001"))
    );
    assert_eq!(node.manufacturer, Some([0x00, 0x00, 0x6C]));
    assert_eq!(node.instances, [BATTERY, SOLAR, PCS]);
    assert_eq!((wanted.get_count(), other.get_count()), (1, 0));
}

#[tokio::test]
async fn known_id_is_found_after_the_address_changed() {
    let impostor = device(b"DEVICE-B-0001").await;
    let wanted = device(b"DEVICE-A-0001").await;
    let later = device(b"DEVICE-C-0001").await;
    let client = client(fast(0)).await;
    let options = DiscoverOptions {
        sweep_delay: Duration::from_millis(100),
        ..search(
            id(b"DEVICE-A-0001"),
            Some(&impostor),
            &[&impostor, &wanted, &later],
        )
    };
    let result = client.discover(options).await.unwrap();
    assert!(matches!(&result.outcome, Outcome::Found(node) if node.addr == wanted.addr()));
    assert_eq!(result.nodes.len(), 2);
    assert_eq!((impostor.get_count(), later.get_count()), (1, 0));
}

/// While a device starts up, it may answer without telling its ID.
#[tokio::test]
async fn an_incomplete_answer_is_followed_by_another_question() {
    let silent = device(b"DEVICE-B-0001").await;
    silent.set_online(false);
    let device = device(b"DEVICE-A-0001").await;
    let client = client(ClientConfig {
        device_port: device.addr().port(),
        ..fast(0)
    })
    .await;
    let known = id(b"DEVICE-A-0001");
    let by_multicast = DiscoverOptions {
        multicast: Some(device.addr()),
        ..search(known.clone(), Some(&device), &[])
    };
    let one_by_one = DiscoverOptions {
        sweep_delay: Duration::from_millis(100),
        ..search(known.clone(), Some(&device), &[&silent, &device])
    };
    for options in [by_multicast, one_by_one] {
        for epc in [Epc::UNIQUE_ID, Epc::INSTANCE_LIST] {
            device.refuse_property(Eoj::NODE, epc);
            let asked = device.get_count();
            let start_up = async {
                while device.get_count() == asked {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                device.restore_property(Eoj::NODE, epc);
            };
            let (result, ()) = tokio::join!(client.discover(options.clone()), start_up);
            let Outcome::Found(node) = result.unwrap().outcome else {
                panic!("not found after {epc} was missing")
            };
            assert_eq!(node.unique_id, known);
            assert_eq!(node.instances, [BATTERY, SOLAR, PCS]);
        }
    }

    // If it stays like that, it is not taken for another device.
    device.refuse_property(Eoj::NODE, Epc::UNIQUE_ID);
    let options = search(known, Some(&device), &[&device]);
    let result = client.discover(options).await.unwrap();
    assert_eq!((result.outcome, result.nodes.len()), (Outcome::NotFound, 1));
}

#[tokio::test]
async fn address_taken_over_by_another_device_is_reported() {
    let device = device(b"DEVICE-A-0001").await;
    let client = client(fast(0)).await;
    device.set_unique_id(made_up_id(b"DEVICE-B-0001"));
    let options = search(id(b"DEVICE-A-0001"), Some(&device), &[&device]);
    let result = client.discover(options).await.unwrap();
    let Outcome::DifferentDevice(nodes) = result.outcome else {
        panic!("{result:?}")
    };
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].unique_id, id(b"DEVICE-B-0001"));
}

#[tokio::test]
async fn several_devices_are_ambiguous_without_an_id() {
    let first = device(b"DEVICE-A-0001").await;
    let second = device(b"DEVICE-B-0001").await;
    let offline = device(b"DEVICE-C-0001").await;
    offline.set_online(false);
    let client = client(fast(0)).await;
    let options = search(None, None, &[&first, &second, &offline]);
    let result = client.discover(options).await.unwrap();
    assert!(matches!(&result.outcome, Outcome::Ambiguous(nodes) if nodes.len() == 2));

    second.set_online(false);
    let options = search(None, None, &[&first, &second, &offline]);
    let result = client.discover(options).await.unwrap();
    assert!(matches!(&result.outcome, Outcome::Found(node) if node.addr == first.addr()));

    first.set_online(false);
    let options = search(id(b"DEVICE-A-0001"), Some(&first), &[&first, &second]);
    let result = client.discover(options).await.unwrap();
    assert_eq!((result.outcome, result.nodes.len()), (Outcome::NotFound, 0));
}

#[tokio::test]
async fn multicast_step_is_repeated_once() {
    let device = device(b"DEVICE-A-0001").await;
    let client = client(ClientConfig {
        device_port: device.addr().port(),
        ..fast(0)
    })
    .await;
    // A loopback address stands in for the group, so nothing leaves this host.
    let options = |known_id| DiscoverOptions {
        multicast: Some(device.addr()),
        ..search(known_id, None, &[])
    };
    device.drop_next(1);
    let result = client
        .discover(options(id(b"DEVICE-A-0001")))
        .await
        .unwrap();
    assert!(matches!(&result.outcome, Outcome::Found(node) if node.addr == device.addr()));
    assert_eq!(device.get_count(), 2);
    // The first answer is enough for a known device, but not for a complete search.
    client
        .discover(options(id(b"DEVICE-A-0001")))
        .await
        .unwrap();
    assert_eq!(device.get_count(), 3);
    let result = client.discover(options(None)).await.unwrap();
    assert_eq!((device.get_count(), result.nodes.len()), (5, 1));
}

#[tokio::test]
async fn identify_reports_silence_as_none() {
    let device = device(b"DEVICE-A-0001").await;
    let client = client(fast(0)).await;
    let node = client.identify(device.addr()).await.unwrap().unwrap();
    assert!(node.is_nichicon_ess());
    device.set_online(false);
    assert_eq!(client.identify(device.addr()).await.unwrap(), None);
}
