use std::time::Duration;

use rand::Rng;

const STABLE_AFTER: Duration = Duration::from_secs(60);
const MAX_PAUSE: Duration = Duration::from_secs(60);
const MAX_FAILED_JOINS: u32 = 10;

pub struct Reconnect {
    base: Duration,
    streak: u32,
    failed_joins: u32,
}

impl Reconnect {
    pub fn new(base: Duration) -> Self {
        Reconnect {
            base,
            streak: 0,
            failed_joins: 0,
        }
    }

    pub fn next_pause(&mut self, joined_for: Option<Duration>) -> Option<Duration> {
        match joined_for {
            Some(lasted) => {
                self.failed_joins = 0;
                if lasted >= STABLE_AFTER {
                    self.streak = 0;
                }
            }
            None => self.failed_joins += 1,
        }
        if self.failed_joins >= MAX_FAILED_JOINS {
            return None;
        }
        let ceiling = MAX_PAUSE.max(self.base);
        let pause = self
            .base
            .saturating_mul(1 << self.streak.min(10))
            .min(ceiling);
        self.streak += 1;
        Some(pause.mul_f64(rand::thread_rng().gen_range(1.0..1.5)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(pause: Option<Duration>) -> f64 {
        pause.map_or(0.0, |pause| pause.as_secs_f64())
    }

    #[test]
    fn repeated_kicks_back_off_until_a_stable_session() {
        let mut retry = Reconnect::new(Duration::from_secs(5));
        let short = Some(Duration::from_secs(2));
        for expected in [5.0, 10.0, 20.0, 40.0, 60.0, 60.0] {
            let pause = seconds(retry.next_pause(short));
            assert!((expected..expected * 1.5).contains(&pause), "{pause}");
        }
        let pause = seconds(retry.next_pause(Some(STABLE_AFTER)));
        assert!((5.0..7.5).contains(&pause), "{pause}");
    }

    #[test]
    fn gives_up_only_when_joining_keeps_failing() {
        let mut retry = Reconnect::new(Duration::from_secs(1));
        for _ in 1..MAX_FAILED_JOINS {
            assert!(retry.next_pause(None).is_some());
        }
        assert!(retry.next_pause(Some(Duration::from_secs(1))).is_some());
        for _ in 1..MAX_FAILED_JOINS {
            assert!(retry.next_pause(None).is_some());
        }
        assert!(retry.next_pause(None).is_none());
    }
}
