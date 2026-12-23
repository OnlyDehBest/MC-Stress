const SUSTAINED: u32 = 12;
const MIN_TPS: f64 = 18.0;
const LATENCY_MARGIN: u64 = 60;

#[derive(Default)]
pub struct BreakingPoint {
    pub at_bots: Option<usize>,
    baseline_latency: Option<u64>,
    peak: usize,
    streak: u32,
    streak_started_at: usize,
}

impl BreakingPoint {
    pub fn observe(
        &mut self,
        connected: usize,
        dispatched: usize,
        lost: usize,
        tps: Option<f64>,
        latency: Option<u64>,
    ) -> Option<String> {
        if self.at_bots.is_some() {
            return None;
        }
        self.peak = self.peak.max(connected);
        if self.peak > 0 && lost >= (dispatched / 20).max(3) {
            self.at_bots = Some(connected);
            return Some(format!(
                "Breaking point ~{connected} bots: {lost} bots were kicked or lost."
            ));
        }
        if connected == 0 {
            return None;
        }
        let baseline = latency.map(|value| *self.baseline_latency.get_or_insert(value));
        let slow_ticks = tps.is_some_and(|value| value < MIN_TPS);
        let slow_network = latency
            .zip(baseline)
            .is_some_and(|(value, base)| value > base * 2 + LATENCY_MARGIN);
        if !slow_ticks && !slow_network {
            self.streak = 0;
            return None;
        }
        if self.streak == 0 {
            self.streak_started_at = connected;
        }
        self.streak += 1;
        if self.streak < SUSTAINED {
            return None;
        }
        self.at_bots = Some(self.streak_started_at);
        let cause = match tps {
            Some(value) if slow_ticks => format!("server at {value:.1} TPS"),
            _ => format!("ping {}ms", latency.unwrap_or_default()),
        };
        Some(format!(
            "Breaking point ~{} bots: {cause}.",
            self.streak_started_at
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_sustained_low_tps() {
        let mut point = BreakingPoint::default();
        assert!(point.observe(50, 50, 0, Some(12.0), Some(5)).is_none());
        assert!(point.observe(60, 60, 0, Some(20.0), Some(5)).is_none());
        for step in 0..SUSTAINED - 1 {
            let bots = 70 + step as usize;
            assert!(point.observe(bots, bots, 0, Some(15.0), Some(5)).is_none());
        }
        assert!(point.observe(90, 90, 0, Some(15.0), Some(5)).is_some());
        assert_eq!(point.at_bots, Some(70));
    }

    #[test]
    fn one_stall_that_leaves_the_tps_window_is_not_a_breaking_point() {
        let mut point = BreakingPoint::default();
        for _ in 0..10 {
            assert!(point.observe(5, 5, 0, Some(12.5), Some(5)).is_none());
        }
        assert!(point.observe(10, 10, 0, Some(20.0), Some(5)).is_none());
        assert_eq!(point.at_bots, None);
    }

    #[test]
    fn a_server_that_refuses_every_join_has_no_breaking_point() {
        let mut point = BreakingPoint::default();
        assert!(point.observe(0, 50, 50, None, Some(5)).is_none());
    }

    #[test]
    fn mass_kicks_count_even_with_healthy_ticks() {
        let mut point = BreakingPoint::default();
        assert!(point.observe(98, 100, 2, Some(20.0), None).is_none());
        assert!(point.observe(95, 100, 5, Some(20.0), None).is_some());
    }
}
