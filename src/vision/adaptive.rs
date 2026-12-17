use crate::config::Profile;

// Decisions use processing cost, independent of source FPS and browser polling.
#[derive(Default)]
pub(super) struct Adaptive {
    profile: Profile,
    overloaded: u32,
    spare: u32,
}

impl Adaptive {
    pub fn profile(&self) -> Profile {
        match self.profile {
            Profile::Eco | Profile::Quality => self.profile,
            _ => Profile::Balanced,
        }
    }

    pub fn observe(&mut self, ms: f64) {
        use Profile::*;
        let current = self.profile();
        let budget = if current == Quality { 10. } else { 15. };
        self.overloaded = if ms > budget {
            self.overloaded.saturating_add(1)
        } else {
            self.overloaded.saturating_sub(2)
        };
        self.spare = if ms < budget * 0.3 {
            self.spare.saturating_add(1)
        } else {
            self.spare.saturating_sub(5)
        };
        let next = match current {
            Quality if self.overloaded >= 15 => Balanced,
            Balanced if self.overloaded >= 15 => Eco,
            Eco if self.spare >= 300 => Balanced,
            Balanced if self.spare >= 300 => Quality,
            _ => return,
        };
        *self = Self {
            profile: next,
            ..Self::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overload_steps_down_and_recovery_requires_sustained_headroom() {
        let mut policy = Adaptive::default();
        for _ in 0..14 {
            policy.observe(20.);
        }
        assert_eq!(policy.profile(), Profile::Balanced);
        policy.observe(20.);
        assert_eq!(policy.profile(), Profile::Eco);
        for _ in 0..299 {
            policy.observe(2.);
        }
        assert_eq!(policy.profile(), Profile::Eco);
        policy.observe(2.);
        assert_eq!(policy.profile(), Profile::Balanced);
        for _ in 0..150 {
            policy.observe(2.);
        }
        policy.observe(25.);
        for _ in 0..155 {
            policy.observe(2.);
        }
        assert_eq!(policy.profile(), Profile::Quality);
        for _ in 0..15 {
            policy.observe(12.);
        }
        assert_eq!(policy.profile(), Profile::Balanced);
    }
}
