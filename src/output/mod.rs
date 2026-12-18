mod hue;
pub mod screens;
pub mod wled;
pub mod yeelight;
pub(crate) use hue::setup;

use crate::{
    config::Settings,
    lighting::{LightOutput, Output},
};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::{path::Path, sync::Arc, time::Duration};
use tokio::{sync::watch, task::JoinHandle};

pub trait Provider: Send {
    fn name(&self) -> &'static str;
    fn interval(&self) -> Duration;
    fn send(&mut self, lights: &[LightOutput]) -> Result<()>;
    fn stop(&mut self) -> Result<()>;
}

#[derive(Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case")]
enum Config {
    Hue(hue::Config),
}

pub fn load(path: Option<&Path>, settings: &Settings) -> Result<Vec<Box<dyn Provider>>> {
    let Some(path) = path else { return Ok(vec![]) };
    let bytes = std::fs::read(path).context("cannot read --outputs file")?;
    let configs: Vec<Config> = serde_json::from_slice(&bytes).map_err(|e| {
        anyhow::anyhow!(
            "invalid output configuration at line {}, column {}",
            e.line(),
            e.column()
        )
    })?;
    configs
        .into_iter()
        .map(|config| -> Result<Box<dyn Provider>> {
            match config {
                Config::Hue(c) => Ok(Box::new(hue::Hue::new(c, settings)?)),
            }
        })
        .collect()
}

type Feed = watch::Receiver<Option<Arc<Output>>>;

pub fn start(providers: Vec<Box<dyn Provider>>, feed: Feed) -> Vec<JoinHandle<()>> {
    providers
        .into_iter()
        .map(|mut provider| {
            let feed = feed.clone();
            tokio::task::spawn_blocking(move || run(provider.as_mut(), feed))
        })
        .collect()
}

fn run(provider: &mut dyn Provider, mut feed: Feed) {
    let name = provider.name();
    let mut next = std::time::Instant::now();
    loop {
        // Release the watch lock before doing any blocking I/O.
        if feed.has_changed().is_err() {
            break;
        }
        let frame = feed.borrow_and_update().clone();
        if let Some(frame) = frame {
            if frame.off {
                stop(provider);
            } else if std::time::Instant::now() >= next {
                let started = std::time::Instant::now();
                if let Err(error) = provider.send(&frame.lights) {
                    tracing::warn!(name, %error, "output failed, retrying in five seconds");
                    stop(provider);
                    next = std::time::Instant::now() + Duration::from_secs(5);
                } else {
                    next = started + provider.interval();
                }
            }
        }
        let wait = next.saturating_duration_since(std::time::Instant::now());
        std::thread::sleep(if wait.is_zero() {
            provider.interval()
        } else {
            wait.min(Duration::from_millis(100))
        });
    }
    stop(provider);
}

fn stop(provider: &mut dyn Provider) {
    if let Err(error) = provider.stop() {
        tracing::warn!(name=provider.name(), %error, "could not stop output");
    }
}
