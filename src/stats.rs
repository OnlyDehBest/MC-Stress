use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::swarm::BotSwarm;

const WINDOW: Duration = Duration::from_secs(8);
const REPORT_PERIOD: Duration = Duration::from_millis(1100);
const OWNER_TIMEOUT: Duration = Duration::from_secs(5);
const MIN_SPAN: Duration = Duration::from_secs(5);
const TICKS_BETWEEN_UPDATES: i64 = 20;
const MSPT_SAMPLES: usize = 100;
const NANOS_PER_MILLI: f64 = 1_000_000.0;

#[derive(Default)]
pub struct Stats {
    pub connected: AtomicUsize,
    pub moving: AtomicUsize,
    pub errors: AtomicUsize,
    pub kicks: AtomicUsize,
    pub chunks: AtomicUsize,
    pub corrections: AtomicUsize,
    pub rejoins: AtomicUsize,
    pub reconnects: AtomicUsize,
    pub lost_bots: AtomicUsize,
    pub tps: TpsMeter,
    pub mspt: MsptMeter,
}

impl Stats {
    pub fn reset(&self) {
        for counter in [
            &self.errors,
            &self.kicks,
            &self.chunks,
            &self.corrections,
            &self.rejoins,
            &self.reconnects,
            &self.lost_bots,
        ] {
            counter.store(0, Ordering::Relaxed);
        }
        self.tps.reset();
        self.mspt.reset();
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
        let only_join_update = samples.ages.len() == 1
            && samples
                .ages
                .back()
                .is_some_and(|(_, last)| age - last < TICKS_BETWEEN_UPDATES);
        if only_join_update {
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
        (elapsed >= MIN_SPAN.as_secs_f64()).then(|| (last_age - first_age) as f64 / elapsed)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mspt {
    pub average: f64,
    pub max: f64,
}

#[derive(Default)]
struct TickTimes {
    owner: Option<u64>,
    last_at: Option<Instant>,
    nanos: VecDeque<i64>,
}

impl TickTimes {
    fn is_stale(&self, now: Instant) -> bool {
        self.last_at
            .is_none_or(|at| now.duration_since(at) > OWNER_TIMEOUT)
    }
}

#[derive(Default)]
pub struct MsptMeter {
    ticks: Mutex<TickTimes>,
}

impl MsptMeter {
    fn lock(&self) -> MutexGuard<'_, TickTimes> {
        self.ticks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn reset(&self) {
        *self.lock() = TickTimes::default();
    }

    pub fn release(&self, bot: u64) {
        let mut ticks = self.lock();
        if ticks.owner == Some(bot) {
            *ticks = TickTimes::default();
        }
    }

    pub fn wants_samples_from(&self, bot: u64) -> bool {
        let ticks = self.lock();
        ticks.owner == Some(bot) || ticks.is_stale(Instant::now())
    }

    pub fn report(&self, bot: u64, nanos: i64) {
        self.report_at(bot, nanos, Instant::now());
    }

    fn report_at(&self, bot: u64, nanos: i64, now: Instant) {
        let mut ticks = self.lock();
        if ticks.owner != Some(bot) {
            if !ticks.is_stale(now) {
                return;
            }
            ticks.owner = Some(bot);
            ticks.nanos.clear();
        }
        ticks.last_at = Some(now);
        ticks.nanos.push_back(nanos);
        if ticks.nanos.len() > MSPT_SAMPLES {
            ticks.nanos.pop_front();
        }
    }

    pub fn current(&self) -> Option<Mspt> {
        self.current_at(Instant::now())
    }

    fn current_at(&self, now: Instant) -> Option<Mspt> {
        let ticks = self.lock();
        if ticks.is_stale(now) || ticks.nanos.is_empty() {
            return None;
        }
        let total: i64 = ticks.nanos.iter().sum();
        let max = ticks.nanos.iter().copied().max().unwrap_or_default();
        Some(Mspt {
            average: total as f64 / ticks.nanos.len() as f64 / NANOS_PER_MILLI,
            max: max as f64 / NANOS_PER_MILLI,
        })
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
    fn averages_the_latest_tick_times_of_one_bot() {
        let meter = MsptMeter::default();
        let start = Instant::now();
        for _ in 0..MSPT_SAMPLES {
            meter.report_at(1, 90_000_000, start);
        }
        for _ in 0..MSPT_SAMPLES - 1 {
            meter.report_at(1, 10_000_000, start);
        }
        meter.report_at(1, 110_000_000, start);
        meter.report_at(2, 500_000_000, start);
        assert_eq!(
            meter.current_at(start),
            Some(Mspt {
                average: 11.0,
                max: 110.0
            })
        );
    }

    #[test]
    fn silent_tick_times_expire_and_another_bot_takes_over() {
        let meter = MsptMeter::default();
        let start = Instant::now();
        meter.report_at(1, 20_000_000, start);
        let later = start + OWNER_TIMEOUT + Duration::from_secs(1);
        assert_eq!(meter.current_at(later), None);
        meter.report_at(2, 30_000_000, later);
        assert_eq!(meter.current_at(later).map(|mspt| mspt.average), Some(30.0));
    }

    #[test]
    fn a_single_bot_owns_the_samples() {
        let meter = TpsMeter::default();
        let start = Instant::now();
        meter.report_at(1, 0, start);
        meter.report_at(2, 9999, start);
        for second in 1..=6u32 {
            meter.report_at(
                1,
                i64::from(second) * 20,
                start + Duration::from_secs(u64::from(second)),
            );
        }
        assert_eq!(meter.current_at(start + Duration::from_secs(6)), Some(20.0));
    }

    #[test]
    fn the_time_updates_sent_on_join_do_not_distort_the_rate() {
        let meter = TpsMeter::default();
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        meter.report_at(1, 96, at(0));
        meter.report_at(1, 96, at(0));
        meter.report_at(1, 99, at(320));
        for update in 1..=6u32 {
            meter.report_at(
                1,
                99 + i64::from(update) * 20,
                at(320 + u64::from(update) * 1000),
            );
        }
        assert_eq!(meter.current_at(at(6320)), Some(20.0));
    }

    #[test]
    fn a_short_window_reports_nothing() {
        let meter = TpsMeter::default();
        let start = Instant::now();
        for second in 0..4u32 {
            meter.report_at(
                1,
                i64::from(second) * 20,
                start + Duration::from_secs(u64::from(second)),
            );
        }
        assert_eq!(meter.current_at(start + Duration::from_secs(3)), None);
    }
}
