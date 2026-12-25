//! Exponentially weighted moving-average speed meter.

use std::time::{Duration, Instant};

/// Smoothing time constant.
const TAU: f64 = 2.0;
/// How much measuring passes before a rate is believed (1.0). The first sample of a download
/// is its wildest: 32 connections land their first buffers inside one tick, and the rate
/// computed from that one interval read as 999 MB/s on the 0.9 phone — with an ETA of a
/// second that jumped the moment after. Until this much time AND a second sample are seen,
/// the rate is 0 (the UI shows the percent and "—" for the speed, never an impossible number).
const SETTLE: Duration = Duration::from_millis(1000);

/// Tracks a monotonically increasing byte counter and reports a smoothed rate.
#[derive(Debug, Clone, Default)]
pub(crate) struct SpeedMeter {
    rate: f64,
    last_total: u64,
    last: Option<Instant>,
    /// The first reading: when measurement started and what the counter was then.
    first: Option<(Instant, u64)>,
    /// Samples taken so far.
    samples: u32,
}

impl SpeedMeter {
    /// Feeds the current counter value; returns the smoothed rate in bytes/s. 0 until the
    /// measurement has settled ([`SETTLE`] and a second sample); then the average over the
    /// whole measured span — never one wild interval — and the moving average after that.
    pub(crate) fn update(&mut self, total: u64, now: Instant) -> u64 {
        self.samples += 1;
        match self.last {
            None => {
                self.last = Some(now);
                self.last_total = total;
                self.first = Some((now, total));
            }
            Some(last) => {
                let dt = now.saturating_duration_since(last);
                if dt >= Duration::from_millis(50) {
                    let (first_at, first_total) = self.first.unwrap_or((last, self.last_total));
                    let span = now.saturating_duration_since(first_at);
                    if span >= SETTLE && self.samples >= 2 {
                        if self.rate == 0.0 {
                            // The first believed rate: the average since measuring began.
                            self.rate = total.saturating_sub(first_total) as f64 / span.as_secs_f64();
                        } else {
                            let inst =
                                total.saturating_sub(self.last_total) as f64 / dt.as_secs_f64();
                            let alpha = 1.0 - (-dt.as_secs_f64() / TAU).exp();
                            self.rate += alpha * (inst - self.rate);
                        }
                    }
                    self.last = Some(now);
                    self.last_total = total;
                }
            }
        }
        self.rate.max(0.0) as u64
    }

    /// Last computed rate.
    pub(crate) fn rate(&self) -> u64 {
        self.rate.max(0.0) as u64
    }

    /// Restarts measurement from `total`.
    #[cfg(test)]
    pub(crate) fn reset(&mut self, total: u64, now: Instant) {
        self.rate = 0.0;
        self.last_total = total;
        self.last = Some(now);
        self.first = Some((now, total));
        self.samples = 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converges_to_steady_rate() {
        let mut m = SpeedMeter::default();
        let t0 = Instant::now();
        let mut total = 0u64;
        for i in 1..=40u64 {
            total += 250_000; // 1 MB/s at 250 ms ticks
            m.update(total, t0 + Duration::from_millis(250 * i));
        }
        let r = m.rate() as f64;
        assert!((r - 1_000_000.0).abs() < 20_000.0, "{r}");
        // Drops toward zero when idle.
        for i in 41..=80u64 {
            m.update(total, t0 + Duration::from_millis(250 * i));
        }
        assert!(m.rate() < 50_000);
    }

    #[test]
    fn a_first_burst_never_shows_as_the_speed() {
        // The 0.9 phone: 32 connections, "999 MB/s" the moment a download began. Here the
        // first 250 ms delivers 48 MB (192 MB/s raw), then the link's real 4 MB/s.
        let mut m = SpeedMeter::default();
        let t0 = Instant::now();
        assert_eq!(m.update(0, t0), 0, "nothing is shown before anything was measured");
        assert_eq!(m.update(48_000_000, t0 + Duration::from_millis(250)), 0, "the burst is not a speed");
        assert_eq!(m.update(49_000_000, t0 + Duration::from_millis(500)), 0);
        assert_eq!(m.update(50_000_000, t0 + Duration::from_millis(750)), 0);
        // One second in: the average over that whole second, well under what 250 ms suggested.
        let settled = m.update(51_000_000, t0 + Duration::from_millis(1000));
        assert!(settled > 0 && settled < 60_000_000, "the first shown rate is the second's average: {settled}");
        // Then it eases toward the link's real rate; it never jumps back up.
        let mut prev = settled;
        let mut total = 51_000_000;
        for i in 1..=40u64 {
            total += 1_000_000; // 4 MB/s at 250 ms ticks
            let r = m.update(total, t0 + Duration::from_millis(1000 + 250 * i));
            assert!(r <= prev, "the rate only comes down from the burst's average: {r} after {prev}");
            prev = r;
        }
        assert!((prev as f64 - 4_000_000.0).abs() < 400_000.0, "eased to the real rate: {prev}");
    }

    #[test]
    fn a_rate_appears_exactly_once_the_measurement_has_settled() {
        // A steady link from the first byte: the person waits one second, no longer, to see a
        // speed — and it is the right one at once.
        let mut m = SpeedMeter::default();
        let t0 = Instant::now();
        m.update(0, t0);
        for i in 1..4u64 {
            assert_eq!(m.update(1_000_000 * i, t0 + Duration::from_millis(250 * i)), 0);
        }
        let r = m.update(4_000_000, t0 + Duration::from_millis(1000));
        assert!((r as f64 - 4_000_000.0).abs() < 1.0, "{r}");
    }
}
