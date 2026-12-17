use anyhow::{Context, Result, ensure};
use curl::easy::{Easy, List};
use openssl::ssl::{Ssl, SslContext, SslMethod, SslStream, SslVersion};
use serde::Deserialize;
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, UdpSocket},
    time::Duration,
};

pub(crate) mod setup;
use super::{LightOutput, Provider, Settings};

#[derive(Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    bridge: Ipv4Addr,
    pin: String,
    username: String,
    clientkey: String,
    area: String,
    channels: Vec<Channel>,
}

#[derive(Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Channel {
    id: u8,
    light: String,
    #[serde(skip, default = "crate::config::full_brightness")]
    brightness: f32,
}

pub(super) struct Hue {
    config: Config,
    context: SslContext,
    active: bool,
    stream: Option<SslStream<Datagram>>,
    sequence: u8,
}

impl Hue {
    pub(super) fn new(config: Config, settings: &Settings) -> Result<Self> {
        for c in &config.channels {
            ensure!(
                settings.room.lights.iter().any(|l| l.id == c.light),
                "unknown room light for Hue channel {}",
                c.id
            );
        }
        Self::from_config(config)
    }

    fn from_config(mut config: Config) -> Result<Self> {
        ensure!(
            config.area.len() == 36
                && config.area.bytes().enumerate().all(|(i, b)| {
                    if matches!(i, 8 | 13 | 18 | 23) {
                        b == b'-'
                    } else {
                        b.is_ascii_hexdigit()
                    }
                }),
            "expected Hue entertainment area UUID"
        );
        ensure!(
            config.pin.starts_with("sha256//")
                && config.pin.len() == 52
                && openssl::base64::decode_block(&config.pin[8..]).is_ok_and(|b| b.len() == 32),
            "expected Hue bridge SHA256 public key pin"
        );
        ensure!(
            !config.username.is_empty()
                && config.username.len() < 128
                && config
                    .username
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "invalid Hue username"
        );
        ensure!(
            (1..=20).contains(&config.channels.len()),
            "expected 1 to 20 Hue channels"
        );
        for (i, c) in config.channels.iter().enumerate() {
            ensure!(
                !config.channels[..i].iter().any(|other| other.id == c.id),
                "duplicate Hue channel {}",
                c.id
            );
        }
        let hex = std::mem::take(&mut config.clientkey);
        ensure!(
            hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "expected 16-byte hexadecimal Hue clientkey"
        );
        let mut key = [0; 16];
        for (i, b) in key.iter_mut().enumerate() {
            *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)?;
        }
        let identity = config.username.clone();
        let mut context = SslContext::builder(SslMethod::dtls_client())?;
        context.set_min_proto_version(Some(SslVersion::DTLS1_2))?;
        context.set_max_proto_version(Some(SslVersion::DTLS1_2))?;
        context.set_cipher_list("PSK-AES128-GCM-SHA256")?;
        context.set_psk_client_callback(move |_, _, id, psk| {
            if id.len() <= identity.len() || psk.len() < key.len() {
                return Ok(0);
            }
            id[..identity.len()].copy_from_slice(identity.as_bytes());
            id[identity.len()] = 0;
            psk[..key.len()].copy_from_slice(&key);
            Ok(key.len())
        });
        Ok(Self {
            config,
            context: context.build(),
            active: false,
            stream: None,
            sequence: 0,
        })
    }

    fn action(&self, action: &str) -> Result<()> {
        let c = &self.config;
        let json = request(
            c,
            "PUT",
            &format!("/clip/v2/resource/entertainment_configuration/{}", c.area),
            Some(serde_json::json!({"action":action})),
        )?;
        ensure!(
            json["errors"].as_array().is_some_and(Vec::is_empty)
                && json["data"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item["rid"] == c.area)),
            "bridge rejected Hue {action}"
        );
        Ok(())
    }

    fn connect(&self, port: u16) -> Result<SslStream<Datagram>> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.connect((self.config.bridge, port))?;
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;
        socket.set_write_timeout(Some(Duration::from_millis(250)))?;
        let mut ssl = Ssl::new(&self.context)?;
        ssl.set_mtu(1200)?;
        let mut stream = SslStream::new(ssl, Datagram(socket))?;
        stream.connect().context("Hue DTLS handshake failed")?;
        Ok(stream)
    }
}

impl Provider for Hue {
    fn name(&self) -> &'static str {
        "Philips Hue"
    }
    fn interval(&self) -> Duration {
        Duration::from_millis(20)
    }
    fn send(&mut self, lights: &[LightOutput]) -> Result<()> {
        let Some(stream) = self.stream.as_mut() else {
            self.action("start")?;
            self.active = true;
            self.stream = Some(self.connect(2100)?);
            tracing::info!("Hue Entertainment connected");
            return Ok(());
        };
        let packet = encode(&self.config, self.sequence, lights);
        ensure!(stream.write(&packet)? == packet.len(), "short Hue datagram");
        self.sequence = self.sequence.wrapping_add(1);
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        self.stream = None;
        if std::mem::take(&mut self.active) {
            self.action("stop")?;
        }
        Ok(())
    }
}

fn encode(config: &Config, sequence: u8, lights: &[LightOutput]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(52 + 7 * config.channels.len());
    packet.extend_from_slice(b"HueStream");
    packet.extend_from_slice(&[2, 0, sequence, 0, 0, 0, 0]);
    packet.extend_from_slice(config.area.as_bytes());
    for c in &config.channels {
        packet.push(c.id);
        let rgb = lights
            .iter()
            .find(|l| l.id == c.light)
            .map_or([0.; 3], |l| l.rgb.map(|v| v * l.brightness * c.brightness));
        for v in rgb {
            packet.extend_from_slice(&((v.clamp(0., 1.) * 65535.).round() as u16).to_be_bytes());
        }
    }
    packet
}

struct Datagram(UdpSocket);
impl Read for Datagram {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.recv(buf)
    }
}
impl Write for Datagram {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.send(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn request(
    c: &Config,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> Result<serde_json::Value> {
    let mut http = Easy::new();
    http.url(&format!("https://{}{path}", c.bridge))?;
    http.proxy("")?;
    http.timeout(Duration::from_secs(3))?;
    // The bridge uses a private certificate. Authenticate its pinned SPKI.
    http.ssl_verify_peer(false)?;
    http.ssl_verify_host(false)?;
    http.pinned_public_key(&c.pin)?;
    let mut headers = List::new();
    headers.append("Content-Type: application/json")?;
    if !c.username.is_empty() {
        headers.append(&format!("hue-application-key: {}", c.username))?;
    }
    http.http_headers(headers)?;
    if let Some(body) = body {
        http.post_fields_copy(&serde_json::to_vec(&body)?)?;
    }
    http.custom_request(method)?;
    let mut body = Vec::new();
    {
        let mut transfer = http.transfer();
        transfer.write_function(|data| {
            if body.len() + data.len() > 65536 {
                return Ok(0);
            }
            body.extend_from_slice(data);
            Ok(data.len())
        })?;
        transfer.perform().context("Hue HTTPS request failed")?;
    }
    let status = http.response_code()?;
    ensure!(status == 200, "Hue returned HTTP {status}");
    Ok(serde_json::from_slice(&body)?)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        serde_json::from_value(serde_json::json!({
            "bridge":"127.0.0.1",
            "pin":format!("sha256//{}",openssl::base64::encode_block(&[0;32])),
            "username":"demo",
            "clientkey":"ab".repeat(16),
            "area":"11111111-2222-3333-4444-555555555555",
            "channels":[{"id":7,"light":"left"},{"id":3,"light":"right"}]
        }))
        .unwrap()
    }

    #[test]
    fn rejects_bad_bindings_and_keys() {
        let mut c = config();
        c.channels[1].id = 7;
        assert!(Hue::new(c, &Settings::default()).is_err());
        let mut c = config();
        c.channels[1].light.clear();
        assert!(Hue::new(c, &Settings::default()).is_err());
        let mut c = config();
        c.clientkey.clear();
        assert!(Hue::new(c, &Settings::default()).is_err());
    }

    #[test]
    fn sends_v2_rgb_over_local_dtls() -> Result<()> {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = socket.local_addr()?.port();
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;
        let server = std::thread::spawn(move || -> Result<Vec<u8>> {
            let mut context = SslContext::builder(SslMethod::dtls_server())?;
            context.set_cipher_list("PSK-AES128-GCM-SHA256")?;
            context.set_psk_server_callback(|_, id, key| {
                assert_eq!(id, Some(b"demo".as_slice()));
                key[..16].fill(0xab);
                Ok(16)
            });
            let mut ssl = Ssl::new(&context.build())?;
            ssl.set_mtu(1200)?;
            let (_, peer) = socket.peek_from(&mut [0; 1500])?;
            socket.connect(peer)?;
            let mut stream = SslStream::new(ssl, Datagram(socket))?;
            stream.accept()?;
            let mut buf = vec![0; 1500];
            let n = stream.read(&mut buf)?;
            buf.truncate(n);
            Ok(buf)
        });
        let mut hue = Hue::new(config(), &Settings::default())?;
        hue.stream = Some(hue.connect(port)?);
        hue.sequence = 255;
        hue.send(&[LightOutput::fixture("left", [1., 0.5, 0.], 0.5)])?;
        assert_eq!(hue.sequence, 0);
        let packet = server.join().unwrap()?;
        assert_eq!(&packet[..16], b"HueStream\x02\x00\xff\0\0\0\0");
        assert_eq!(&packet[16..52], hue.config.area.as_bytes());
        assert_eq!(
            &packet[52..],
            &[7, 128, 0, 64, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0]
        );
        Ok(())
    }
}
