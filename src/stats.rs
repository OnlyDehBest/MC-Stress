use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::swarm::BotSwarm;

const WINDOW: Duration = Duration::from_secs(8);
const REPORT_PERIOD: Duration = Duration::from_millis(1100);
const OWNER_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Stats {
    pub connected: AtomicUsize,
    pub moving: AtomicUsize,
    pub errors: AtomicUsize,
    pub kicks: AtomicUsize,
    pub chunks: AtomicUsize,
    pub corrections: AtomicUsize,
    pub tps: TpsMeter,
}

impl Stats {
    pub fn reset(&self) {
        for counter in [&self.errors, &self.kicks, &self.chunks, &self.corrections] {
            counter.store(0, Ordering::Relaxed);
        }
        self.tps.reset();
    }
}

pub struct CountGuard {
    swarm: Arc<BotSwarm>,
    counter: fn(&Stats) -> &AtomicUsize,
}

impl CountGuard {
    pub fn enter(swarm: &Arc<BotSwarm>, counter: fn(&Stats) -> &AtomicUsize) -> Self {
        counter(&swarm.stats).fetch_add(1, Ordering::Relaxed);
        CountGuard {
            swarm: swarm.clone(),
            counter,
        }
    }
}

impl Drop for CountGuard {
    fn drop(&mut self) {
        (self.counter)(&self.swarm.stats).fetch_sub(1, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Samples {
    owner: Option<u64>,
    ages: VecDeque<(Instant, i64)>,
}

#[derive(Default)]
pub struct TpsMeter {
    samples: Mutex<Samples>,
}

impl TpsMeter {
    fn lock(&self) -> MutexGuard<'_, Samples> {
        self.samples
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn reset(&self) {
        *self.lock() = Samples::default();
    }

    pub fn release(&self, bot: u64) {
        let mut samples = self.lock();
        if samples.owner == Some(bot) {
            *samples = Samples::default();
        }
    }

    pub fn report(&self, bot: u64, age: i64) {
        self.report_at(bot, age, Instant::now());
    }

    fn report_at(&self, bot: u64, age: i64, now: Instant) {
        let mut samples = self.lock();
        if samples.owner != Some(bot) {
            let stale = samples
                .ages
                .back()
                .is_none_or(|(at, _)| now.duration_since(*at) > OWNER_TIMEOUT);
            if samples.owner.is_some() && !stale {
                return;
            }
            samples.owner = Some(bot);
            samples.ages.clear();
        }
        if samples.ages.back().is_some_and(|(_, last)| age < *last) {
            samples.ages.clear();
        }
        samples.ages.push_back((now, age));
        while samples.ages.len() > 2
            && samples
                .ages
                .front()
                .is_some_and(|(at, _)| now.duration_since(*at) > WINDOW)
        {
            samples.ages.pop_front();
        }
    }

    pub fn current(&self) -> Option<f64> {
        self.current_at(Instant::now())
    }

    fn current_at(&self, now: Instant) -> Option<f64> {
        let samples = self.lock();
        if samples.ages.len() < 3 {
            return None;
        }
        let (first_at, first_age) = *samples.ages.front()?;
        let (last_at, last_age) = *samples.ages.back()?;
        let silence = now.duration_since(last_at).saturating_sub(REPORT_PERIOD);
        let elapsed = (last_at.duration_since(first_at) + silence).as_secs_f64();
        (elapsed > 0.0).then(|| (last_age - first_age) as f64 / elapsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_a_lagging_server_and_a_stall() {
        let meter = TpsMeter::default();
        let start = Instant::now();
        for second in 0..5u32 {
            meter.report_at(
                1,
                i64::from(second) * 20,
                start + Duration::from_secs(u64::from(second) * 2),
            );
        }
        let at_end = start + Duration::from_secs(8);
        assert_eq!(meter.current_at(at_end), Some(10.0));
        assert!(meter.current_at(at_end + Duration::from_secs(10)).unwrap() < 5.0);
    }

    #[test]
    fn a_single_bot_owns_the_samples() {
        let meter = TpsMeter::default();
        let start = Instant::now();
        meter.report_at(1, 0, start);
        meter.report_at(2, 9999, start);
        meter.report_at(1, 20, start + Duration::from_secs(1));
        meter.report_at(1, 40, start + Duration::from_secs(2));
        assert_eq!(meter.current_at(start + Duration::from_secs(2)), Some(20.0));
    }
}
