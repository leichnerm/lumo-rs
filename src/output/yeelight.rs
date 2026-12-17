use std::{
    collections::{BTreeMap, HashMap},
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use anyhow::{Result, ensure};
use serde::Serialize;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream, UdpSocket},
    sync::watch,
    task::JoinHandle,
    time::{Instant, sleep, timeout, timeout_at},
};

use super::{LightOutput, Provider, Settings};
use crate::config::DeviceTarget;

const PORT: u16 = 55443;
const SEARCH: &[u8] = b"M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1982\r\nMAN: \"ssdp:discover\"\r\nST: wifi_bulb\r\n\r\n";

pub async fn discover() -> io::Result<BTreeMap<Ipv4Addr, String>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    socket.send_to(SEARCH, ("239.255.255.250", 1982)).await?;
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut lamps = BTreeMap::new();
    let mut buf = [0; 4096];
    while Instant::now() < deadline
        && let Ok(packet) = timeout_at(deadline, socket.recv_from(&mut buf)).await
    {
        let (size, peer) = packet?;
        if let SocketAddr::V4(peer) = peer
            && let Some(model) = compatible_model(&buf[..size], *peer.ip())
        {
            lamps.insert(*peer.ip(), model.to_owned());
        }
    }
    Ok(lamps)
}

fn compatible_model(packet: &[u8], ip: Ipv4Addr) -> Option<&str> {
    let response = str::from_utf8(packet).ok()?;
    if !ip.is_private() || response.lines().next()? != "HTTP/1.1 200 OK" {
        return None;
    }
    let header = |key: &str| {
        response
            .lines()
            .filter_map(|s| s.split_once(':'))
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.trim())
    };
    let support = header("support")?;
    if header("location")? != format!("yeelight://{ip}:{PORT}")
        || !["set_music", "set_scene", "set_power", "set_rgb"]
            .iter()
            .all(|method| support.split_whitespace().any(|s| s == *method))
    {
        return None;
    }
    Some(header("model").unwrap_or("Yeelight"))
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Connecting,
    Streaming,
    Retrying,
}

type Connections = HashMap<Ipv4Addr, Status>;

pub struct Yeelight {
    settings: watch::Receiver<Arc<Settings>>,
    lamps: HashMap<Ipv4Addr, Lamp>,
    connections: watch::Sender<Connections>,
}

impl Yeelight {
    pub fn new(settings: watch::Receiver<Arc<Settings>>) -> (Self, watch::Receiver<Connections>) {
        let (connections, rx) = watch::channel(HashMap::new());
        (
            Self {
                settings,
                lamps: HashMap::new(),
                connections,
            },
            rx,
        )
    }
}

impl Provider for Yeelight {
    fn name(&self) -> &'static str {
        "yeelight"
    }

    fn interval(&self) -> Duration {
        Duration::from_millis(20)
    }

    fn send(&mut self, lights: &[LightOutput]) -> Result<()> {
        let settings = self.settings.borrow_and_update().clone();
        for device in &settings.devices {
            let DeviceTarget::Yeelight { ip } = device.target else {
                continue;
            };
            let Some(id) = &device.light else { continue };
            let color = lights
                .iter()
                .find(|l| &l.id == id)
                .map(|l| Color::new(l, device.brightness))
                .unwrap_or_default();
            let lamp = self
                .lamps
                .entry(ip)
                .or_insert_with(|| Lamp::start(ip, color));
            lamp.color.send_if_modified(|old| {
                let changed = *old != color;
                *old = color;
                changed
            });
        }
        self.lamps.retain(|ip, _| {
            settings
                .devices
                .iter()
                .any(|d| d.light.is_some() && d.target == DeviceTarget::Yeelight { ip: *ip })
        });
        self.connections.send_if_modified(|states| {
            let before = states.len();
            states.retain(|ip, _| self.lamps.contains_key(ip));
            let mut changed = states.len() != before;
            for (&ip, lamp) in &self.lamps {
                let status = *lamp.status.borrow();
                changed |= states.insert(ip, status) != Some(status);
            }
            changed
        });
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        if !self.lamps.is_empty() {
            self.lamps.clear();
            self.connections.send_replace(HashMap::new());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Color {
    rgb: u32,
    brightness: u8,
}

impl Color {
    fn new(light: &LightOutput, gain: f32) -> Self {
        let [r, g, b] = light.rgb.map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
        Self {
            rgb: u32::from_be_bytes([0, r, g, b]),
            brightness: (light.brightness * gain * 100.).round().clamp(0., 100.) as u8,
        }
    }

    fn command(self, id: u32) -> String {
        if self.rgb == 0 || self.brightness == 0 {
            format!(
                "{{\"id\":{id},\"method\":\"set_power\",\"params\":[\"off\",\"sudden\",0]}}\r\n"
            )
        } else {
            format!(
                "{{\"id\":{id},\"method\":\"set_scene\",\"params\":[\"color\",{},{}]}}\r\n",
                self.rgb, self.brightness
            )
        }
    }
}

// One latest value per lamp keeps a slow handshake out of every other output's path.
struct Lamp {
    color: watch::Sender<Color>,
    status: watch::Receiver<Status>,
    worker: JoinHandle<()>,
}

impl Drop for Lamp {
    fn drop(&mut self) {
        // Closing the reverse TCP connection exits Music Mode.
        self.worker.abort();
    }
}

impl Lamp {
    fn start(ip: Ipv4Addr, initial: Color) -> Self {
        let (color, mut rx) = watch::channel(initial);
        let (tx, status) = watch::channel(Status::Connecting);
        let worker = tokio::spawn(async move {
            loop {
                tx.send_replace(Status::Connecting);
                if let Err(error) = stream((ip, PORT), &mut rx, &tx).await {
                    tracing::warn!(%ip, %error, "Yeelight disconnected, retrying in five seconds");
                }
                tx.send_replace(Status::Retrying);
                sleep(Duration::from_secs(5)).await;
            }
        });
        Self {
            color,
            status,
            worker,
        }
    }
}

async fn connect(address: (Ipv4Addr, u16)) -> Result<TcpStream> {
    let mut control = TcpStream::connect(address).await?;
    let listener = TcpListener::bind((control.local_addr()?.ip(), 0)).await?;
    let local = listener.local_addr()?;
    let request = format!(
        "{{\"id\":1,\"method\":\"set_music\",\"params\":[1,\"{}\",{}]}}\r\n",
        local.ip(),
        local.port()
    );
    control.write_all(request.as_bytes()).await?;
    // Consume the reply before closing the control socket. Property notifications
    // can arrive before the reply to set_music.
    let mut replies = BufReader::new(control.take(8192)).lines();
    loop {
        let line = replies
            .next_line()
            .await?
            .ok_or_else(|| anyhow::anyhow!("missing set_music reply"))?;
        let reply: serde_json::Value = serde_json::from_str(&line)?;
        if reply["id"] == 1 {
            ensure!(reply["result"][0] == "ok", "lamp rejected Music Mode");
            break;
        }
    }
    loop {
        let (socket, peer) = listener.accept().await?;
        if peer.ip() == address.0 {
            socket.set_nodelay(true)?;
            return Ok(socket);
        }
    }
}

async fn stream(
    address: (Ipv4Addr, u16),
    rx: &mut watch::Receiver<Color>,
    status: &watch::Sender<Status>,
) -> Result<()> {
    let mut socket = timeout(Duration::from_secs(3), connect(address)).await??;
    let mut id = 1u32;
    let mut buf = [0; 1024];
    loop {
        let command = rx.borrow_and_update().command(id);
        timeout(
            Duration::from_millis(500),
            socket.write_all(command.as_bytes()),
        )
        .await??;
        if id == 1 {
            status.send_replace(Status::Streaming);
        }
        id = id.wrapping_add(1);
        loop {
            tokio::select! {
                changed = rx.changed() => { changed?; break; }
                n = socket.read(&mut buf) => ensure!(n? != 0, "music socket closed"),
                _ = sleep(Duration::from_secs(5)) => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn discovery_checks_capabilities_and_source() {
        let reply = "HTTP/1.1 200 OK\r\nLocation: yeelight://192.168.1.12:55443\r\nmodel: color4\r\nSUPPORT: set_rgb set_power set_scene set_music\r\n";
        let ip = Ipv4Addr::new(192, 168, 1, 12);
        assert_eq!(compatible_model(reply.as_bytes(), ip), Some("color4"));
        assert_eq!(
            compatible_model(reply.replace("set_music", "set_music_extra").as_bytes(), ip),
            None
        );
        assert_eq!(
            compatible_model(reply.as_bytes(), Ipv4Addr::new(192, 168, 1, 11)),
            None
        );
    }

    #[test]
    fn targets_must_be_private_and_unique() {
        let device = |id: &str, ip: &str| json!({"id":id, "name":id, "target":{"provider":"yeelight","ip":ip}});
        let settings = Settings::default();
        let lamp = device("a", "10.0.0.4");
        assert!(settings.apply(json!({"devices":[lamp]})).is_ok());
        assert!(
            settings
                .apply(json!({"devices":[lamp,device("b","10.0.0.4")]}))
                .is_err()
        );
        for ip in ["127.0.0.1", "8.8.8.8", "localhost"] {
            assert!(settings.apply(json!({"devices":[device("a",ip)]})).is_err());
        }
    }

    async fn command(reader: &mut BufReader<TcpStream>) -> Result<Value> {
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        assert!(line.ends_with("\r\n"));
        Ok(serde_json::from_str(&line)?)
    }

    #[tokio::test]
    async fn music_mode_streams_latest_color_black_and_recovery() -> Result<()> {
        timeout(Duration::from_secs(4), async {
            let ip = Ipv4Addr::LOCALHOST;
            let listener = TcpListener::bind((ip, 0)).await?;
            let address = (ip, listener.local_addr()?.port());
            let (tx, mut rx) = watch::channel(Color::default());
            let (status, state) = watch::channel(Status::Connecting);
            let worker = tokio::spawn(async move { stream(address, &mut rx, &status).await });
            let mut control = BufReader::new(listener.accept().await?.0);
            let req = command(&mut control).await?;
            assert_eq!(req["method"], "set_music");
            assert_eq!(req["params"][0], 1);
            assert_eq!(req["params"][1], "127.0.0.1");
            let port = req["params"][2].as_u64().unwrap() as u16;
            control
                .get_mut()
                .write_all(
                    b"{\"method\":\"props\",\"params\":{}}\r\n{\"id\":1,\"result\":[\"ok\"]}\r\n",
                )
                .await?;
            let color = Color::new(&LightOutput::fixture("left", [1., 0.5, 0.], 0.5), 0.6);
            tx.send_replace(color);
            let mut music = BufReader::new(TcpStream::connect((ip, port)).await?);
            let first = command(&mut music).await?;
            assert_eq!(
                first,
                json!({"id":1,"method":"set_scene","params":["color",0xff8000,30]})
            );
            assert!(*state.borrow() == Status::Streaming);
            tx.send_replace(Color::default());
            assert_eq!(
                command(&mut music).await?["params"],
                json!(["off", "sudden", 0])
            );
            tx.send_replace(color);
            assert_eq!(command(&mut music).await?["params"], first["params"]);
            drop(music);
            assert!(worker.await?.is_err());
            Ok(())
        })
        .await?
    }
}
