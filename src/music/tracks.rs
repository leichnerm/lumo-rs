//! Only a local identity fingerprint survives the metadata message.
use super::Features;
use crate::config::MusicEffect;
use serde_json::Value;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct Choice {
    pub preset: &'static str,
    pub palette: &'static str,
}

#[derive(Default)]
pub(super) struct Tracks {
    pending: Option<(i64, Option<u64>)>,
    current: Option<u64>,
    analysis: Analysis,
    choice: Option<Choice>,
    live: Option<LiveChoice>,
    window: Window,
}

impl Tracks {
    pub fn metadata(&mut self, data: &Value) {
        let title = data["title"].as_str().filter(|s| !s.trim().is_empty());
        let id = title.map(|title| {
            let mut h = DefaultHasher::new();
            (
                title,
                data["artist"].as_str(),
                data["album"].as_str(),
                data["track"].as_u64(),
            )
                .hash(&mut h);
            h.finish()
        });
        self.pending = Some((data["timestamp"].as_i64().unwrap_or_default(), id));
    }

    pub fn start(&mut self) {
        if self.current.is_none() {
            self.analysis = Analysis::default();
            self.window = Window::default();
        }
    }

    pub fn present(&mut self, server: i64, mut audio: Features) -> Features {
        if let Some((at, id)) = self.pending
            && at <= server
        {
            self.pending = None;
            if id != self.current {
                self.current = id;
                self.analysis = Analysis::default();
                self.window = Window::default();
            }
        }
        if let Some(choice) = self
            .analysis
            .observe(audio, self.choice.unwrap_or_default())
        {
            self.choice = Some(choice);
        }
        if let Some(next) = self.window.observe(audio, self.live) {
            self.live = Some(next);
        }
        audio.live = self.live;
        audio.listening = !self.window.done;
        audio.choice = self.choice;
        audio.analyzing = !self.analysis.done;
        audio.has_title = self.current.is_some();
        audio
    }
}

#[derive(Default)]
struct Analysis {
    first: Option<Instant>,
    last: Option<Instant>,
    count: u32,
    energy: f32,
    bass: f32,
    treble: f32,
    done: bool,
}

impl Analysis {
    fn observe(&mut self, audio: Features, previous: Choice) -> Option<Choice> {
        let at = audio.sampled?;
        if self.done || self.last == Some(at) {
            return None;
        }
        self.last = Some(at);
        let bands = audio.bands.unwrap_or_default();
        let energy = audio
            .level
            .unwrap_or_else(|| bands.iter().copied().fold(0., f32::max));
        if energy < 0.01 && bands.iter().all(|v| *v < 0.01) {
            return None;
        }
        self.count += 1;
        self.energy += energy;
        self.bass += bands[..8].iter().sum::<f32>() / 8.;
        self.treble += bands[21..].iter().sum::<f32>() / 11.;
        if at.saturating_duration_since(*self.first.get_or_insert(at)) < Duration::from_secs(3) {
            return None;
        }
        self.done = true;
        let loud = self.energy / self.count as f32 >= 0.5;
        let low = self.bass > self.treble * 1.4;
        let bright = self.treble > self.bass * 1.2;
        let presets = match (loud, low, bright) {
            (true, true, _) => ["Electronic", "Cyberpunk"],
            (true, _, true) => ["Disco", "Nightclub"],
            (true, _, _) => ["Live Stage", "Electronic"],
            (false, true, _) => ["Deep Ocean", "Fireplace"],
            (false, _, true) => ["Piano", "Aurora"],
            _ => ["Minimal", "Aurora"],
        };
        let palettes = match (low, bright, loud) {
            (true, _, true) => ["Ember", "Neon"],
            (true, _, false) => ["Ocean", "Lagoon"],
            (_, true, true) => ["Prism", "Candy"],
            (_, true, false) => ["Frost", "Glacier"],
            (_, _, true) => ["Sunset", "Candy"],
            _ => ["Candle", "Lagoon"],
        };
        Some(Choice {
            preset: presets[usize::from(previous.preset == presets[0])],
            palette: palettes[usize::from(previous.palette == palettes[0])],
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LiveChoice {
    pub sequence: u64,
    pub style: MusicEffect,
    pub palette: &'static str,
    pub reason: &'static str,
}

#[derive(Default)]
struct Rhythm {
    last: Option<Instant>,
    interval: f32,
    intervals: u32,
    steady: u32,
}

impl Rhythm {
    fn hit(&mut self, at: Instant) {
        if let Some(last) = self.last {
            let gap = at.saturating_duration_since(last).as_secs_f32();
            if gap < 0.24 {
                return;
            }
            self.intervals += 1;
            if gap <= 1.5 && (gap - self.interval).abs() <= self.interval * 0.16 {
                self.steady += 1;
            }
            self.interval = gap;
        }
        self.last = Some(at);
    }

    fn reliable(&self) -> bool {
        self.steady >= 6 && self.steady * 5 >= self.intervals * 3
    }
}

#[derive(Default)]
struct Window {
    last: Option<Instant>,
    duration: f32,
    energy: f32,
    bass: f32,
    highs: f32,
    mids: f32,
    baseline: f32,
    previous: f32,
    beats: Rhythm,
    onsets: Rhythm,
    done: bool,
}

impl Window {
    fn observe(&mut self, audio: Features, previous: Option<LiveChoice>) -> Option<LiveChoice> {
        use MusicEffect::*;
        if self.done {
            return None;
        }
        if let Some(beat) = audio.beat {
            self.beats.hit(beat);
        }
        let at = audio.sampled?;
        let bands = audio.bands.unwrap_or_default();
        let energy = audio
            .level
            .unwrap_or_else(|| bands.iter().copied().fold(0., f32::max));
        if energy < 0.01 && bands.iter().all(|v| *v < 0.01) {
            self.last = None;
            return None;
        }
        let dt = at
            .saturating_duration_since(self.last.replace(at)?)
            .as_secs_f32();
        if dt == 0. || dt > 0.25 {
            return None;
        }
        let low = bands[..8].iter().sum::<f32>() / 8.;
        if low > self.baseline * 1.12 + 0.025 && low > self.previous + 0.015 {
            self.onsets.hit(at);
        }
        self.baseline += (low - self.baseline) * (1. - (-dt / 0.35).exp());
        self.previous = low;
        self.duration += dt;
        self.energy += energy * dt;
        self.bass += low * dt;
        self.mids += bands[8..24].iter().sum::<f32>() / 16. * dt;
        self.highs += bands[24..].iter().sum::<f32>() / 8. * dt;
        if self.duration < 15. {
            return None;
        }
        self.done = true;
        let rhythm = if self.beats.intervals >= 7 {
            &self.beats
        } else {
            &self.onsets
        };
        let energy = self.energy / self.duration;
        let low = self.bass > self.highs.max(self.mids) * 1.25;
        let bright = self.highs > self.bass * 1.2;
        let (styles, reason) = if rhythm.reliable() {
            if low {
                ([Echo, Relief], "Steady bass")
            } else if energy >= 0.55 && rhythm.intervals >= 23 {
                ([Stage, Relief], "Fast, steady rhythm")
            } else {
                ([Flow, Aurora], "Regular rhythm")
            }
        } else if energy < 0.25 {
            ([Halo, Aurora], "Low energy")
        } else if self.mids > 0. && rhythm.intervals < 8 {
            ([Aurora, Flow], "Sustained sound")
        } else {
            ([Flow, Halo], "Uncertain rhythm")
        };
        let colors = match (low, bright, energy >= 0.5) {
            (true, _, true) => ["Ember", "Neon"],
            (true, _, false) => ["Ocean", "Lagoon"],
            (_, true, true) => ["Prism", "Candy"],
            (_, true, false) => ["Frost", "Glacier"],
            (_, _, true) => ["Sunset", "Candy"],
            _ => ["Candle", "Lagoon"],
        };
        Some(LiveChoice {
            sequence: previous.map_or(0, |p| p.sequence.wrapping_add(1)),
            style: styles[usize::from(previous.is_some_and(|p| p.style == styles[0]))],
            palette: colors[usize::from(previous.is_some_and(|p| p.palette == colors[0]))],
            reason,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(start: Instant, second: u64, energy: f32, bass: bool) -> Features {
        let mut bands = [0.; 32];
        bands[if bass { 0 } else { 31 }] = energy;
        Features {
            sampled: Some(start + Duration::from_secs(second)),
            level: Some(energy),
            bands: Some(bands),
            ..Default::default()
        }
    }

    #[test]
    fn live_waits_for_music_then_locks_until_next_title() {
        let start = Instant::now();
        let mut tracks = Tracks::default();
        tracks.metadata(&json!({"title":"First"}));
        let input = |i: u64, loud: bool| {
            let at = start + Duration::from_millis(i * 50);
            let mut bands = [0.; 32];
            if loud {
                bands[..8].fill(if i.is_multiple_of(10) { 1. } else { 0.25 });
            }
            Features {
                sampled: Some(at),
                level: Some(if loud { 0.7 } else { 0. }),
                bands: Some(bands),
                ..Default::default()
            }
        };
        for i in 0..500 {
            let f = tracks.present(i as i64, input(i, i >= 210));
            assert!(f.listening && f.live.is_none());
        }
        let mut result = Features::default();
        for i in 500..530 {
            result = tracks.present(i as i64, input(i, true));
        }
        let first = result.live.unwrap();
        assert_eq!(first.style, MusicEffect::Echo);
        assert_eq!(first.palette, "Ember");
        tracks.metadata(&json!({"title":"First","timestamp":530}));
        tracks.start();
        assert!(!tracks.present(530, input(530, false)).listening);
        tracks.metadata(&json!({"title":"Next","timestamp":540}));
        assert!(!tracks.present(539, input(539, true)).listening);
        let pending = tracks.present(540, input(540, true));
        assert!(pending.listening);
        assert_eq!(pending.live, Some(first));
        for i in 541..860 {
            result = tracks.present(i as i64, input(i, true));
        }
        let next = result.live.unwrap();
        assert_eq!(next.style, MusicEffect::Relief);
        assert_eq!(next.palette, "Neon");
    }

    #[test]
    fn live_distinguishes_beats_from_transients_and_ignores_gaps() {
        let start = Instant::now();
        for beat in [true, false] {
            let mut tracks = Tracks::default();
            let mut result = Features::default();
            for i in 0..330 {
                let at = start + Duration::from_millis(i * 50 + if i >= 50 { 30000 } else { 0 });
                let hit = i % 10 == 0;
                result = tracks.present(
                    0,
                    Features {
                        sampled: Some(at),
                        level: Some(0.8),
                        bands: Some([0.6; 32]),
                        pulse: hit.then_some((at, 1.)),
                        beat: (beat && hit).then_some(at),
                        ..Default::default()
                    },
                );
                if i < 300 {
                    assert!(result.listening);
                }
            }
            assert_eq!(
                result.live.unwrap().style,
                if beat {
                    MusicEffect::Stage
                } else {
                    MusicEffect::Aurora
                }
            );
            tracks.start();
            assert!(tracks.present(0, Features::default()).listening);
        }
    }

    #[test]
    fn scheduled_changes_lock_once_and_ignore_seek() {
        let mut tracks = Tracks::default();
        let now = Instant::now();
        tracks.metadata(&json!({"title":"A","timestamp":0}));
        assert!(tracks.present(0, sample(now, 0, 0., true)).choice.is_none());
        assert!(tracks.present(1, sample(now, 1, 1., true)).analyzing);
        let first = tracks.present(4, sample(now, 4, 1., true)).choice.unwrap();
        assert_eq!(
            first,
            Choice {
                preset: "Electronic",
                palette: "Ember"
            }
        );
        tracks.metadata(&json!({"title":"A","timestamp":5,"progress":{"track_progress":30000}}));
        tracks.start();
        assert!(!tracks.present(5, sample(now, 5, 0.2, false)).analyzing);
        tracks.metadata(&json!({"title":"B","timestamp":10}));
        assert!(!tracks.present(9, sample(now, 9, 0.2, false)).analyzing);
        let next = tracks.present(10, sample(now, 10, 1., true));
        assert!(next.analyzing && next.has_title);
        assert_eq!(next.choice, Some(first));
        let second = tracks
            .present(13, sample(now, 13, 1., true))
            .choice
            .unwrap();
        assert_ne!(first.preset, second.preset);
        assert_ne!(first.palette, second.palette);
        assert_eq!(
            tracks.present(30, sample(now, 30, 0.2, false)).choice,
            Some(second)
        );
    }

    #[test]
    fn anonymous_stream_starts_reclassify() {
        let mut tracks = Tracks::default();
        let now = Instant::now();
        tracks.start();
        tracks.present(0, sample(now, 0, 0.2, false));
        let result = tracks.present(3, sample(now, 3, 0.2, false));
        assert!(!result.has_title);
        assert_eq!(
            result.choice.unwrap(),
            Choice {
                preset: "Piano",
                palette: "Frost"
            }
        );
        tracks.start();
        assert!(tracks.present(4, sample(now, 4, 1., true)).analyzing);
    }
}
