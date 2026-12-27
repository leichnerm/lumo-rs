//! Isolated standby experiment. All times are microseconds on a simulated
//! monotonic clock. The simulated server clock has zero offset.
use std::collections::VecDeque;

const LOSS: i64 = 2_000_000;
const FADE: i64 = 500_000;
const CAPACITY: usize = 128;

#[derive(Clone, Copy)]
enum Mode {
    Video,
    Music,
    Auto,
    Hybrid,
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum State {
    Off,
    Standby,
    Video,
    Music,
    Hybrid,
    Draining,
}

struct Probe {
    mode: Mode,
    state: State,
    now: i64,
    video_generation: u64,
    audio_generation: u64,
    video_until: Option<i64>,
    audio_until: Option<i64>,
    fade_until: Option<i64>,
    queued: VecDeque<i64>,
}

impl Probe {
    fn new(mode: Mode) -> Self {
        Self {
            mode,
            state: State::Standby,
            now: 0,
            video_generation: 0,
            audio_generation: 0,
            video_until: None,
            audio_until: None,
            fade_until: None,
            queued: VecDeque::new(),
        }
    }

    fn power(&mut self, on: bool) {
        if on == (self.state != State::Off) {
            return;
        }
        *self = Self {
            now: self.now,
            video_generation: self.video_generation + 1,
            audio_generation: self.audio_generation + 1,
            state: if on { State::Standby } else { State::Off },
            ..Self::new(self.mode)
        };
    }

    fn video(&mut self, generation: u64) {
        if self.state != State::Off
            && generation == self.video_generation
            && !matches!(self.mode, Mode::Music)
        {
            self.video_until = Some(self.now + LOSS);
            self.select();
        }
    }

    // Sendspin 1.0.0-rc2 §19.5. Only periodic samples negotiated for
    // this fixture count. A zero level is still a valid sample.
    fn packet(&mut self, generation: u64, bytes: &[u8]) -> bool {
        if self.state == State::Off
            || generation != self.audio_generation
            || matches!(self.mode, Mode::Video)
            || !matches!(
                (bytes.first(), bytes.len()),
                (Some(16), 11) | (Some(19), 73)
            )
        {
            return false;
        }
        let due = i64::from_be_bytes(bytes[1..9].try_into().unwrap());
        if due < self.now
            || due > self.now + 5_000_000
            || self.queued.len() >= CAPACITY
            || self.queued.back().is_some_and(|last| due <= *last)
            || self.audio_until.is_some_and(|end| due <= end - LOSS)
        {
            return false;
        }
        self.queued.push_back(due);
        self.advance(self.now);
        true
    }

    fn pause(&mut self) {
        self.audio_generation += 1;
        self.queued.clear();
        self.audio_until = None;
        self.select();
    }

    fn select(&mut self) {
        use State::*;
        if self.state == Off {
            return;
        }
        self.state = match (self.video_until, self.audio_until) {
            (Some(_), Some(_)) if matches!(self.mode, Mode::Hybrid) => Hybrid,
            (_, Some(_)) => Music,
            (Some(_), None) => Video,
            (None, None) if self.state == Standby => Standby,
            (None, None) => {
                let end = *self.fade_until.get_or_insert(self.now + FADE);
                if self.now < end { Draining } else { Standby }
            }
        };
        if self.state != Draining {
            self.fade_until = None;
        }
    }

    fn deadline(&self) -> Option<i64> {
        [
            self.video_until,
            self.audio_until,
            self.fade_until,
            self.queued.front().copied(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    // No periodic polling. Process simultaneous expiries and samples together.
    fn advance(&mut self, target: i64) {
        assert!(target >= self.now);
        while let Some(at) = self.deadline().filter(|t| *t <= target) {
            self.now = at;
            self.video_until = self.video_until.filter(|end| *end > at);
            self.audio_until = self.audio_until.filter(|end| *end > at);
            if self.queued.front() == Some(&at) {
                self.queued.pop_front();
                self.audio_until = Some(at + LOSS);
            }
            self.select();
        }
        self.now = target;
    }
}

fn silent(kind: u8, due: i64) -> Vec<u8> {
    let mut frame = vec![kind];
    frame.extend(due.to_be_bytes());
    frame.resize(if kind == 19 { 73 } else { 11 }, 0);
    frame
}

#[test]
fn input_matrix() {
    use State::*;
    for (mode, expected) in [
        (Mode::Video, [Standby, Video, Standby, Video]),
        (Mode::Music, [Standby, Standby, Music, Music]),
        (Mode::Auto, [Standby, Video, Music, Music]),
        (Mode::Hybrid, [Standby, Video, Music, Hybrid]),
    ] {
        for (mask, state) in expected.into_iter().enumerate() {
            let mut probe = Probe::new(mode);
            if mask & 1 != 0 {
                probe.video(0);
            }
            if mask & 2 != 0 {
                probe.packet(0, &silent(19, 0));
            }
            assert_eq!(probe.state, state);
            probe.advance(LOSS + FADE);
            assert_eq!(probe.state, Standby);
            assert_eq!(probe.deadline(), None);
        }
    }
}

#[test]
fn future_silence_and_exact_expiry() {
    let mut p = Probe::new(Mode::Auto);
    assert!(p.packet(0, &silent(16, 100_000)));
    p.advance(99_999);
    assert_eq!(p.state, State::Standby);
    p.advance(100_000);
    assert_eq!(p.state, State::Music);
    assert!(!p.packet(0, &silent(16, 100_000)));
    assert!(p.packet(0, &silent(19, 100_000 + LOSS)));
    p.advance(100_000 + LOSS * 2 - 1);
    assert_eq!(p.state, State::Music);
    p.advance(100_000 + LOSS * 2);
    assert_eq!(p.state, State::Draining);
    p.advance(p.now + FADE - 1);
    p.pause();
    p.advance(p.now + 1);
    assert_eq!(p.state, State::Standby);
    assert_eq!(p.deadline(), None);
    p.video(p.video_generation);
    assert_eq!(p.state, State::Video);
}

#[test]
fn fallback_pause_and_recovery() {
    let mut p = Probe::new(Mode::Hybrid);
    p.video(0);
    p.packet(0, &silent(16, 1));
    p.packet(0, &silent(16, LOSS + 100));
    p.advance(LOSS);
    assert_eq!(p.state, State::Music);
    p.video(0);
    p.pause();
    p.advance(LOSS + 100);
    assert_eq!(p.state, State::Video);
    p.video(0);
    p.advance(2 * LOSS + 1);
    assert_eq!(p.state, State::Video);
    p.advance(2 * LOSS + 100);
    assert_eq!(p.state, State::Draining);
    assert!(!p.packet(0, &silent(16, p.now)));
    assert!(p.packet(p.audio_generation, &silent(16, p.now)));
    p.advance(p.now + FADE);
    assert_eq!(p.state, State::Music);
}

#[test]
fn manual_off_cancels_wakeup() {
    let mut p = Probe::new(Mode::Auto);
    p.video(0);
    p.packet(0, &silent(19, 10));
    p.power(false);
    p.video(0);
    assert_eq!(p.deadline(), None);
    assert_eq!(p.state, State::Off);
    p.power(true);
    p.advance(10);
    p.video(0);
    assert!(!p.packet(0, &silent(19, 10)));
    assert_eq!(p.state, State::Standby);
    p.video(p.video_generation);
    p.power(true);
    assert_eq!(p.state, State::Video);
}

#[test]
fn invalid_or_excess_input_cannot_extend_activity() {
    let mut p = Probe::new(Mode::Music);
    for invalid in [
        vec![],
        silent(17, 0),
        silent(19, 0)[..72].to_vec(),
        silent(16, -1),
        silent(16, i64::MAX),
    ] {
        assert!(!p.packet(0, &invalid));
    }
    assert_eq!(p.deadline(), None);
    for i in 1..=CAPACITY {
        assert!(p.packet(0, &silent(16, i as i64)));
    }
    assert!(!p.packet(0, &silent(16, 1_000_000)));
    p.advance(CAPACITY as i64 + LOSS + FADE);
    assert_eq!(p.state, State::Standby);
}
