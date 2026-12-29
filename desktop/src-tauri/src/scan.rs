//! Find devices: one look round the home network, only when asked and never during a game. It opens
//! and closes a connection to a few well-known ports on each address and listens for what devices
//! announce about themselves. It logs in to nothing, sends no command and changes nothing.
//! What it hears stays in memory; no address leaves the backend.

use crate::devices::Kind;
use std::collections::{BTreeSet, HashMap};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Video streams, then smart lights: Tuya, Kasa, Nanoleaf, Yeelight.
const PORTS: [u16; 6] = [554, 8554, 6668, 9999, 16021, 55443];
const CAMERA_PORTS: [u16; 2] = [554, 8554];
const AT_ONCE: usize = 128;
const ANSWER: Duration = Duration::from_millis(700);
const LONGEST: Duration = Duration::from_secs(60);
const LISTEN: Duration = Duration::from_secs(3);
const MAX_ADDRESSES: u32 = 1024;
/// What devices announce over multicast DNS.
const SERVICES: [&str; 7] = ["_hue._tcp", "_wled._tcp", "_nanoleafapi._tcp", "_rtsp._tcp", "_hap._tcp", "_matter._tcp", "_matterc._udp"];
const MDNS: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);

/// What one device answered.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Heard {
    pub ports: Vec<u16>,
    pub announced: BTreeSet<&'static str>,
}

/// The addresses to look at: this PC's own private network, and only if it is a small one.
pub fn targets(ip: Ipv4Addr, prefix: u8) -> Result<Vec<Ipv4Addr>, String> {
    if !ip.is_private() || prefix > 30 {
        return Err("This doesn't look like a home network. If a VPN is on, turn it off and try again.".into());
    }
    let size = 1u32.checked_shl(32 - u32::from(prefix)).unwrap_or(u32::MAX);
    if size > MAX_ADDRESSES {
        return Err("This network is too large to look through.".into());
    }
    let first = u32::from(ip) & !(size - 1);
    Ok((first + 1..first + size - 1).map(Ipv4Addr::from).filter(|a| *a != ip).collect())
}

/// What a device probably is, from what it answered. None when that says nothing.
pub fn hint(h: &Heard) -> Option<Kind> {
    if h.ports.iter().any(|p| CAMERA_PORTS.contains(p)) || h.announced.contains("_rtsp._tcp") {
        Some(Kind::Camera)
    } else if !h.ports.is_empty() || ["_hue._tcp", "_wled._tcp", "_nanoleafapi._tcp"].iter().any(|s| h.announced.contains(s)) {
        Some(Kind::Light)
    } else {
        None
    }
}

/// The open standard a device says it speaks, which is how Rig Doctor could control it.
pub fn speaks(h: &Heard) -> Option<&'static str> {
    if h.announced.contains("_matter._tcp") || h.announced.contains("_matterc._udp") {
        Some("Matter")
    } else {
        h.announced.contains("_hap._tcp").then_some("HomeKit")
    }
}

/// Whether a look may start now.
pub fn allowed(game: Option<&str>, running: bool) -> Result<(), String> {
    if game.is_some() {
        Err("Close your game first, then scan.".into())
    } else if running {
        Err("Already looking.".into())
    } else {
        Ok(())
    }
}

/// A question for every service at once.
fn question() -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, SERVICES.len() as u8, 0, 0, 0, 0, 0, 0];
    for s in SERVICES {
        q.extend(encoded(s));
        q.extend(LOCAL_PTR);
    }
    q
}

/// ".local", then PTR, then an answer straight back to this socket.
const LOCAL_PTR: [u8; 11] = [5, b'l', b'o', b'c', b'a', b'l', 0, 0, 12, 0x80, 1];

/// "_hue._tcp" as it stands in a DNS packet.
fn encoded(service: &str) -> Vec<u8> {
    service.split('.').flat_map(|p| std::iter::once(p.len() as u8).chain(p.bytes())).collect()
}

/// The part of a reply after the questions it repeats. None for anything that isn't a reply.
fn answers_in(reply: &[u8]) -> Option<&[u8]> {
    if reply.len() < 12 || reply[2] & 0x80 == 0 {
        return None;
    }
    let mut at = 12;
    for _ in 0..u16::from_be_bytes([reply[4], reply[5]]) {
        loop {
            match *reply.get(at)? {
                0 => break at += 1,
                // The rest of the name is a pointer to one that came before.
                n if n >= 0xc0 => break at += 2,
                n => at += 1 + usize::from(n),
            }
        }
        at += 4;
    }
    reply.get(at..)
}

/// The services a reply announces. A reply repeats what it was asked, so the questions are passed
/// over. The rest is only looked through, never unpacked: a reply is a stranger's bytes.
fn services_in(reply: &[u8]) -> Vec<&'static str> {
    let Some(answers) = answers_in(reply) else { return Vec::new() };
    SERVICES.into_iter().filter(|s| { let e = encoded(s); answers.windows(e.len()).any(|w| w.eq_ignore_ascii_case(&e)) }).collect()
}

fn listen(me: Ipv4Addr, stop: &AtomicBool, heard: &Mutex<HashMap<Ipv4Addr, Heard>>) -> std::io::Result<()> {
    let s = UdpSocket::bind((me, 0))?;
    s.set_read_timeout(Some(Duration::from_millis(250)))?;
    s.send_to(&question(), MDNS)?;
    let until = Instant::now() + LISTEN;
    let mut buf = [0u8; 9000];
    while Instant::now() < until && !stop.load(Ordering::Relaxed) {
        let Ok((n, SocketAddr::V4(from))) = s.recv_from(&mut buf) else { continue };
        let found = services_in(&buf[..n]);
        if !found.is_empty() {
            heard.lock().unwrap_or_else(|e| e.into_inner()).entry(*from.ip()).or_default().announced.extend(found);
        }
    }
    Ok(())
}

/// Looks at every address. `halt` is asked now and then, and a yes ends it early.
pub fn look(me: Ipv4Addr, targets: &[Ipv4Addr], halt: impl Fn() -> bool) -> HashMap<Ipv4Addr, Heard> {
    look_at(me, targets, &PORTS, halt)
}

fn look_at(me: Ipv4Addr, targets: &[Ipv4Addr], ports: &[u16], halt: impl Fn() -> bool) -> HashMap<Ipv4Addr, Heard> {
    let heard = Mutex::new(HashMap::<Ipv4Addr, Heard>::new());
    let (stop, next, left) = (AtomicBool::new(false), AtomicUsize::new(0), AtomicUsize::new(0));
    let total = targets.len() * ports.len();
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = listen(me, &stop, &heard);
        });
        for _ in 0..AT_ONCE.min(total) {
            left.fetch_add(1, Ordering::Relaxed);
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= total || stop.load(Ordering::Relaxed) {
                        break;
                    }
                    // Port by port, so no device is asked everything at once.
                    let (ip, port) = (targets[i % targets.len()], ports[i / targets.len()]);
                    if TcpStream::connect_timeout(&SocketAddr::from((ip, port)), ANSWER).is_ok() {
                        heard.lock().unwrap_or_else(|e| e.into_inner()).entry(ip).or_default().ports.push(port);
                    }
                }
                left.fetch_sub(1, Ordering::Relaxed);
            });
        }
        let end = Instant::now() + LONGEST;
        let mut asked = Instant::now();
        while left.load(Ordering::Relaxed) > 0 {
            std::thread::sleep(Duration::from_millis(100));
            let ask = asked.elapsed() >= Duration::from_secs(3);
            if ask {
                asked = Instant::now();
            }
            if Instant::now() >= end || (ask && halt()) {
                stop.store(true, Ordering::Relaxed);
            }
        }
    });
    heard.into_inner().unwrap_or_else(|e| e.into_inner())
}

/// This PC's address on the network it goes out by, and that network's size.
pub fn here() -> Option<(Ipv4Addr, u8)> {
    // Asking which address would be used sends nothing.
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((Ipv4Addr::new(1, 1, 1, 1), 9)).ok()?;
    let SocketAddr::V4(me) = s.local_addr().ok()? else { return None };
    let nets = sysinfo::Networks::new_with_refreshed_list();
    let prefix = nets.values().flat_map(|n| n.ip_networks()).find(|n| n.addr == std::net::IpAddr::V4(*me.ip()))?.prefix;
    Some((*me.ip(), prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(ports: &[u16], announced: &[&'static str]) -> Heard {
        Heard { ports: ports.to_vec(), announced: announced.iter().copied().collect() }
    }

    #[test]
    fn looks_only_at_small_private_networks() {
        let t = targets(Ipv4Addr::new(192, 168, 7, 20), 24).unwrap();
        assert_eq!((t.len(), t[0], t[252]), (253, Ipv4Addr::new(192, 168, 7, 1), Ipv4Addr::new(192, 168, 7, 254)));
        assert!(!t.contains(&Ipv4Addr::new(192, 168, 7, 20)), "not this PC");
        assert_eq!(targets(Ipv4Addr::new(10, 0, 4, 9), 22).unwrap().len(), 1021);
        assert!(targets(Ipv4Addr::new(10, 0, 4, 9), 21).is_err());
        assert!(targets(Ipv4Addr::new(10, 0, 4, 9), 0).is_err());
        assert!(targets(Ipv4Addr::new(10, 0, 4, 9), 32).is_err(), "a VPN's own address");
        assert!(targets(Ipv4Addr::new(203, 0, 113, 5), 24).is_err());
    }

    #[test]
    fn hints_come_from_ports_and_announcements() {
        assert_eq!(hint(&heard(&[554], &[])), Some(Kind::Camera));
        assert_eq!(hint(&heard(&[8554, 9999], &[])), Some(Kind::Camera));
        for p in [6668, 9999, 16021, 55443] {
            assert_eq!(hint(&heard(&[p], &[])), Some(Kind::Light));
        }
        assert_eq!(hint(&heard(&[], &["_hue._tcp"])), Some(Kind::Light));
        assert_eq!(hint(&heard(&[], &["_matter._tcp"])), None, "Matter alone says nothing about what it is");
        assert_eq!(hint(&heard(&[], &[])), None);
    }

    #[test]
    fn standards_are_named() {
        assert_eq!(speaks(&heard(&[], &["_hap._tcp", "_matter._tcp"])), Some("Matter"));
        assert_eq!(speaks(&heard(&[], &["_hap._tcp"])), Some("HomeKit"));
        assert_eq!(speaks(&heard(&[554], &[])), None);
    }

    #[test]
    fn never_during_a_game_or_twice_at_once() {
        assert_eq!(allowed(Some("League"), false).unwrap_err(), "Close your game first, then scan.");
        assert_eq!(allowed(None, true).unwrap_err(), "Already looking.");
        assert!(allowed(None, false).is_ok());
    }

    #[test]
    fn replies_are_read_and_questions_and_junk_are_not() {
        let mut r = question();
        assert!(services_in(&r).is_empty(), "a question is not an announcement");
        r[2] = 0x84;
        assert!(services_in(&r).is_empty(), "nor is a reply that only repeats what it was asked");
        r.extend(encoded("_matter._tcp"));
        r.extend(LOCAL_PTR);
        assert_eq!(services_in(&r), ["_matter._tcp"]);
        for junk in [vec![0x84; 5], vec![0xff; 600], r[..20].to_vec()] {
            assert!(services_in(&junk).is_empty());
        }
    }

    #[test]
    fn finds_an_open_port_and_stops_when_told() {
        let l = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let me = Ipv4Addr::LOCALHOST;
        let found = look_at(me, &[me], &[port], || false);
        assert_eq!(found[&me].ports, [port]);
        // A documentation address never answers: only the halt can end this before every wait is over.
        let many = vec![Ipv4Addr::new(192, 0, 2, 1); 20_000];
        let t = Instant::now();
        look_at(me, &many, &[9], || true);
        assert!(t.elapsed() < Duration::from_secs(10));
    }
}
