use std::{env, net::SocketAddr, path::PathBuf};

use anyhow::{Context, Result, ensure};
use tokio::net::TcpListener;

use crate::{config, web};

pub async fn run(
    path: PathBuf,
    bind: Option<std::net::IpAddr>,
    port: Option<u16>,
    outputs: Option<PathBuf>,
    matter: bool,
    pair: bool,
) -> Result<()> {
    let config_lock = config::lock(&path)?;
    let mut settings = config::load(&path)?;
    let address = SocketAddr::new(
        bind.unwrap_or(settings.server.bind),
        port.unwrap_or(settings.server.port),
    );
    ensure!(address.port() > 0, "--port must be nonzero");
    let access = match env::var("LUMO_PASSWORD_HASH") {
        Ok(hash) => Some(web::LanAccess::new(hash)?),
        Err(env::VarError::NotPresent) => None,
        Err(error) => return Err(error).context("invalid LUMO_PASSWORD_HASH"),
    };
    if access.is_none() && !address.ip().is_loopback() {
        tracing::warn!("LAN clients can view previews and control Lumo without a password");
    }
    let listener = TcpListener::bind(address)
        .await
        .with_context(|| format!("could not bind {address}"))?;
    let mut providers = crate::output::load(outputs.as_deref(), &settings)?;
    let mut setup =
        crate::output::setup::Setup::new(path.with_added_extension("hue"), outputs.is_some())?;
    setup.migrate(&path, &mut settings)?;
    let matter_dir = path.with_added_extension("matter");
    let (router, shutdown, feed, managed, controls) =
        web::router(path, config_lock, settings, address, access, setup);
    let node = if matter {
        Some(crate::matter::start(
            matter_dir,
            pair,
            controls,
            shutdown.subscribe(),
        )?)
    } else {
        None
    };
    tracing::info!(%address, opencv = crate::capture::version(), "Lumo is listening");
    providers.extend(managed);
    let workers = crate::output::start(providers, feed);
    let signal = shutdown.clone();
    let result = axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal().await;
        signal.send_replace(true);
    })
    .await;
    shutdown.send_replace(true);
    if let Some(node) = node {
        let _ = node.join();
    }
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
