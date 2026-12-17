use super::*;
use crate::config::{self, DeviceTarget, OutputDevice};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use openssl::ssl::{SslConnector, SslVerifyMode};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::{collections::BTreeSet, net::TcpStream, path::PathBuf, time::Instant};
use tokio::sync::watch;

#[derive(Deserialize, Serialize, Clone)]
struct Area {
    id: String,
    name: String,
    channels: Vec<u8>,
}

#[derive(Deserialize, Serialize, Clone)]
struct Saved {
    config: Config,
    areas: Vec<Area>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub(crate) enum Command {
    Status,
    Discover,
    Refresh { bridge: Ipv4Addr },
    Pair { bridge: Ipv4Addr },
    Save { bridge: Ipv4Addr, area: String },
    Forget,
}

pub(crate) struct Setup {
    path: PathBuf,
    saved: Option<Saved>,
    pending: Option<Saved>,
    output: watch::Sender<Option<Config>>,
    external: bool,
}

impl Setup {
    pub(crate) fn new(path: PathBuf, external: bool) -> Result<Self> {
        let saved: Option<Saved> = if !external && path.try_exists()? {
            Some(
                serde_json::from_slice(&std::fs::read(&path)?)
                    .map_err(|_| anyhow::anyhow!("invalid saved Hue configuration"))?,
            )
        } else {
            None
        };
        let output = watch::Sender::new(saved.as_ref().map(|s| s.config.clone()));
        Ok(Self {
            path,
            saved,
            pending: None,
            output,
            external,
        })
    }

    pub(crate) fn provider(
        &self,
        settings: watch::Receiver<Arc<Settings>>,
    ) -> Option<Box<dyn Provider>> {
        (!self.external).then(|| {
            Box::new(Managed {
                rx: self.output.subscribe(),
                settings,
                current: None,
            }) as Box<dyn Provider>
        })
    }

    // Write the inventory first. Repeating this after an interrupted migration is safe.
    pub(crate) fn migrate(
        &mut self,
        path: &std::path::Path,
        settings: &mut Settings,
    ) -> Result<()> {
        let Some(mut saved) = self.saved.clone() else {
            return Ok(());
        };
        if saved.config.channels.iter().all(|c| c.light.is_empty()) {
            return Ok(());
        }
        for c in &mut saved.config.channels {
            let target = DeviceTarget::Hue {
                area: saved.config.area.clone(),
                channel: c.id,
            };
            if !settings.devices.iter().any(|d| d.target == target) {
                let mut id = format!("hue-{}", c.id);
                while settings.devices.iter().any(|d| d.id == id) {
                    id.push('_');
                }
                settings.devices.push(OutputDevice {
                    brightness: 1.,
                    id,
                    name: format!("Hue {}", c.id),
                    target,
                    light: settings
                        .room
                        .lights
                        .iter()
                        .find(|l| l.id == c.light)
                        .map(|l| l.id.clone()),
                });
            }
            c.light.clear();
        }
        settings.validate()?;
        config::save(path, settings)?;
        self.persist(&saved)?;
        self.output.send_replace(Some(saved.config.clone()));
        self.saved = Some(saved);
        Ok(())
    }

    pub(crate) fn execute(&mut self, cmd: Command) -> Result<Value> {
        if self.external {
            return Ok(json!({"external":true}));
        }
        match cmd {
            Command::Status => {
                if let Some(s) = &self.pending {
                    return Ok(view(s, false));
                }
            }
            Command::Discover => {
                return Ok(
                    json!({"bridges":discover().context("Local discovery failed. Enter the bridge IP address.")?}),
                );
            }
            Command::Refresh { bridge } => {
                let s = self
                    .pending
                    .as_mut()
                    .or(self.saved.as_mut())
                    .filter(|s| s.config.bridge == bridge)
                    .context("Pair the bridge first.")?;
                s.areas = areas(&s.config)
                    .context("Could not read entertainment areas. Check the bridge.")?;
                return Ok(view(s, !s.config.area.is_empty()));
            }
            Command::Pair { bridge } => {
                ensure!(bridge.is_private(), "Enter a private IPv4 address.");
                let c = pair(bridge)?;
                self.pending = Some(Saved {
                    config: c,
                    areas: vec![],
                });
                let s = self.pending.as_mut().unwrap();
                s.areas = areas(&s.config)
                    .context("Could not read entertainment areas. Check the bridge.")?;
                return Ok(view(s, false));
            }
            Command::Save { bridge, area } => {
                let mut s = self
                    .pending
                    .as_ref()
                    .filter(|s| s.config.bridge == bridge)
                    .or_else(|| self.saved.as_ref().filter(|s| s.config.bridge == bridge))
                    .context("Pair the bridge first.")?
                    .clone();
                let a = s
                    .areas
                    .iter()
                    .find(|a| a.id == area)
                    .context("Select an available area.")?;
                s.config.area = area;
                s.config.channels = a
                    .channels
                    .iter()
                    .map(|&id| Channel {
                        brightness: 1.,
                        id,
                        light: String::new(),
                    })
                    .collect();
                Hue::from_config(s.config.clone()).context("Check your Hue area.")?;
                self.persist(&s).context("Could not save Hue settings.")?;
                self.output.send_replace(Some(s.config.clone()));
                self.saved = Some(s);
                self.pending = None;
            }
            Command::Forget => {
                if self
                    .path
                    .try_exists()
                    .context("Cannot access Hue settings.")?
                {
                    std::fs::remove_file(&self.path).context("Could not remove Hue settings.")?;
                }
                self.output.send_replace(None);
                self.saved = None;
                self.pending = None;
            }
        }
        Ok(self.saved.as_ref().map_or(json!({}), |s| view(s, true)))
    }

    fn persist(&self, s: &Saved) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
        serde_json::to_writer(&mut file, s)?;
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        Ok(())
    }
}

fn view(s: &Saved, saved: bool) -> Value {
    json!({"bridge":s.config.bridge,"areas":s.areas,"area":s.config.area,"saved":saved})
}

fn discover() -> Result<BTreeSet<Ipv4Addr>> {
    let daemon = ServiceDaemon::new()?;
    let events = daemon.browse("_hue._tcp.local.")?;
    let end = Instant::now() + Duration::from_secs(2);
    let mut found = BTreeSet::new();
    while Instant::now() < end {
        match events.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(ServiceEvent::ServiceResolved(info)) => found.extend(
                info.get_addresses_v4()
                    .into_iter()
                    .filter(|ip| ip.is_private()),
            ),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    daemon.shutdown()?;
    Ok(found)
}

fn pin(bridge: Ipv4Addr) -> Result<String> {
    let timeout = Duration::from_secs(3);
    let tcp = TcpStream::connect_timeout(&(bridge, 443).into(), timeout)?;
    tcp.set_read_timeout(Some(timeout))?;
    tcp.set_write_timeout(Some(timeout))?;
    let mut connector = SslConnector::builder(SslMethod::tls_client())?;
    connector.set_verify(SslVerifyMode::NONE);
    let tls = connector.build().connect(&bridge.to_string(), tcp)?;
    let cert = tls
        .ssl()
        .peer_certificate()
        .context("missing bridge certificate")?;
    let hash = openssl::sha::sha256(&cert.public_key()?.public_key_to_der()?);
    Ok(format!("sha256//{}", openssl::base64::encode_block(&hash)))
}

fn pair(bridge: Ipv4Addr) -> Result<Config> {
    let mut c = Config {
        bridge,
        pin: pin(bridge).context("Cannot reach this bridge. Check its address.")?,
        username: String::new(),
        clientkey: String::new(),
        area: String::new(),
        channels: vec![],
    };
    let res = request(
        &c,
        "POST",
        "/api",
        Some(json!({"devicetype":"lumo#local","generateclientkey":true})),
    )
    .context("Bridge pairing failed.")?;
    ensure!(
        res[0]["error"]["type"] != 101,
        "Press the link button on your Hue Bridge and try again."
    );
    let keys = &res[0]["success"];
    c.username = keys["username"]
        .as_str()
        .context("Bridge did not authorize Lumo.")?
        .into();
    ensure!(
        c.username
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "Invalid bridge response."
    );
    c.clientkey = keys["clientkey"]
        .as_str()
        .context("Missing entertainment key.")?
        .into();
    Ok(c)
}

fn areas(c: &Config) -> Result<Vec<Area>> {
    let data = request(
        c,
        "GET",
        "/clip/v2/resource/entertainment_configuration",
        None,
    )?;
    data["data"]
        .as_array()
        .context("missing areas")?
        .iter()
        .map(|a| {
            Ok(Area {
                id: a["id"].as_str().context("missing id")?.into(),
                name: a["metadata"]["name"]
                    .as_str()
                    .unwrap_or("Entertainment area")
                    .into(),
                channels: a["channels"]
                    .as_array()
                    .context("missing channels")?
                    .iter()
                    .map(|ch| {
                        Ok(u8::try_from(
                            ch["channel_id"].as_u64().context("missing channel")?,
                        )?)
                    })
                    .collect::<Result<_>>()?,
            })
        })
        .collect()
}

fn route(config: &mut Config, settings: &Settings) -> bool {
    for c in &mut config.channels {
        let device = settings.devices.iter().find(|d| {
            matches!(&d.target, DeviceTarget::Hue {area, channel} if *channel == c.id && *area == config.area)
        });
        c.light = device.and_then(|d| d.light.clone()).unwrap_or_default();
        c.brightness = device.map_or(1., |d| d.brightness);
    }
    config.channels.iter().any(|c| !c.light.is_empty())
}

struct Managed {
    rx: watch::Receiver<Option<Config>>,
    current: Option<Hue>,
    settings: watch::Receiver<Arc<Settings>>,
}

impl Provider for Managed {
    fn name(&self) -> &'static str {
        "Philips Hue"
    }
    fn interval(&self) -> Duration {
        if self.current.is_some() {
            Duration::from_millis(20)
        } else {
            Duration::from_millis(200)
        }
    }
    fn send(&mut self, lights: &[LightOutput]) -> Result<()> {
        let changed = self.rx.has_changed().unwrap_or(false);
        if changed || self.current.is_none() || self.settings.has_changed().unwrap_or(false) {
            let mut config = self.rx.borrow_and_update().clone();
            let Some(config) = config.as_mut() else {
                return self.stop();
            };
            if !route(config, &self.settings.borrow_and_update()) {
                return self.stop();
            }
            if !changed && let Some(hue) = self.current.as_mut() {
                hue.config.channels = std::mem::take(&mut config.channels);
            } else {
                self.stop()?;
                self.current = Some(Hue::from_config(config.clone())?);
            }
        }
        if let Some(hue) = &mut self.current {
            hue.send(lights)?
        }
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        if let Some(mut hue) = self.current.take() {
            hue.stop()?
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_updates_live_provider_and_keeps_keys_private() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.json.hue");
        let mut setup = Setup::new(path.clone(), false)?;
        let rx = setup.output.subscribe();
        let mut settings = Settings::default();
        let bridge = Ipv4Addr::new(192, 168, 1, 42);
        let area = "11111111-2222-3333-4444-555555555555".to_string();
        setup.pending = Some(Saved {
            config: Config {
                bridge,
                pin: format!("sha256//{}", openssl::base64::encode_block(&[0; 32])),
                username: "private-demo-key".into(),
                clientkey: "ab".repeat(16),
                area: String::new(),
                channels: vec![],
            },
            areas: vec![Area {
                id: area.clone(),
                name: "TV".into(),
                channels: vec![7],
            }],
        });
        let save = |area| Command::Save { bridge, area };
        assert!(setup.execute(save("unknown".into())).is_err());
        assert!(!path.exists());
        let response = setup.execute(save(area.clone()))?;
        assert_eq!(response["saved"], true);
        assert!(!response.to_string().contains("private-demo-key"));
        assert!(!response.to_string().contains(&"ab".repeat(16)));
        assert_eq!(rx.borrow().as_ref().unwrap().area, area);
        let mut restored = Setup::new(path.clone(), false)?;
        assert_eq!(restored.execute(Command::Status)?, response);
        let mut config = rx.borrow().clone().unwrap();
        assert!(!route(&mut config, &settings));
        restored.saved.as_mut().unwrap().config.channels[0].light = "left".into();
        restored.migrate(&dir.path().join("config.json"), &mut settings)?;
        assert!(route(&mut config, &settings));
        assert_eq!(config.channels[0].light, "left");
        settings.devices[0].light = Some("right".into());
        assert!(route(&mut config, &settings));
        assert_eq!(config.channels[0].light, "right");
        restored.execute(Command::Forget)?;
        assert!(!path.exists());
        assert!(restored.output.borrow().is_none());
        Ok(())
    }
}
