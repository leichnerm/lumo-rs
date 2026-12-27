use super::{Decoder, Receiver};

use std::time::{Duration, Instant};
const WIRE: &[u8] = include_bytes!("lumo.udp");
const NV12: &[u8] = include_bytes!("lumo.nv12");

#[test]
fn lossless_for_each_single_loss_including_parity() {
    assert_eq!(WIRE.len(), 41 * 1248);
    for lost in 0..=40 {
        let mut d = Decoder::default();
        let now = Instant::now();
        let mut frames = 0;
        for (i, p) in WIRE.as_chunks::<1248>().0.iter().enumerate().rev() {
            if i == lost {
                continue;
            }
            if let Some(f) = d.push(p, now) {
                assert_eq!(f.nv12, NV12);
                assert_eq!(f.interpolated_blocks, 0);
                assert_eq!(f.recovered, lost != 40);
                frames += 1;
            }
            assert!(d.push(p, now).is_none());
        }
        assert_eq!(frames, 1);
    }
}

#[test]
fn partial_deadline_and_temporal_repair() {
    let now = Instant::now();
    for stable in [false, true] {
        let mut d = Decoder::default();
        if stable {
            for p in WIRE.as_chunks::<1248>().0 {
                d.push(p, now);
            }
        }
        for p in WIRE.as_chunks::<1248>().0.iter().skip(2) {
            let mut p = p.to_vec();
            p[11] = 43;
            assert!(d.push(&p, now).is_none());
        }
        assert!(d.expire(now + Duration::from_millis(20)).is_none());
        let f = d.expire(now + Duration::from_millis(31)).unwrap();
        assert_eq!(f.interpolated_blocks, 408);
        if stable {
            assert_eq!(f.nv12, NV12);
        } else {
            // First missing block has only one intact neighbour directly below it.
            assert_eq!(f.nv12[0], NV12[480]);
            assert_eq!(f.nv12[32640], NV12[32880]);
        }
        assert!(d.push(&WIRE[..1248], now).is_none());
    }
}

#[test]
fn no_fec_bad_lengths_and_excess_loss() {
    let now = Instant::now();
    let mut d = Decoder::default();
    for len in 0..1248 {
        assert!(d.push(&WIRE[..len], now).is_none());
    }
    let mut zero = WIRE[..1248].to_vec();
    zero[17] = 0;
    assert!(d.push(&zero, now).is_none());
    for (i, p) in WIRE.as_chunks::<1248>().0.iter().take(40).enumerate() {
        let mut p = p.to_vec();
        p[20] = 0;
        let result = d.push(&p, now);
        if i == 39 {
            assert_eq!(result.unwrap().nv12, NV12)
        } else {
            assert!(result.is_none())
        }
    }
    for p in WIRE.as_chunks::<1248>().0.iter().skip(9) {
        let mut p = p.to_vec();
        p[11] = 43;
        assert!(d.push(&p, now).is_none());
    }
    assert!(d.expire(now + Duration::from_millis(31)).is_none());
}

#[test]
fn udp_socket() {
    use std::net::{Ipv4Addr, UdpSocket};
    let localhost = Ipv4Addr::LOCALHOST;
    let mut receiver = Receiver::bind(localhost, 0).unwrap();
    let socket = UdpSocket::bind((localhost, 0)).unwrap();
    let addr = (localhost, receiver.local_port().unwrap());
    assert!(!receiver.streaming);
    for (i, p) in WIRE.as_chunks::<1248>().0.iter().enumerate() {
        if i == 17 {
            continue;
        }
        socket.send_to(p, addr).unwrap();
        let frame = receiver.step().unwrap();
        if i == 40 {
            assert_eq!(frame.unwrap().nv12, NV12);
        } else {
            assert!(frame.is_none());
        }
    }
    assert!(receiver.streaming);
    receiver.decoder.last.as_mut().unwrap().1 = Instant::now() - super::SESSION_IDLE;
    socket.send_to(&[0], addr).unwrap();
    assert!(receiver.step().unwrap().is_none());
    assert!(!receiver.streaming);
}
