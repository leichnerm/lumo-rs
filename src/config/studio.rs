use super::*;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Studio {
    #[serde(default)]
    pub per_track: PerTrack,
    pub speakers: Vec<Speaker>,
    pub layers: Vec<Layer>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speaker {
    pub name: String,
    pub position: [f64; 3],
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Layer {
    pub enabled: bool,
    pub effect: Effect,
    pub target: Target,
    pub ids: Vec<String>,
    #[serde(default)]
    pub route: Vec<usize>,
    pub blend: Blend,
    pub palette: [[u8; 3]; 2],
    pub intensity: f32,
    pub speed: f32,
    pub sensitivity: f32,
    pub decay: f32,
    pub direction: f32,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Target {
    All,
    Points,
    Strips,
    Matrices,
    Panels,
    Selection,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Blend {
    Add,
    Screen,
    Max,
    Normal,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Effect {
    Background,
    Pulse,
    Shockwave,
    Orbit,
    FrequencySpace,
    MusicRain,
    DirectionalSweep,
    BassRunner,
    Spectrum,
    CenterPulse,
    Particles,
    Liquid,
    DualVu,
    Equalizer,
    Ripple,
    Plasma,
    Galaxy,
    Waterfall,
    Fire,
    RadialSpectrum,
    Propagation,
    Lightning,
    Bloom,
    FrequencyMap,
    Chase,
}
impl Studio {
    pub fn validate(&self, room: &Room) -> Result<()> {
        if self.speakers.len() > 8
            || self.speakers.iter().any(|s| {
                s.name.trim().is_empty()
                    || s.name.len() > 128
                    || (0..3).any(|i| !(0.0..=room.size[i]).contains(&s.position[i]))
            })
        {
            bail!("Use up to eight named speakers inside the room")
        }
        if self.layers.len() > 16 {
            bail!("Use up to 16 music layers")
        }
        for l in &self.layers {
            if !(0.0..=1.).contains(&l.intensity)
                || !(0.25..=4.).contains(&l.speed)
                || !(0.1..=4.).contains(&l.sensitivity)
                || !(0.05..=2.).contains(&l.decay)
                || !(-180.0..=180.).contains(&l.direction)
                || l.route.len() > 64
                || l.route.iter().any(|i| *i >= 64)
                || l.ids.len() > 128
                || l.ids.iter().any(|id| id.len() > 128)
            {
                bail!("Music layer controls are out of range")
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PerTrack {
    #[default]
    Off,
    Preset,
    Palette,
    Both,
}

use std::sync::LazyLock;

#[derive(serde::Deserialize)]
pub(crate) struct Recipe {
    pub name: String,
    pub scheme: String,
    pub colors: [[u8; 3]; 2],
    pub decay: f32,
    pub layers: Vec<(Effect, Target, f32)>,
}
pub(crate) static CATALOG: LazyLock<Vec<Recipe>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../frontend/src/scenes.json"))
        .expect("built-in music scenes")
});
