use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;
use tokio::sync::watch;

use super::{LightOutput, Provider, Settings};
use crate::config::DeviceTarget;
use std::sync::Arc;

pub type Colors = HashMap<String, [u8; 3]>;

pub struct Screens(
    pub watch::Sender<Colors>,
    pub watch::Receiver<Arc<Settings>>,
);

impl Provider for Screens {
    fn name(&self) -> &'static str {
        "screens"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs_f64(1.0 / 60.0)
    }

    fn send(&mut self, lights: &[LightOutput]) -> Result<()> {
        if self.0.receiver_count() == 0 {
            return self.stop();
        }
        self.0.send_modify(|colors| {
            colors.clear();
            for device in &self.1.borrow().devices {
                if device.target != DeviceTarget::Screen {
                    continue;
                }
                let Some(light) = lights.iter().find(|l| Some(&l.id) == device.light.as_ref())
                else {
                    continue;
                };
                // Match the brightness transfer used by Virtual lights.
                let gain = (light.brightness * device.brightness).powf(1.0 / 2.2);
                colors.insert(
                    device.id.clone(),
                    light.rgb.map(|v| (v * gain * 255.).round() as u8),
                );
            }
        });
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        self.0.send_if_modified(|colors| {
            let changed = !colors.is_empty();
            colors.clear();
            changed
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_colors_follow_virtual_lights_and_clear_on_stop() -> Result<()> {
        let (tx, rx) = watch::channel(Colors::new());
        let settings = Settings::default().apply(serde_json::json!({"devices":[
            {"id":"tablet","name":"Tablet","light":"left","target":{"provider":"screen"}},
            {"id":"tv","name":"TV","light":"right","target":{"provider":"screen"}}
        ]}))?;
        let (config, routes) = watch::channel(Arc::new(settings));
        let mut provider = Screens(tx, routes);
        provider.send(&[
            LightOutput::fixture("left", [1., 0., 0.], 0.25),
            LightOutput::fixture("right", [0., 0.5, 1.], 1.),
        ])?;
        assert_eq!(rx.borrow()["tablet"], [136, 0, 0]);
        assert_eq!(rx.borrow()["tv"], [0, 128, 255]);
        config.send_modify(|s| {
            let device = &mut Arc::make_mut(s).devices[0];
            device.light = Some("right".into());
            device.brightness = 0.25;
        });
        provider.send(&[LightOutput::fixture("right", [0., 1., 0.], 1.)])?;
        assert_eq!(rx.borrow()["tablet"], [0, 136, 0]);
        provider.stop()?;
        assert!(rx.borrow().is_empty());
        Ok(())
    }
}
