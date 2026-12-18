use super::*;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub struct Options {
    pub enabled: bool,
    pub dynamics: bool,
    pub immersion: bool,
}

#[derive(Clone, Serialize, Default)]
pub(super) struct Runtime {
    pub running: bool,
    pub fabrics: Vec<String>,
    pub remaining: u64,
    pub window: Option<u32>,
    pub failed: bool,
}

#[derive(Serialize)]
pub struct Status {
    #[serde(flatten)]
    options: Options,
    #[serde(flatten)]
    runtime: Runtime,
    #[serde(skip_serializing_if = "Option::is_none")]
    pairing: Option<Pairing>,
}

#[derive(Serialize)]
struct Pairing {
    code: String,
    payload: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    Configure { options: Options },
    Pair,
    Cancel,
    Reset,
}

type Reply = Result<Status, &'static str>;
type Request = (Action, oneshot::Sender<Reply>);

#[derive(Clone)]
pub struct Manager {
    requests: mpsc::Sender<Request>,
    status: watch::Receiver<(Options, Runtime)>,
}

impl Manager {
    pub fn status(&self) -> Status {
        let (options, runtime) = self.status.borrow().clone();
        Status {
            options,
            runtime,
            pairing: None,
        }
    }

    pub async fn update(&self, action: Action) -> Reply {
        let (tx, rx) = oneshot::channel();
        self.requests
            .try_send((action, tx))
            .map_err(|_| "Matter is busy. Try again.")?;
        rx.await.map_err(|_| "Matter is unavailable.")?
    }
}

fn save(dir: &Path, options: Options) -> anyhow::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, &options)?;
    tmp.persist(dir.join("options.json"))?;
    Ok(())
}

pub fn start(
    dir: PathBuf,
    enabled: bool,
    pair: bool,
    controls: impl Controls,
    shutdown: watch::Receiver<bool>,
) -> anyhow::Result<(Manager, thread::JoinHandle<()>)> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if !dir.exists() {
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
    }
    let meta = dir.symlink_metadata()?;
    anyhow::ensure!(
        meta.is_dir() && meta.permissions().mode() & 0o077 == 0,
        "Matter requires a private directory (mode 0700)"
    );
    let options = match fs::read(dir.join("options.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Options {
            enabled,
            dynamics: true,
            immersion: true,
        },
        Err(e) => return Err(e.into()),
    };
    let (tx, requests) = mpsc::channel(4);
    let (status, rx) = watch::channel((options, Runtime::default()));
    let runtime = tokio::runtime::Handle::current();
    let worker = thread::Builder::new()
        .name("matter".into())
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            runtime.block_on(supervise(
                dir, controls, shutdown, requests, status, options, pair,
            ))
        })?;
    Ok((
        Manager {
            requests: tx,
            status: rx,
        },
        worker,
    ))
}

fn validate(action: &Action, options: Options, rt: &Runtime) -> Result<(), &'static str> {
    let locked = !rt.running || rt.remaining > 0 || !rt.fabrics.is_empty();
    match action {
        Action::Pair if locked => Err("Pairing is unavailable. Refresh Matter status."),
        Action::Cancel if rt.remaining == 0 => Err("The pairing window has already closed."),
        Action::Configure { options: next }
            if locked
                && (options.dynamics != next.dynamics || options.immersion != next.immersion) =>
        {
            Err("Reset pairings before changing the exposed lights.")
        }
        _ => Ok(()),
    }
}

async fn supervise(
    dir: PathBuf,
    controls: impl Controls,
    mut shutdown: watch::Receiver<bool>,
    mut requests: mpsc::Receiver<Request>,
    status: watch::Sender<(Options, Runtime)>,
    mut options: Options,
    mut pair: bool,
) {
    let mut pending: Option<oneshot::Sender<Reply>> = None;
    loop {
        let data = commissioning_data();
        let mut pairing = if pair {
            pairing_text(&data).ok().map(|payload| Pairing {
                payload,
                code: data.compute_pretty_pairing_code().to_string(),
            })
        } else {
            None
        };
        let request = {
            let mut node =
                std::pin::pin!(run(&dir, pair, controls.clone(), options, data, &status));
            let mut active = options.enabled;
            if !active {
                status.send_replace((options, Runtime::default()));
            }
            loop {
                // Poll the new node before acknowledging an update. Its first poll
                // loads the saved fabrics and publishes the initial window state.
                let request = tokio::select! {
                    biased;
                    _ = shutdown.changed() => return,
                    result = &mut node, if active => {
                        if let Err(error) = result {
                            tracing::error!(%error, "Matter stopped");
                        }
                        active = false;
                        status.send_replace((options, Runtime { failed: true, ..Default::default() }));
                        continue;
                    }
                    _ = std::future::ready(()), if pending.is_some() => {
                        let runtime = status.borrow().1.clone();
                        let result = if runtime.failed {
                            Err("Matter failed to start. Check the service log.")
                        } else {
                            let pairing = pairing.take().filter(|_| runtime.remaining > 0);
                            Ok(Status { options, pairing, runtime })
                        };
                        if let Some(reply) = pending.take() {
                            let _ = reply.send(result);
                        }
                        continue;
                    }
                    request = requests.recv() => request,
                };
                let Some((action, reply)) = request else {
                    return;
                };
                if let Err(error) = validate(&action, options, &status.borrow().1) {
                    let _ = reply.send(Err(error));
                    continue;
                }
                if let Action::Configure { options: next } = action
                    && save(&dir, next).is_err()
                {
                    let _ = reply.send(Err("Cannot save Matter settings."));
                    continue;
                }
                break (action, reply);
            }
        };
        let (action, reply) = request;
        pair = matches!(action, Action::Pair);
        match action {
            Action::Configure { options: next } => options = next,
            Action::Reset => {
                let store = dir.join("store");
                if store.exists() && fs::remove_dir_all(store).is_err() {
                    let _ = reply.send(Err("Could not clear Matter pairings."));
                    continue;
                }
            }
            _ => {}
        }
        pending = Some(reply);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const OPTIONS: Options = Options {
        enabled: true,
        dynamics: true,
        immersion: true,
    };

    #[test]
    fn only_the_pair_command_returns_secrets() {
        let (requests, _) = mpsc::channel(1);
        let (_, status) = watch::channel((
            OPTIONS,
            Runtime {
                running: true,
                remaining: 300,
                window: Some(42),
                ..Default::default()
            },
        ));
        let public = serde_json::to_value(Manager { requests, status }.status()).unwrap();
        assert_eq!(public["remaining"], 300);
        assert!(public.get("pairing").is_none());
    }

    #[test]
    fn lock_endpoint_selection_during_pairing_and_after_commissioning() {
        let mut state = Runtime {
            running: true,
            ..Default::default()
        };
        let next = Options {
            dynamics: false,
            ..OPTIONS
        };
        let edit = Action::Configure { options: next };
        assert!(validate(&edit, OPTIONS, &state).is_ok());
        assert_eq!(
            endpoints(next).iter().map(|e| e.id).collect::<Vec<_>>(),
            [0, 1, 3]
        );
        state.remaining = 3;
        assert!(validate(&edit, OPTIONS, &state).is_err());
        assert!(validate(&Action::Pair, OPTIONS, &state).is_err());
        state.remaining = 0;
        state.fabrics.push("Home".into());
        assert!(validate(&edit, OPTIONS, &state).is_err());
        assert!(validate(&Action::Pair, OPTIONS, &state).is_err());
        assert!(
            validate(
                &Action::Configure {
                    options: Options {
                        enabled: false,
                        ..OPTIONS
                    }
                },
                OPTIONS,
                &state
            )
            .is_ok()
        );
    }
}
