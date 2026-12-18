//! Local Matter over IP. Endpoint numbers are stable across restarts.
mod manager;
use crate::smart_home::{Command, Controls, State};
pub use manager::{Action, Manager, start};
use manager::{Options, Runtime};
#[cfg(target_os = "macos")]
use rs_matter::transport::network::mdns::astro::AstroMdns as Mdns;
#[cfg(not(target_os = "macos"))]
use rs_matter::transport::network::mdns::builtin::BuiltinMdns as Mdns;
use rs_matter::{
    BasicCommData, DevCommData,
    basic_info::BasicInfoConfig,
    clusters,
    crypto::{Crypto, default_crypto},
    devices,
    dm::{
        clusters::{
            decl::{level_control as level, on_off as power},
            desc::{self, ClusterHandler as _},
            groups::{self, ClusterHandler as _},
        },
        devices::{
            DEV_TYPE_DIMMABLE_LIGHT,
            test::{DAC_PRIVKEY, TEST_DEV_ATT, TEST_DEV_DET},
        },
        networks::{SysNetifs, eth::EthNetwork},
        *,
    },
    error::{Error, ErrorCode},
    pairing::{
        DiscoveryCapabilities, Spake2pVerifierPassword, Spake2pVerifierPasswordRef,
        qr::{CommFlowType, Qr, QrPayload, no_optional_data},
    },
    persist::DirKvBlobStore,
    root_endpoint,
    stack::{MatterStack, eth::PreexistingEthernet, net::std::StdNetStack},
    with,
};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    thread,
};
use tokio::sync::watch;

const POWER: Cluster<'static> = power::FULL_CLUSTER
    .with_attrs(with!(required; power::AttributeId::OnOff))
    .with_cmds(with!(
        power::CommandId::On | power::CommandId::Off | power::CommandId::Toggle
    ));
const LEVEL: Cluster<'static> = level::FULL_CLUSTER
    .with_features(level::Feature::LIGHTING.bits() | level::Feature::ON_OFF.bits())
    .with_attrs(with!(required; level::AttributeId::CurrentLevel | level::AttributeId::MinLevel | level::AttributeId::MaxLevel | level::AttributeId::RemainingTime | level::AttributeId::Options | level::AttributeId::OnLevel))
    .with_cmds(with!(level::CommandId::MoveToLevel | level::CommandId::MoveToLevelWithOnOff | level::CommandId::Stop | level::CommandId::StopWithOnOff));
const fn endpoint(id: u16) -> Endpoint<'static> {
    Endpoint::new(
        id,
        devices!(DEV_TYPE_DIMMABLE_LIGHT),
        clusters!(
            desc::DescHandler::CLUSTER,
            groups::GroupsHandler::CLUSTER,
            POWER,
            LEVEL
        ),
    )
}
fn endpoints(options: Options) -> Vec<Endpoint<'static>> {
    const ROOT: Endpoint<'static> = root_endpoint!(eth);
    let mut list = vec![ROOT, endpoint(1)];
    if options.dynamics {
        list.push(endpoint(2));
    }
    if options.immersion {
        list.push(endpoint(3));
    }
    list
}

fn value(s: State, id: u16) -> f64 {
    match id {
        1 => s.brightness,
        2 => s.dynamics,
        _ => s.immersion,
    }
}
fn on(s: State, id: u16) -> bool {
    if id == 1 {
        s.processing
    } else {
        value(s, id) > 0.
    }
}
fn scaled(v: f64) -> u8 {
    (v * 254.).round().max(1.) as u8
}

struct Lights<C> {
    controls: C,
    state: watch::Receiver<State>,
    last: [Cell<f64>; 3],
    version: Dataver,
}

impl<C: Controls> Lights<C> {
    fn remember(&self, s: State) {
        for id in 1..=3 {
            let v = value(s, id);
            if v > 0. {
                self.last[id as usize - 1].set(v);
            }
        }
    }
    async fn set(&self, id: u16, v: f64) -> Result<(), Error> {
        let cmd = match id {
            1 => Command::Brightness(v),
            2 => Command::Dynamics(v),
            3 => Command::Immersion(v),
            _ => return Err(ErrorCode::Invalid.into()),
        };
        let s = self
            .controls
            .apply(cmd)
            .await
            .map_err(|_| ErrorCode::Failure)?;
        self.remember(s);
        Ok(())
    }
    async fn switch(&self, id: u16, enabled: bool) -> Result<(), Error> {
        let s = *self.state.borrow();
        self.remember(s);
        if on(s, id) == enabled {
            return Ok(());
        }
        if id == 1 {
            self.controls
                .apply(Command::Processing(enabled))
                .await
                .map_err(|_| ErrorCode::Failure)?;
            Ok(())
        } else {
            self.set(
                id,
                if enabled {
                    self.last[id as usize - 1].get()
                } else {
                    0.
                },
            )
            .await
        }
    }
}

impl<C: Controls> AsyncHandler for Lights<C> {
    fn bump_dataver(&self, _: impl MatchContext) {
        self.version.changed();
    }
    async fn read(&self, ctx: impl ReadContext, reply: impl ReadReply) -> Result<(), Error> {
        let Some(w) = reply.with_dataver(self.version.get())? else {
            return Ok(());
        };
        let a = ctx.attr();
        if a.is_system() {
            return a.cluster(ctx.metadata(), |c| c.read(a, w));
        }
        let s = *self.state.borrow();
        let id = a.endpoint_id;
        if a.cluster_id == POWER.id {
            return w.set(on(s, id));
        }
        match a.attr_id {
            0 => w.set(scaled(value(s, id))),
            1 => w.set(0u16),
            2 => w.set(1u8),
            3 => w.set(254u8),
            15 => w.set(1u8),
            17 => w.set(scaled(self.last[id as usize - 1].get())),
            _ => Err(ErrorCode::AttributeNotFound.into()),
        }
    }
    async fn invoke(&self, ctx: impl InvokeContext, _: impl InvokeReply) -> Result<(), Error> {
        let cmd = ctx.cmd();
        let id = cmd.endpoint_id;
        match (cmd.cluster_id, cmd.cmd_id) {
            (c, 0..=2) if c == POWER.id => {
                let enabled = match cmd.cmd_id {
                    0 => false,
                    1 => true,
                    _ => !on(*self.state.borrow(), id),
                };
                self.switch(id, enabled).await
            }
            (c, 0 | 4) if c == LEVEL.id => {
                let level: u8 = ctx.data().read(0)?;
                if level == 255 {
                    return Err(ErrorCode::Invalid.into());
                }
                let with_power = cmd.cmd_id == 4;
                if with_power && level == 0 {
                    return self.switch(id, false).await;
                }
                self.set(id, f64::from(level) / 254.).await?;
                if with_power && id == 1 {
                    self.switch(id, true).await?
                }
                Ok(())
            }
            (c, 3 | 7) if c == LEVEL.id => Ok(()),
            _ => Err(ErrorCode::CommandNotFound.into()),
        }
    }
    async fn run(&self, ctx: impl HandlerContext) -> Result<(), Error> {
        let mut rx = self.state.clone();
        let mut old = *rx.borrow_and_update();
        self.remember(old);
        while rx.changed().await.is_ok() {
            let s = *rx.borrow_and_update();
            self.remember(s);
            self.version.changed();
            for id in 1..=3 {
                if on(old, id) != on(s, id) {
                    ctx.notify_cluster_changed(id, POWER.id);
                }
                if value(old, id) != value(s, id) {
                    ctx.notify_cluster_changed(id, LEVEL.id);
                }
            }
            old = s;
        }
        Ok(())
    }
}

fn commissioning_data() -> BasicCommData {
    loop {
        let pin = rand::random_range(1u32..=99_999_998);
        if pin.is_multiple_of(11_111_111) || matches!(pin, 12345678 | 87654321) {
            continue;
        }
        return BasicCommData {
            password: Spake2pVerifierPassword::new_from_ref(Spake2pVerifierPasswordRef::new(
                &pin.to_le_bytes(),
            )),
            discriminator: rand::random_range(0..4096),
        };
    }
}

fn pairing_text(data: &BasicCommData) -> Result<String, Error> {
    let payload = QrPayload::new(
        DiscoveryCapabilities::IP,
        CommFlowType::Standard,
        data.clone(),
        TEST_DEV_DET.vid,
        TEST_DEV_DET.pid,
        "",
        no_optional_data,
    );
    let mut buf = [0; 512];
    let (text, _) = payload.as_str(&mut buf)?;
    Ok(text.to_owned())
}

fn pairing_page(data: BasicCommData) -> Result<String, Error> {
    let text = pairing_text(&data)?;
    let mut modules = [0; 4096];
    let qr = Qr::compute(&text, &mut [0; 4096], &mut modules)?;
    let size = qr.size() as i32;
    let mut page = format!(
        r#"<!doctype html><meta charset="utf-8"><title>Lumo Matter</title><body style="text-align:center;font:20px system-ui"><h2>Pair Lumo Ambilight</h2><svg width="320" viewBox="-4 -4 {0} {0}" shape-rendering="crispEdges" style="background:white">"#,
        size + 8
    );
    for y in 0..size {
        for x in 0..size {
            if qr.get_module(x, y) {
                page.push_str(&format!(r#"<rect x="{x}" y="{y}" width="1" height="1"/>"#));
            }
        }
    }
    page.push_str(&format!(
        "</svg><p>{}</p><p>Pair within 5 minutes of startup.</p>",
        data.compute_pretty_pairing_code()
    ));
    Ok(page)
}

async fn run(
    dir: &Path,
    pair: bool,
    controls: impl Controls,
    options: Options,
    data: BasicCommData,
    status: &watch::Sender<(Options, Runtime)>,
) -> anyhow::Result<()> {
    let endpoints = endpoints(options);
    let node = Node {
        endpoints: &endpoints,
    };
    let serial_path = dir.join("serial");
    if !serial_path.exists() {
        fs::write(&serial_path, format!("{:016X}", rand::random::<u64>()))?;
    }
    let serial = fs::read_to_string(serial_path)?;
    let info = BasicInfoConfig {
        serial_no: &serial,
        device_name: "Lumo Ambilight",
        product_name: "Lumo Ambilight",
        vendor_name: "Lumo",
        ..TEST_DEV_DET
    };
    let stack = MatterStack::<65536, EthNetwork>::new(
        &info,
        DevCommData::Passcode(data.clone()),
        &TEST_DEV_ATT,
    );
    let matter = stack.matter();
    let crypto = default_crypto(rand::rng(), DAC_PRIVKEY);
    let mut rng = crypto.rand()?;
    let kv = stack.kv(DirKvBlobStore::new(dir.join("store")));
    matter.startup(&kv)?;
    let page = dir.join("pair.html");
    if page.exists() {
        fs::remove_file(&page)?;
    }
    let mut pairing_file = None;
    if pair && !matter.has_fabrics() {
        let html = pairing_page(data)?;
        matter.open_basic_comm_window(300, &crypto, &())?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        std::io::Write::write_all(&mut file, html.as_bytes())?;
        file.persist(&page)?;
        pairing_file = Some(tempfile::TempPath::try_from_path(&page)?);
        tracing::info!(path=%page.display(),"Open the local Matter pairing page within five minutes");
    }
    let lights = Lights {
        state: controls.subscribe(),
        controls,
        last: [const { Cell::new(1.) }; 3],
        version: Dataver::new_rand(&mut rng),
    };
    let handler = EmptyHandler
        .chain(
            |e, _| e == 0,
            Async(MatterStack::<0, EthNetwork>::root_handler(matter, &(), rng)),
        )
        .chain(
            |e, c| e != 0 && c == desc::DescHandler::CLUSTER.id,
            Async(desc::DescHandler::new(Dataver::new_rand(&mut rng)).adapt()),
        )
        .chain(
            |e, c| e != 0 && c == groups::GroupsHandler::CLUSTER.id,
            Async(groups::GroupsHandler::new(Dataver::new_rand(&mut rng), matter).adapt()),
        )
        .chain(|e, c| e != 0 && (c == POWER.id || c == LEVEL.id), lights);
    let net = PreexistingEthernet::new(StdNetStack::new(), SysNetifs, &(), Mdns::new());
    let started = std::time::Instant::now();
    let window = rand::random::<u32>();
    let monitor = async {
        loop {
            let open = matter.comm_window_state().is_open();
            if !open {
                drop(pairing_file.take());
            }
            let remaining = if pairing_file.is_some() {
                300u64.saturating_sub(started.elapsed().as_secs())
            } else {
                0
            };
            let fabrics = matter.with_state(|s| {
                s.fabrics
                    .iter()
                    .map(|f| {
                        let label = f.label();
                        if label.is_empty() {
                            format!("Fabric {} · Vendor {:04X}", f.fab_idx(), f.vendor_id())
                        } else {
                            label.to_owned()
                        }
                    })
                    .collect()
            });
            status.send_replace((
                options,
                Runtime {
                    running: true,
                    remaining,
                    window: (remaining > 0).then_some(window),
                    fabrics,
                    failed: false,
                },
            ));
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    };
    tokio::select! {
        biased;
        _ = monitor => (),
        result = stack.run_eth(net, &crypto, (node, handler), kv, ()) => result?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct Mock(watch::Sender<State>);
    impl Controls for Mock {
        fn subscribe(&self) -> watch::Receiver<State> {
            self.0.subscribe()
        }
        async fn apply(&self, cmd: Command) -> anyhow::Result<State> {
            self.0.send_modify(|s| match cmd {
                Command::Processing(v) => s.processing = v,
                Command::Brightness(v) => s.brightness = v,
                Command::Immersion(v) => s.immersion = v,
                Command::Dynamics(v) => s.dynamics = v,
            });
            Ok(*self.0.borrow())
        }
    }

    #[tokio::test]
    async fn auxiliary_switches_restore_levels_without_starting_processing() {
        let initial = State {
            processing: true,
            brightness: 0.75,
            dynamics: 0.42,
            immersion: 0.56,
        };
        let controls = Mock(watch::channel(initial).0);
        let lights = Lights {
            state: controls.subscribe(),
            controls,
            last: [const { Cell::new(1.) }; 3],
            version: Dataver::new(0),
        };
        lights.switch(1, false).await.unwrap();
        for id in [2, 3] {
            lights.switch(id, false).await.unwrap();
            assert_eq!(value(*lights.state.borrow(), id), 0.);
            lights.switch(id, true).await.unwrap();
        }
        assert_eq!(
            *lights.state.borrow(),
            State {
                processing: false,
                ..initial
            }
        );
        for n in 1..=254 {
            assert_eq!(scaled(f64::from(n) / 254.), n);
        }
    }

    #[test]
    fn local_pairing_page_contains_qr_and_matching_manual_code() {
        let data = commissioning_data();
        let html = pairing_page(data.clone()).unwrap();
        assert!(html.contains("<rect "));
        assert!(html.contains(data.compute_pretty_pairing_code().as_str()));
        assert!(!html.contains("http"));
    }
}
