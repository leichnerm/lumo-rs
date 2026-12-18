use super::{LightOutput, Provider, Settings};
use crate::config::{DeviceTarget, LedMatrix, StopMode, Wled};
use anyhow::{Result, ensure};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};

pub fn discover() -> Result<BTreeMap<Ipv4Addr, String>> {
    let daemon = ServiceDaemon::new()?;
    let events = daemon.browse("_wled._tcp.local.")?;
    let end = Instant::now() + Duration::from_secs(2);
    let mut found = BTreeMap::new();
    while Instant::now() < end {
        match events.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                for ip in info
                    .get_addresses_v4()
                    .into_iter()
                    .filter(Ipv4Addr::is_private)
                {
                    found.insert(ip, info.get_hostname().trim_end_matches('.').to_owned());
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    daemon.shutdown()?;
    Ok(found)
}

#[derive(Serialize, Deserialize)]
pub struct Info {
    name: String,
    ver: String,
    leds: Leds,
}
#[derive(Serialize, Deserialize)]
struct Leds {
    count: usize,
}

pub fn info(ip: Ipv4Addr) -> Result<Info> {
    ensure!(ip.is_private());
    let mut http = curl::easy::Easy::new();
    http.url(&format!("http://{ip}/json/info"))?;
    http.proxy("")?;
    http.timeout(Duration::from_secs(3))?;
    let mut bytes = Vec::new();
    {
        let mut transfer = http.transfer();
        transfer.write_function(|data| {
            if bytes.len() + data.len() > 65536 {
                return Ok(0);
            }
            bytes.extend_from_slice(data);
            Ok(data.len())
        })?;
        transfer.perform()?;
    }
    ensure!(http.response_code()? == 200);
    Ok(serde_json::from_slice(&bytes)?)
}

// DDP v1, RGB24, display destination. Sequence zero disables sequence checking.
fn send_frame(socket: &UdpSocket, addr: SocketAddrV4, pixels: &[[u8; 3]]) -> std::io::Result<()> {
    const SIZE: usize = 1440;
    let mut packet = [0u8; SIZE + 10];
    packet[2] = 0x0b;
    packet[3] = 1;
    let bytes = pixels.as_flattened();
    for (i, data) in bytes.chunks(SIZE).enumerate() {
        let offset = i * SIZE;
        packet[0] = 0x40 | u8::from(offset + data.len() == bytes.len());
        packet[4..8].copy_from_slice(&(offset as u32).to_be_bytes());
        packet[8..10].copy_from_slice(&(data.len() as u16).to_be_bytes());
        packet[10..10 + data.len()].copy_from_slice(data);
        socket.send_to(&packet[..10 + data.len()], addr)?;
    }
    Ok(())
}

fn index(w: Wled, matrix: Option<LedMatrix>, i: usize) -> usize {
    let i = if w.reverse { w.count - 1 - i } else { i };
    let Some(m) = matrix else { return i };
    let (mut x, mut y) = if w.vertical {
        (i / m.rows, i % m.rows)
    } else {
        (i % m.columns, i / m.columns)
    };
    if m.serpentine {
        if w.vertical && x % 2 == 1 {
            y = m.rows - 1 - y;
        }
        if !w.vertical && y % 2 == 1 {
            x = m.columns - 1 - x;
        }
    }
    if w.right {
        x = m.columns - 1 - x;
    }
    if w.bottom {
        y = m.rows - 1 - y;
    }
    // Engine pixels are already stored in row wiring order.
    if m.serpentine && y % 2 == 1 {
        x = m.columns - 1 - x;
    }
    y * m.columns + x
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Pattern {
    Identify,
    Chase,
    Cancel,
}
#[derive(Deserialize)]
pub struct Test {
    pub id: String,
    pub pattern: Pattern,
}

#[derive(Default, Serialize, Clone, PartialEq)]
pub struct Stats {
    fps: u32,
    packets: u32,
    bytes: u32,
    errors: u64,
    skipped: u64,
    testing: bool,
    sending: bool,
}
pub type Status = HashMap<String, Stats>;

struct Stream {
    config: Wled,
    pixels: Vec<[u8; 3]>,
    preview: Vec<[u8; 3]>,
    test: Option<(Pattern, Instant)>,
    next: Instant,
    since: Instant,
    frames: u32,
    stats: Stats,
    active: bool,
}
impl Stream {
    fn new(config: Wled, now: Instant) -> Self {
        Self {
            config,
            preview: vec![[0; 3]; config.count],
            pixels: vec![[0; 3]; config.count],
            test: None,
            next: now,
            since: now,
            frames: 0,
            stats: Stats::default(),
            active: false,
        }
    }
    fn update(
        &mut self,
        socket: &UdpSocket,
        now: Instant,
        input: Option<(&LightOutput, Option<LedMatrix>)>,
        brightness: f32,
        assigned: bool,
    ) {
        let w = self.config;
        self.test = self.test.filter(|(pattern, start)| {
            now.duration_since(*start)
                < Duration::from_secs(if matches!(pattern, Pattern::Identify) {
                    2
                } else {
                    6
                })
        });
        self.stats.testing = self.test.is_some();
        if self.test.is_none()
            && input.is_none()
            && (!assigned || !self.active || w.stop == StopMode::Restore)
        {
            self.active = false;
            self.stats.sending = false;
            self.frames = 0;
            self.since = now;
            self.next = now;
            self.stats.fps = 0;
            self.stats.packets = 0;
            self.stats.bytes = 0;
            return;
        }
        if !self.active && !self.stats.sending && self.frames == 0 {
            self.next = now;
            self.since = now;
        }
        if now < self.next {
            return;
        }
        let period = Duration::from_secs_f64(1. / w.fps as f64);
        // Count missed transmit slots independently of local UDP send failures.
        let missed = now.duration_since(self.next).as_nanos() / period.as_nanos();
        self.stats.skipped += missed as u64;
        self.next = if missed > 0 {
            now + period
        } else {
            self.next + period
        };
        if let Some((pattern, start)) = self.test {
            self.preview.fill([0; 3]);
            let level = (brightness * 96.).round() as u8;
            let elapsed = now.duration_since(start).as_secs_f32();
            match pattern {
                Pattern::Identify => self.preview.fill([level; 3]),
                Pattern::Chase => {
                    let pos = ((elapsed / 6. * w.count as f32) as usize).min(w.count - 1);
                    let width = w.count.div_ceil(60);
                    for i in pos.saturating_sub(width - 1)..=pos {
                        // Chase physical indices so wiring can be inspected before assignment.
                        self.preview[i][elapsed as usize % 3] = level;
                    }
                }
                Pattern::Cancel => unreachable!(),
            }
        } else if let Some((light, matrix)) = input {
            self.active = true;
            for (i, rgb) in self.pixels.iter_mut().enumerate() {
                let p = light.pixels[index(w, matrix, i)];
                let gain = (p.brightness * brightness).powf(1. / 2.2);
                *rgb = p.rgb.map(|v| (v * gain * 255.).round() as u8);
            }
        } else if w.stop == StopMode::Blackout {
            self.pixels.fill([0; 3]);
        }
        self.stats.sending = send_frame(
            socket,
            SocketAddrV4::new(w.ip, 4048),
            if self.test.is_some() {
                &self.preview
            } else {
                &self.pixels
            },
        )
        .is_ok();
        if self.stats.sending {
            self.frames += 1;
        } else {
            self.stats.errors += 1;
        }
        let elapsed = now.duration_since(self.since);
        if elapsed >= Duration::from_secs(1) {
            self.stats.fps = (self.frames as f64 / elapsed.as_secs_f64()).round() as u32;
            self.stats.packets = self.stats.fps * w.count.div_ceil(480) as u32;
            self.stats.bytes = self.stats.fps * w.count as u32 * 3 + self.stats.packets * 10;
            self.frames = 0;
            self.since = now;
        }
    }
}

pub struct Controller {
    settings: watch::Receiver<Arc<Settings>>,
    socket: Option<UdpSocket>,
    streams: HashMap<String, Stream>,
    tests: mpsc::Receiver<Test>,
    status: watch::Sender<Status>,
}

impl Controller {
    pub fn new(
        settings: watch::Receiver<Arc<Settings>>,
    ) -> (Self, mpsc::Sender<Test>, watch::Receiver<Status>) {
        let (tx, tests) = mpsc::channel(16);
        let (status, rx) = watch::channel(Status::new());
        (
            Self {
                settings,
                socket: None,
                streams: HashMap::new(),
                tests,
                status,
            },
            tx,
            rx,
        )
    }
}
impl Provider for Controller {
    fn name(&self) -> &'static str {
        "wled"
    }
    fn interval(&self) -> Duration {
        Duration::from_secs_f64(1. / 60.)
    }
    fn stop(&mut self) -> Result<()> {
        self.send(&[])
    }
    fn send(&mut self, lights: &[LightOutput]) -> Result<()> {
        let settings = self.settings.borrow_and_update().clone();
        let now = Instant::now();
        self.streams.retain(|id, s| {
            settings
                .devices
                .iter()
                .any(|d| d.id == *id && d.target == DeviceTarget::Wled(s.config))
        });
        for d in &settings.devices {
            if let DeviceTarget::Wled(w) = d.target
                && w.enabled
                && !self.streams.contains_key(&d.id)
            {
                self.streams.insert(d.id.clone(), Stream::new(w, now));
            }
        }
        while let Ok(test) = self.tests.try_recv() {
            if let Some(s) = self.streams.get_mut(&test.id) {
                s.test = (!matches!(test.pattern, Pattern::Cancel)).then_some((test.pattern, now));
            }
        }
        if !self.streams.is_empty() && self.socket.is_none() {
            let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
            socket.set_nonblocking(true)?;
            self.socket = Some(socket);
        }
        let mut status = Status::new();
        for d in &settings.devices {
            let Some(s) = self.streams.get_mut(&d.id) else {
                continue;
            };
            let input = d.light.as_ref().and_then(|id| {
                let light = lights
                    .iter()
                    .find(|l| &l.id == id && l.pixels.len() == s.config.count)?;
                let strip = settings
                    .room
                    .lights
                    .iter()
                    .find(|l| &l.id == id)?
                    .strip
                    .as_ref()?;
                Some((light, strip.matrix))
            });
            s.update(
                self.socket.as_ref().unwrap(),
                now,
                input,
                d.brightness,
                d.light.is_some(),
            );
            status.insert(d.id.clone(), s.stats.clone());
        }
        self.status.send_if_modified(|old| {
            if *old == status {
                false
            } else {
                *old = status;
                true
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ddp_loopback() -> Result<()> {
        let receiver = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        receiver.set_read_timeout(Some(Duration::from_secs(1)))?;
        let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, receiver.local_addr()?.port());
        for count in [1, 480, 481, 960, 1024] {
            let frame: Vec<_> = (0..count).map(|i| [i as u8, (i >> 8) as u8, 17]).collect();
            send_frame(&sender, address, &frame)?;
            let mut rgb = Vec::new();
            for chunk in frame.chunks(480) {
                let mut packet = [0; 1500];
                let n = receiver.recv(&mut packet)?;
                let end = rgb.len() + chunk.len() * 3;
                assert_eq!(
                    &packet[..4],
                    &[if end == count * 3 { 65 } else { 64 }, 0, 11, 1]
                );
                assert_eq!(packet[4..8], (rgb.len() as u32).to_be_bytes());
                assert_eq!(packet[8..10], ((n - 10) as u16).to_be_bytes());
                rgb.extend_from_slice(&packet[10..n]);
            }
            assert_eq!(rgb, frame.as_flattened());
        }
        Ok(())
    }

    #[test]
    fn matrix_wiring() {
        let mut w = Wled {
            ip: Ipv4Addr::LOCALHOST,
            count: 6,
            fps: 60,
            enabled: true,
            reverse: false,
            vertical: false,
            right: false,
            bottom: false,
            stop: StopMode::Restore,
        };
        let m = LedMatrix {
            columns: 3,
            rows: 2,
            serpentine: true,
            tilt: 0.,
        };
        let order = |w| std::array::from_fn::<_, 6, _>(|i| index(w, Some(m), i));
        assert_eq!(order(w), [0, 1, 2, 3, 4, 5]);
        w.vertical = true;
        assert_eq!(order(w), [0, 5, 4, 1, 2, 3]);
        w.right = true;
        w.bottom = true;
        assert_eq!(order(w), [3, 2, 1, 4, 5, 0]);
        w.reverse = true;
        assert_eq!(order(w), [0, 5, 4, 1, 2, 3]);
        assert_eq!(index(w, None, 0), 5);
    }
}
