use std::{env, net::SocketAddr, path::PathBuf};

use anyhow::{Context, Result, ensure};
use tokio::net::TcpListener;

use crate::{config, web};

pub async fn run(path: PathBuf, port: Option<u16>, outputs: Option<PathBuf>) -> Result<()> {
    let config_lock = config::lock(&path)?;
    let mut settings = config::load(&path)?;
    let address = SocketAddr::new(settings.server.bind, port.unwrap_or(settings.server.port));
    ensure!(address.port() > 0, "--port must be nonzero");
    let access = if settings.server.lan {
        let hash = env::var("LUMO_PASSWORD_HASH").context(
            "LAN access requires LUMO_PASSWORD_HASH. Generate one with lumo hash-password",
        )?;
        Some(web::LanAccess::new(hash)?)
    } else {
        None
    };
    let listener = TcpListener::bind(address)
        .await
        .with_context(|| format!("could not bind {address}"))?;
    let mut providers = crate::output::load(outputs.as_deref(), &settings)?;
    let mut setup =
        crate::output::setup::Setup::new(path.with_added_extension("hue"), outputs.is_some())?;
    setup.migrate(&path, &mut settings)?;
    let (router, shutdown, feed, managed) =
        web::router(path, config_lock, settings, address, access, setup);
    tracing::info!(%address, opencv = crate::capture::version(), "Lumo is listening");
    providers.extend(managed);
    let workers = crate::output::start(providers, feed);
    let signal = shutdown.clone();
    let result = axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            signal.send_replace(true);
        })
        .await;
    shutdown.send_replace(true);
    for worker in workers {
        worker.await?;
    }
    result?;
    Ok(())
}

#[cfg(unix)]
async fn shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    match signal(SignalKind::terminate()) {
        Ok(mut terminate) => tokio::select! {
            result = tokio::signal::ctrl_c() => {
                if let Err(error) = result { tracing::warn!(%error, "could not wait for Ctrl-C"); }
            }
            _ = terminate.recv() => {}
        },
        Err(error) => {
            tracing::warn!(%error, "could not register SIGTERM handler");
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}

#[cfg(not(unix))]
async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
