use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub schema_version: u32,
    pub revision: u64,
    pub server: Server,
    pub source: Source,
    #[serde(default)]
    pub input: Input,
    #[serde(default)]
    pub studio: studio::Studio,
    pub calibration: Calibration,
    pub analysis: Analysis,
    pub room: Room,
    #[serde(default)]
    pub devices: Vec<OutputDevice>,
    pub lighting: Lighting,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OutputDevice {
    pub id: String,
    pub name: String,
    pub light: Option<String>,
    pub target: DeviceTarget,
    #[serde(default = "full_brightness")]
    pub brightness: f32,
}

pub(crate) fn full_brightness() -> f32 {
    1.
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(tag = "provider", rename_all = "camelCase", deny_unknown_fields)]
pub enum DeviceTarget {
    Screen,
    Wled(Wled),
    Yeelight { ip: std::net::Ipv4Addr },
    Hue { area: String, channel: u8 },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Wled {
    pub ip: Ipv4Addr,
    pub count: usize,
    pub fps: u8,
    pub enabled: bool,
    pub reverse: bool,
    pub vertical: bool,
    pub right: bool,
    pub bottom: bool,
    pub stop: StopMode,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum StopMode {
    Restore,
    Blackout,
    Hold,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Server {
    pub bind: IpAddr,
    pub port: u16,
    pub lan: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Source {
    #[serde(rename = "hyperhdr")]
    HyperHdr,
    LumoUdp {
        tv_ip: Ipv4Addr,
    },
    Synthetic {
        pattern: Pattern,
    },
    File {
        path: PathBuf,
        looping: bool,
    },
    Camera {
        index: u32,
        width: u32,
        height: u32,
        fps: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Pattern {
    SolidColor,
    ColorBars,
    Gradient,
    MovingObject,
    ColorCycle,
    Confetti,
    Comet,
    DiagonalComet,
    Panorama,
    Explosion,
    Firelight,
    Lightning,
    SceneCuts,
    Letterbox,
}

pub const FULL_FRAME: [[f64; 2]; 4] = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Calibration {
    pub corners: [[f64; 2]; 4],
    pub inset: f64,
    #[serde(default)]
    pub correction: Correction,
    #[serde(default)]
    pub reference: Option<CalibrationReference>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CalibrationReference {
    pub source: Source,
    pub size: [u32; 2],
}

impl Default for Calibration {
    fn default() -> Self {
        Self {
            corners: FULL_FRAME,
            inset: 0.,
            correction: Correction::default(),
            reference: None,
        }
    }
}

impl Calibration {
    pub fn needs_review(&self, source: &Source, input: [u32; 2]) -> bool {
        (self.corners != FULL_FRAME || self.inset != 0.)
            && self.reference.as_ref().is_none_or(|reference| {
                let same_source = match (&reference.source, source) {
                    (Source::Synthetic { .. }, Source::Synthetic { .. }) => true,
                    (Source::Camera { index: a, .. }, Source::Camera { index: b, .. }) => a == b,
                    (Source::File { path: a, .. }, Source::File { path: b, .. }) => a == b,
                    _ => false,
                };
                let [w, h] = reference.size;
                let [iw, ih] = input;
                let expected = f64::from(w) * f64::from(ih);
                let actual = f64::from(iw) * f64::from(h);
                !same_source || (expected - actual).abs() > expected * 0.01
            })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Correction {
    pub lut: Option<ColorLut>,
    pub profile: Option<ColorProfile>,
    pub black_level: f32,
    pub white_balance: [f32; 3],
    pub gains: [f32; 3],
    pub contrast: f32,
    pub gamma: f32,
    pub saturation: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorProfile {
    // Measured RGB followed by the reference gray.
    pub knots: Vec<[f32; 4]>,
    pub mix: [[f32; 2]; 3],
}

impl ColorProfile {
    fn valid(&self) -> bool {
        (2..=10).contains(&self.knots.len())
            && self.knots.iter().flatten().all(|v| (0.0..=1.).contains(v))
            && self
                .knots
                .windows(2)
                .all(|p| (0..4).all(|i| p[1][i] - p[0][i] >= 0.003))
            && self.mix.iter().flatten().all(|v| v.abs() <= 0.5)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorLut {
    pub enabled: bool,
    pub offsets: Vec<[i8; 3]>,
}

impl ColorLut {
    fn valid(&self) -> bool {
        self.offsets.len() == 125
            && self.offsets.iter().enumerate().all(|(i, rgb)| {
                if i % 31 == 0 {
                    *rgb == [0; 3]
                } else {
                    rgb.iter().all(|v| v.unsigned_abs() <= 48)
                }
            })
    }
}

impl Default for Correction {
    fn default() -> Self {
        Self {
            lut: None,
            profile: None,
            black_level: 0.,
            white_balance: [1.; 3],
            gains: [1.; 3],
            contrast: 1.,
            gamma: 1.,
            saturation: 1.,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Profile {
    #[default]
    Custom,
    Eco,
    Balanced,
    Quality,
    Detail,
    HighDetail,
    Auto,
}

impl Analysis {
    pub fn effective(&self, profile: Profile) -> Self {
        let (size, grid, max_fps) = match profile {
            Profile::Eco => ([160, 90], [16, 9], 30),
            Profile::Balanced => ([240, 135], [24, 14], 30),
            Profile::Quality => ([320, 180], [32, 18], 60),
            Profile::Detail => ([480, 270], [48, 27], 60),
            Profile::HighDetail => ([640, 360], [64, 36], 60),
            _ => return self.clone(),
        };
        Self {
            profile,
            size,
            grid,
            max_fps,
            ..self.clone()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Analysis {
    #[serde(default)]
    pub profile: Profile,
    pub size: [u32; 2],
    pub grid: [u32; 2],
    pub max_fps: u32,
    pub detect_bars: bool,
    #[serde(default = "full_brightness")]
    pub brightness: f32,
    #[serde(default = "full_brightness")]
    pub saturation: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Room {
    pub size: [f64; 3],
    pub tv: Tv,
    pub lights: Vec<PointLight>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Tv {
    pub center: [f64; 3],
    pub diagonal_inches: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PointLight {
    pub id: String,
    pub name: String,
    pub position: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip: Option<Strip>,
    #[serde(default)]
    pub mapping: Mapping,
    #[serde(default)]
    pub overrides: LightOverrides,
}

pub mod panels;
pub mod studio;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Strip {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panels: Option<panels::Panels>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix: Option<LedMatrix>,
    pub mode: StripMode,
    pub count: usize,
    pub spacing_mm: f64,
    pub yaw: f64,
    pub pitch: f64,
    #[serde(default = "white")]
    pub tint: [u8; 3],
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LedMatrix {
    pub columns: usize,
    pub rows: usize,
    #[serde(default)]
    pub serpentine: bool,
    #[serde(default)]
    pub tilt: f64,
}

fn white() -> [u8; 3] {
    [255; 3]
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum StripMode {
    Addressable,
    Uniform,
    Monochrome,
}

impl Strip {
    pub fn valid(&self) -> bool {
        (1..=1024).contains(&self.count)
            && self.panels.as_ref().is_none_or(|p| {
                self.matrix.is_none() && self.mode == StripMode::Addressable && p.valid(self.count)
            })
            && self.matrix.is_none_or(|m| {
                self.mode == StripMode::Addressable
                    && m.columns.checked_mul(m.rows) == Some(self.count)
                    && (-90. ..=90.).contains(&m.tilt)
            })
            && (0.1..=1000.).contains(&self.spacing_mm)
            && (-180. ..=180.).contains(&self.yaw)
            && self.pitch.abs()
                <= if self.matrix.is_some() || self.panels.is_some() {
                    180.
                } else {
                    90.
                }
    }

    pub fn position(&self, center: [f64; 3], index: usize) -> [f64; 3] {
        let (x, y, tilt) = self.local_position(index);
        self.transform(center, x, y, tilt)
    }

    pub(crate) fn local_position(&self, index: usize) -> (f64, f64, f64) {
        if let Some(p) = &self.panels {
            let t = &p.tiles[index];
            (t.x, t.y, p.tilt)
        } else if let Some(m) = self.matrix {
            let row = index / m.columns;
            let mut column = index % m.columns;
            if m.serpentine && row % 2 == 1 {
                column = m.columns - 1 - column;
            }
            (
                column as f64 - (m.columns - 1) as f64 / 2.,
                (m.rows - 1) as f64 / 2. - row as f64,
                m.tilt,
            )
        } else {
            (index as f64 - (self.count - 1) as f64 / 2., 0., 0.)
        }
    }

    fn transform(&self, center: [f64; 3], x: f64, y: f64, tilt: f64) -> [f64; 3] {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        // Match the room mesh's YXZ rotation (negative yaw, tilt, pitch).
        let (st, ct) = tilt.to_radians().sin_cos();
        let horizontal = x * cp - y * sp;
        let vertical = x * sp + y * cp;
        let offset = [
            horizontal * cy - vertical * st * sy,
            vertical * ct,
            horizontal * sy + vertical * st * cy,
        ];
        std::array::from_fn(|i| center[i] + offset[i] * self.spacing_mm / 1000.)
    }
}

impl PointLight {
    pub fn fits(&self, room: &Room) -> bool {
        let inside = |point: [f64; 3]| {
            (0..3).all(|i| (-1e-9..=room.size[i] + 1e-9).contains(&(point[i] + room.tv.center[i])))
        };
        match &self.strip {
            None => inside(self.position),
            Some(strip) => {
                if let Some(p) = &strip.panels {
                    return p
                        .tiles
                        .iter()
                        .flat_map(panels::Tile::vertices)
                        .all(|[x, y]| inside(strip.transform(self.position, x, y, p.tilt)));
                }
                let width = strip.matrix.map_or(strip.count, |m| m.columns);
                [0, width - 1, strip.count - width, strip.count - 1]
                    .into_iter()
                    .all(|i| inside(strip.position(self.position, i)))
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Mapping {
    #[default]
    Spatial,
    Edge,
    Ambient,
    Custom {
        rect: [f64; 4],
    },
    Fixed {
        rgb: [u8; 3],
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct LightOverrides {
    pub mode: Option<ColorMode>,
    pub gain: Option<f64>,
    pub dynamics: Option<f64>,
    pub saturation: Option<f64>,
    pub floor: Option<f64>,
    pub ambient: Option<f64>,
    pub radius: Option<f64>,
    pub rgb_gains: Option<[f64; 3]>,
    pub noise: Option<f64>,
    pub shimmer: Option<f64>,
    pub waves: Option<f64>,
    pub flash_sensitivity: Option<f64>,
    pub flashes: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ResponseTuning {
    pub attack: Option<f64>,
    pub release: Option<f64>,
    pub cut: f64,
    pub flash_sensitivity: f64,
    pub flash_attack: f64,
    pub flash_decay: f64,
    pub flash_gain: f64,
    pub flash_limit: f64,
}

impl Default for ResponseTuning {
    fn default() -> Self {
        Self {
            attack: None,
            release: None,
            cut: 0.5,
            flash_sensitivity: 1.,
            flash_attack: 0.025,
            flash_decay: 0.23,
            flash_gain: 0.5,
            flash_limit: 1.,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Lighting {
    #[serde(default)]
    pub music_levels: Option<Levels>,
    #[serde(default)]
    pub music_per_track: studio::PerTrack,
    #[serde(default)]
    pub spectrum_layout: SpectrumLayout,
    #[serde(default)]
    pub favorite_styles: Vec<MusicEffect>,
    #[serde(default)]
    pub favorite_palettes: Vec<String>,
    #[serde(default)]
    pub movie_style: MovieStyle,
    #[serde(default = "lagoon")]
    pub music_colors: [[u8; 3]; 2],
    #[serde(default)]
    pub algorithms: Algorithms,
    pub mode: ColorMode,
    pub brightness: f64,
    pub dynamics: f64,
    pub saturation: f64,
    pub floor: f64,
    pub flashes: bool,
    #[serde(default)]
    pub immersion: f64,
    #[serde(default)]
    pub response: ResponseTuning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Algorithms {
    pub base_colors: bool,
    pub flash_detection: bool,
    pub motion: bool,
    pub optical_flow: bool,
    pub radiance: bool,
    pub stabilize: bool,
}

impl Default for Algorithms {
    fn default() -> Self {
        Self {
            base_colors: true,
            flash_detection: true,
            motion: true,
            optical_flow: true,
            radiance: true,
            stabilize: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ColorMode {
    Natural,
    Cinematic,
    Vibrant,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: 1,
            revision: 0,
            server: Server {
                bind: Ipv4Addr::UNSPECIFIED.into(),
                port: 8080,
                lan: true,
            },
            input: Input::default(),
            studio: Default::default(),
            source: Source::Synthetic {
                pattern: Pattern::MovingObject,
            },
            calibration: Calibration::default(),
            analysis: Analysis {
                profile: Profile::Custom,
                size: [320, 180],
                grid: [32, 18],
                max_fps: 60,
                detect_bars: true,
                brightness: 1.,
                saturation: 1.,
            },
            devices: Vec::new(),
            room: Room {
                size: [5., 2.7, 4.],
                tv: Tv {
                    center: [2.5, 1.3, 0.15],
                    diagonal_inches: 65.,
                },
                lights: [
                    ("left", "Left", [-1.25, 0., 0.]),
                    ("right", "Right", [1.25, 0., 0.]),
                    ("rear-left", "Rear left", [-2., 0.4, 3.2]),
                    ("rear-right", "Rear right", [2., 0.4, 3.2]),
                ]
                .into_iter()
                .map(|(id, name, position)| PointLight {
                    id: id.into(),
                    name: name.into(),
                    position,
                    strip: None,
                    mapping: Mapping::default(),
                    overrides: LightOverrides::default(),
                })
                .collect(),
            },
            lighting: Lighting {
                music_levels: None,
                music_per_track: studio::PerTrack::Off,
                spectrum_layout: SpectrumLayout::Bars,
                favorite_styles: vec![],
                favorite_palettes: vec![],
                movie_style: MovieStyle::Classic,
                music_colors: lagoon(),
                algorithms: Algorithms::default(),
                mode: ColorMode::Cinematic,
                brightness: 0.7,
                dynamics: 0.5,
                saturation: 1.,
                floor: 0.05,
                flashes: true,
                immersion: 0.,
                response: ResponseTuning::default(),
            },
        }
    }
}

impl Source {
    pub fn is_network(&self) -> bool {
        matches!(self, Self::HyperHdr | Self::LumoUdp { .. })
    }
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        self.studio.validate(&self.room)?;
        if self.input.mode != InputMode::Video && self.input.server.is_none() {
            bail!("Select a Music Assistant server for music input");
        }
        if self
            .input
            .server
            .is_some_and(|ip| !ip.is_private() && !ip.is_loopback())
        {
            bail!("Use a private or loopback IPv4 address for Music Assistant");
        }
        match &self.source {
            Source::LumoUdp { tv_ip } if !tv_ip.is_private() && !tv_ip.is_loopback() => {
                bail!("Use a private or loopback IPv4 address for the TV")
            }
            Source::Camera {
                index,
                width,
                height,
                fps,
            } if *index > 31
                || !(160..=3840).contains(width)
                || !(120..=2160).contains(height)
                || !(1..=60).contains(fps) =>
            {
                bail!("camera index or requested mode is out of range")
            }
            Source::File { path, .. } if !path.is_absolute() => {
                bail!("source.path must be an absolute local path")
            }
            _ => {}
        }
        if self.schema_version != 1 {
            bail!("schemaVersion must be 1");
        }
        if self.server.port == 0 {
            bail!("server.port must be nonzero");
        }
        if !self.server.bind.is_loopback() && !self.server.lan {
            bail!("server.lan must be enabled for an external bind address");
        }
        let corners = &self.calibration.corners;
        if !corners.iter().flatten().all(|&x| (0. ..=1.).contains(&x))
            || !(0..4).all(|i| {
                let [a, b, c] = [corners[i], corners[(i + 1) % 4], corners[(i + 2) % 4]];
                (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) > 1e-6
            })
        {
            bail!(
                "calibration.corners must form a clockwise convex quadrilateral within the frame"
            );
        }
        if !(0. ..0.5).contains(&self.calibration.inset) {
            bail!("calibration.inset must be between 0 and 0.5 (exclusive upper bound)");
        }

        if self
            .calibration
            .reference
            .as_ref()
            .is_some_and(|reference| reference.size.contains(&0))
        {
            bail!("calibration.reference must have a positive frame size");
        }
        let correction = &self.calibration.correction;
        if correction.lut.as_ref().is_some_and(|lut| !lut.valid())
            || correction.profile.as_ref().is_some_and(|p| !p.valid())
            || !(0. ..=0.5).contains(&correction.black_level)
            || !correction
                .white_balance
                .iter()
                .chain(&correction.gains)
                .all(|value| (0.25..=4.).contains(value))
            || !(0.25..=4.).contains(&correction.contrast)
            || !(0.25..=4.).contains(&correction.gamma)
            || !(0. ..=4.).contains(&correction.saturation)
        {
            bail!("calibration.correction contains a value outside its supported range");
        }

        for (size, limit, grid) in [
            (self.analysis.size[0], 3840, self.analysis.grid[0]),
            (self.analysis.size[1], 2160, self.analysis.grid[1]),
        ] {
            if !(1..=limit).contains(&size) || !(1..=size.min(128)).contains(&grid) {
                bail!("analysis.size or analysis.grid is outside supported bounds");
            }
        }
        if !(0. ..=2.).contains(&self.analysis.brightness)
            || !(0. ..=2.).contains(&self.analysis.saturation)
        {
            bail!("Image brightness and saturation must be between 0 and 2");
        }
        if !(1..=60).contains(&self.analysis.max_fps) {
            bail!("analysis.maxFps must be between 1 and 60");
        }

        if !self.room.size.iter().all(|&x| (0.1..=100.).contains(&x)) {
            bail!("room.size dimensions must be between 0.1 and 100 meters");
        }
        let inside = |point: [f64; 3]| {
            point
                .into_iter()
                .zip(self.room.size)
                .all(|(value, bound)| (0. ..=bound).contains(&value))
        };
        let tv = &self.room.tv;
        if !(1. ..=500.).contains(&tv.diagonal_inches) {
            bail!("room.tv.diagonalInches must be between 1 and 500");
        }
        let half_height =
            tv.diagonal_inches * 0.0254 / (1.0_f64 + (16.0_f64 / 9.).powi(2)).sqrt() / 2.;
        let extents = [half_height * 16. / 9., half_height, 0.];
        if ![-1., 1.]
            .into_iter()
            .all(|sign| inside(std::array::from_fn(|i| tv.center[i] + sign * extents[i])))
        {
            bail!("room.tv must fit within the room");
        }
        let mut ids = HashSet::new();
        if self.room.lights.len() > 128 {
            bail!("room.lights supports up to 128 lights");
        }
        let mut leds = 0;
        for light in &self.room.lights {
            if light.id.is_empty()
                || light.id.len() > 64
                || !light
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                || !ids.insert(&light.id)
            {
                bail!(
                    "room.lights IDs must be unique and contain 1–64 letters, digits, hyphens or underscores"
                );
            }
            if light.name.trim().is_empty() || light.name.chars().count() > 80 {
                bail!("room.lights names must contain 1–80 characters");
            }
            if let Some(strip) = &light.strip {
                if !strip.valid() {
                    if strip.panels.is_some() {
                        bail!(
                            "Use 1–64 connected, non-overlapping RGB panels with 3–6 sides and valid dimensions"
                        );
                    }
                    if strip.matrix.is_some() {
                        bail!(
                            "Use addressable RGB, rows × columns equal to 1–1024 LEDs and valid spacing and angles"
                        );
                    }
                    bail!("Use 1–1024 LEDs, 0.1–1000 mm spacing, ±180° yaw and ±90° pitch");
                }
                leds += strip.count;
                if leds > 1024 {
                    bail!(
                        "The room supports up to 1024 LEDs across all strips, matrices and panels"
                    );
                }
            }
            if !light.fits(&self.room) {
                bail!("Keep lights, strip ends, matrix corners and panel vertices inside the room");
            }
            if let Mapping::Custom {
                rect: [left, top, right, bottom],
            } = light.mapping
                && !(0. <= left
                    && left < right
                    && right <= 1.
                    && 0. <= top
                    && top < bottom
                    && bottom <= 1.)
            {
                bail!("room.lights custom mapping requires a nonempty normalized rectangle");
            }
            let o = &light.overrides;
            for (field, value, max) in [
                ("gain", o.gain, 2.),
                ("dynamics", o.dynamics, 1.),
                ("saturation", o.saturation, 2.),
                ("floor", o.floor, 1.),
                ("ambient", o.ambient, 1.),
                ("noise", o.noise, 1.),
                ("shimmer", o.shimmer, 1.),
                ("waves", o.waves, 1.),
                ("flashSensitivity", o.flash_sensitivity, 2.),
            ] {
                if value.is_some_and(|v| !(0. ..=max).contains(&v)) {
                    bail!("room.lights override {field} must be between 0 and {max}");
                }
            }
            if o.radius.is_some_and(|v| !(0.02..=10.).contains(&v)) {
                bail!("room.lights sampling radius must be between 0.02 and 10 meters");
            }
            if o.rgb_gains
                .is_some_and(|gains| gains.iter().any(|v| !(0. ..=2.).contains(v)))
            {
                bail!("room.lights RGB gains must be between 0 and 2");
            }
        }
        let mut devices = HashSet::new();
        let mut controllers = HashSet::new();
        let mut outputs = HashSet::new();
        for device in &self.devices {
            if device.id.is_empty()
                || device.id.len() > 64
                || !device
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                || !devices.insert(&device.id)
            {
                bail!("Each device needs a unique URL-safe ID of 1–64 characters");
            }
            if !(0. ..=1.).contains(&device.brightness) {
                bail!("Device brightness must be between 0 and 1");
            }
            if device.name.trim().is_empty() || device.name.chars().count() > 80 {
                bail!("Device names must contain 1–80 characters");
            }
            if device.light.as_ref().is_some_and(|id| !ids.contains(id)) {
                bail!("Select an existing room light");
            }
            if let DeviceTarget::Wled(w) = device.target {
                if !w.ip.is_private() || !controllers.insert(w.ip) {
                    bail!("Choose a unique private IPv4 address for each WLED controller");
                }
                if !(1..=1024).contains(&w.count) || !(15..=60).contains(&w.fps) {
                    bail!("Use 1–1024 LEDs and 15–60 FPS for WLED");
                }
                if let Some(id) = &device.light {
                    let strip = self
                        .room
                        .lights
                        .iter()
                        .find(|l| &l.id == id)
                        .and_then(|l| l.strip.as_ref());
                    if !strip.is_some_and(|s| {
                        s.panels.is_none() && s.mode == StripMode::Addressable && s.count == w.count
                    }) {
                        bail!(
                            "WLED requires an addressable strip or matrix with {} LEDs. Unassign before resizing or changing mode.",
                            w.count
                        );
                    }
                }
            }
            if let DeviceTarget::Yeelight { ip } = &device.target
                && (!ip.is_private() || !outputs.insert(&device.target))
            {
                bail!("Choose a unique private IPv4 address for each Yeelight");
            }
            if let DeviceTarget::Hue { area, .. } = &device.target
                && (area.len() != 36 || !outputs.insert(&device.target))
            {
                bail!("Choose a unique Hue channel in an Entertainment area");
            }
        }
        self.lighting.validate()
    }

    pub fn apply(&self, changes: Value) -> Result<Self> {
        let object = changes.as_object().context("changes must be an object")?;
        for key in object.keys() {
            if !matches!(
                key.as_str(),
                "source"
                    | "calibration"
                    | "analysis"
                    | "room"
                    | "lighting"
                    | "devices"
                    | "input"
                    | "studio"
            ) {
                bail!("{key} cannot be edited through the API");
            }
        }
        let mut merged = serde_json::to_value(self)?;
        if let Some(source) = changes.get("source").filter(|source| {
            source
                .get("kind")
                .is_some_and(|kind| *kind != merged["source"]["kind"])
        }) {
            merged["source"] = source.clone();
        }
        let editing_devices = changes.get("devices").is_some();
        merge(&mut merged, changes);
        let mut next: Self = serde_json::from_value(merged)?;
        if !editing_devices {
            for device in &mut next.devices {
                if device
                    .light
                    .as_ref()
                    .is_some_and(|id| !next.room.lights.iter().any(|l| &l.id == id))
                {
                    device.light = None;
                }
            }
        }
        next.revision = self.revision.checked_add(1).context("revision exhausted")?;
        next.validate()?;
        Ok(next)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Levels {
    pub brightness: f64,
    pub dynamics: f64,
}

impl Input {
    pub fn uses_music_levels(&self, playing: bool) -> bool {
        self.mode == InputMode::Music || (self.mode == InputMode::Auto && playing)
    }
}

impl Lighting {
    pub fn levels(&self, music: bool) -> Levels {
        self.music_levels.filter(|_| music).unwrap_or(Levels {
            brightness: self.brightness,
            dynamics: self.dynamics,
        })
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if self.favorite_styles.len() > 6
            || self
                .favorite_styles
                .iter()
                .enumerate()
                .any(|(i, f)| !f.is_room() || self.favorite_styles[..i].contains(f))
        {
            bail!("Favorite styles must be distinct Live music styles");
        }
        if self.favorite_palettes.len() > studio::CATALOG.len()
            || self.favorite_palettes.iter().enumerate().any(|(i, name)| {
                !studio::CATALOG.iter().any(|r| r.scheme == *name)
                    || self.favorite_palettes[..i].contains(name)
            })
        {
            bail!("Favorite palettes must be distinct built-in palettes");
        }
        for (field, value, max) in [
            ("musicLevels.brightness", self.levels(true).brightness, 1.),
            ("musicLevels.dynamics", self.levels(true).dynamics, 1.),
            ("brightness", self.brightness, 1.),
            ("immersion", self.immersion, 1.),
            ("dynamics", self.dynamics, 1.),
            ("saturation", self.saturation, 2.),
            ("floor", self.floor, 1.),
        ] {
            if !(0. ..=max).contains(&value) {
                bail!("lighting.{field} must be between 0 and {max}");
            }
        }
        let r = &self.response;
        for (field, value, max) in [
            ("attack", r.attack.unwrap_or_default(), 5.),
            ("release", r.release.unwrap_or_default(), 5.),
            ("cut", r.cut, 1.),
            ("flashSensitivity", r.flash_sensitivity, 2.),
            ("flashAttack", r.flash_attack, 1.),
            ("flashDecay", r.flash_decay, 2.),
            ("flashGain", r.flash_gain, 1.),
            ("flashLimit", r.flash_limit, 1.),
        ] {
            if !(0. ..=max).contains(&value) {
                bail!("lighting.response.{field} must be between 0 and {max}");
            }
        }
        Ok(())
    }
}

fn merge(current: &mut Value, patch: Value) {
    match (current, patch) {
        (Value::Object(current), Value::Object(patch)) => {
            for (key, value) in patch {
                merge(current.entry(key).or_insert(Value::Null), value);
            }
        }
        (current, patch) => *current = patch,
    }
}

pub fn load(path: &Path) -> Result<Settings> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let defaults = Settings::default();
            save(path, &defaults)?;
            return Ok(defaults);
        }
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let value = match serde_json::from_slice::<Value>(&bytes) {
        Ok(value) => value,
        Err(_) => {
            let mut backup = tempfile::Builder::new()
                .prefix("lumo-config-malformed-")
                .suffix(".json")
                .tempfile_in(parent(path))?;
            backup.write_all(&bytes)?;
            backup.as_file().sync_all()?;
            let (_, backup_path) = backup.keep()?;
            File::open(parent(path))?.sync_all()?;
            tracing::warn!(path = %backup_path.display(), "preserved malformed configuration");
            let defaults = Settings::default();
            save(path, &defaults)?;
            return Ok(defaults);
        }
    };
    if let Some(version) = value.get("schemaVersion").and_then(Value::as_u64)
        && version != 1
    {
        bail!("unsupported schemaVersion {version} in {}", path.display());
    }
    let legacy = value.get("devices").is_none();
    let mut settings: Settings = serde_json::from_value(value)
        .with_context(|| format!("invalid configuration in {}", path.display()))?;
    if legacy {
        settings.devices = settings
            .room
            .lights
            .iter()
            .map(|light| OutputDevice {
                id: light.id.clone(),
                name: light.name.clone(),
                light: Some(light.id.clone()),
                target: DeviceTarget::Screen,
                brightness: 1.,
            })
            .collect();
    }
    settings.validate()?;
    Ok(settings)
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub fn lock(path: &Path) -> Result<File> {
    let filename = path
        .file_name()
        .context("configuration path must name a file")?;
    let mut lock_name = filename.to_os_string();
    lock_name.push(".lock");
    let directory = parent(path);
    fs::create_dir_all(directory)?;
    let lock = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(directory.join(lock_name))?;
    lock.try_lock()
        .with_context(|| format!("could not lock configuration {}", path.display()))?;
    Ok(lock)
}

pub fn save(path: &Path, settings: &Settings) -> Result<()> {
    let directory = parent(path);
    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer_pretty(&mut temporary, settings)?;
    temporary.write_all(b"\n")?;
    temporary.as_file().sync_all()?;
    let directory_handle = File::open(directory)?;
    temporary
        .persist(path)
        .with_context(|| format!("replace {}", path.display()))?;
    if let Err(error) = directory_handle.sync_all() {
        tracing::warn!(%error, "configuration replaced but directory sync failed");
    }
    Ok(())
}

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Input {
    pub mode: InputMode,
    pub server: Option<Ipv4Addr>,
    pub automatic_standby: bool,
    pub effect: MusicEffect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InputMode {
    #[default]
    Video,
    Music,
    Auto,
    Hybrid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MusicEffect {
    #[default]
    Smooth,
    Halo,
    Flow,
    Echo,
    Aurora,
    Relief,
    Stage,
    Pulse,
    Spectrum,
    Studio,
}

impl MusicEffect {
    pub fn is_room(self) -> bool {
        matches!(
            self,
            Self::Halo | Self::Flow | Self::Echo | Self::Relief | Self::Stage | Self::Aurora
        )
    }
}

fn lagoon() -> [[u8; 3]; 2] {
    [[18, 235, 156], [122, 83, 246]]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MovieStyle {
    #[default]
    Classic,
    Halo,
    Flow,
    Aurora,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SpectrumLayout {
    #[default]
    Bars,
    Mirror,
    Radial,
    Waterfall,
}
