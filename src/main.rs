mod app;
mod capture;
mod color;
mod config;
mod lighting;
mod matter;
mod music;
mod output;
mod performance;
pub mod smart_home;
mod vision;
mod web;

use std::{env, path::PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(version, about = "Local ambient lighting service")]
struct Cli {
    #[arg(long)]
    port: Option<u16>,
    /// Override the saved web listener address for this run.
    #[arg(long)]
    bind: Option<std::net::IpAddr>,
    #[arg(long)]
    config: Option<PathBuf>,
    #[arg(long)]
    log_level: Option<String>,
    /// Private JSON file with hardware outputs and credentials.
    #[arg(long)]
    outputs: Option<PathBuf>,
    /// Run the experimental Matter node using saved fabrics.
    #[arg(long)]
    matter: bool,
    /// Enable Matter and open a temporary local pairing window.
    #[arg(long)]
    matter_pair: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Prompt for a password and print its Argon2id hash for LAN access.
    HashPassword,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Some(Command::HashPassword) = cli.command {
        return web::print_password_hash();
    }

    let filter = cli
        .log_level
        .or_else(|| env::var("RUST_LOG").ok())
        .unwrap_or_else(|| "info".into());
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_new(filter).context("invalid log filter")?)
        .with_writer(std::io::stderr)
        .init();

    let path = match cli.config {
        Some(path) => path,
        None => default_config_path()?,
    };
    app::run(
        path,
        cli.bind,
        cli.port,
        cli.outputs,
        cli.matter || cli.matter_pair,
        cli.matter_pair,
    )
    .await
}

fn default_config_path() -> Result<PathBuf> {
    let home = PathBuf::from(env::var_os("HOME").context("HOME is unset, specify --config")?);
    #[cfg(target_os = "macos")]
    let directory = home.join("Library/Application Support/Lumo");
    #[cfg(not(target_os = "macos"))]
    let directory = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
        .join("lumo");
    Ok(directory.join("config.json"))
}
