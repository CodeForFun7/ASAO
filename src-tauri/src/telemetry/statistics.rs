//! Minimum, maximum, average, peak time and trend, always computed from real samples.

use std::collections::VecDeque;

use super::model::MetricStats;

/// Samples used to judge the trend of a running statistic (about the last 90 seconds).
const TREND_WINDOW: usize = 90;
/// Fewest samples needed before a trend is reported.
const TREND_MIN_SAMPLES: usize = 20;

/// Statistics that update one sample at a time, without keeping every sample.
#[derive(Debug, Clone, Default)]
pub struct RunningStats {
    count: u64,
    sum: f64,
    min: f64,
    max: f64,
    peak_ts: u64,
    current: f64,
    recent: VecDeque<f64>,
}

impl RunningStats {
    pub fn push(&mut self, ts_ms: u64, value: f64) {
        if !value.is_finite() {
            return;
        }
        if self.count == 0 {
            self.min = value;
            self.max = value;
            self.peak_ts = ts_ms;
        } else {
            self.min = self.min.min(value);
            if value > self.max {
                self.max = value;
                self.peak_ts = ts_ms;
            }
        }
        self.count += 1;
        self.sum += value;
        self.current = value;
        self.recent.push_back(value);
        while self.recent.len() > TREND_WINDOW {
            self.recent.pop_front();
        }
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn avg(&self) -> Option<f64> {
        (self.count > 0).then(|| self.sum / self.count as f64)
    }

    pub fn max(&self) -> Option<f64> {
        (self.count > 0).then_some(self.max)
    }

    pub fn to_stats(&self) -> MetricStats {
        if self.count == 0 {
            return MetricStats::default();
        }
        let recent: Vec<f64> = self.recent.iter().copied().collect();
        MetricStats {
            current: Some(self.current),
            min: Some(self.min),
            max: Some(self.max),
            avg: Some(self.sum / self.count as f64),
            peak_timestamp_ms: Some(self.peak_ts),
            samples: self.count,
            trend: trend(&recent).map(str::to_string),
        }
    }
}

/// Statistics of a window of aligned timestamps and values. Missing readings are skipped.
pub fn window_stats(timestamps_ms: &[u64], values: &[Option<f64>]) -> MetricStats {
    let mut running = RunningStats::default();
    let mut all = Vec::with_capacity(values.len());
    for (ts, v) in timestamps_ms.iter().zip(values) {
        if let Some(v) = v.filter(|v| v.is_finite()) {
            running.push(*ts, v);
            all.push(v);
        }
    }
    let mut stats = running.to_stats();
    // The trend of a window looks at the whole window, not only its last 90 samples.
    stats.trend = trend(&all).map(str::to_string);
    stats
}

/// "rising", "falling" or "steady", comparing the first and last third of the values.
/// A change smaller than 10% of the spread, or 3% of the level, counts as steady.
pub fn trend(values: &[f64]) -> Option<&'static str> {
    if values.len() < TREND_MIN_SAMPLES {
        return None;
    }
    let third = values.len() / 3;
    let mean = |s: &[f64]| s.iter().sum::<f64>() / s.len() as f64;
    let first = mean(&values[..third]);
    let last = mean(&values[values.len() - third..]);
    let (lo, hi) = values
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let spread = hi - lo;
    if spread < 1e-9 {
        return Some("steady");
    }
    let tolerance = (spread * 0.10).max(first.abs() * 0.03);
    let delta = last - first;
    Some(if delta > tolerance {
        "rising"
    } else if delta < -tolerance {
        "falling"
    } else {
        "steady"
    })
}

/// Pearson correlation of two aligned series, using only the points where both have a reading.
pub fn pearson(a: &[Option<f64>], b: &[Option<f64>]) -> Option<(f64, usize)> {
    let pairs: Vec<(f64, f64)> = a
        .iter()
        .zip(b)
        .filter_map(|(x, y)| Some(((*x)?, (*y)?)))
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    let n = pairs.len();
    if n < 30 {
        return None;
    }
    let mean_x = pairs.iter().map(|p| p.0).sum::<f64>() / n as f64;
    let mean_y = pairs.iter().map(|p| p.1).sum::<f64>() / n as f64;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in &pairs {
        let (dx, dy) = (x - mean_x, y - mean_y);
        sxy += dx * dy;
        sxx += dx * dx;
        syy += dy * dy;
    }
    // A series that never changes has no correlation with anything.
    if sxx < 1e-9 || syy < 1e-9 {
        return None;
    }
    Some(((sxy / (sxx.sqrt() * syy.sqrt())).clamp(-1.0, 1.0), n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_stats_track_min_max_avg_and_peak_time() {
        let mut s = RunningStats::default();
        for (i, v) in [10.0, 40.0, 20.0, 5.0].iter().enumerate() {
            s.push(1000 + i as u64, *v);
        }
        let out = s.to_stats();
        assert_eq!(out.min, Some(5.0));
        assert_eq!(out.max, Some(40.0));
        assert_eq!(out.avg, Some(18.75));
        assert_eq!(out.peak_timestamp_ms, Some(1001));
        assert_eq!(out.current, Some(5.0));
        assert_eq!(out.samples, 4);
    }

    #[test]
    fn window_stats_skip_missing_readings() {
        let ts = [1, 2, 3, 4];
        let vals = [Some(2.0), None, Some(6.0), None];
        let s = window_stats(&ts, &vals);
        assert_eq!(s.samples, 2);
        assert_eq!(s.avg, Some(4.0));
        assert_eq!(s.current, Some(6.0));
    }

    #[test]
    fn trend_needs_enough_samples_and_ignores_noise() {
        assert_eq!(trend(&[1.0; 5]), None);
        assert_eq!(trend(&[50.0; 40]), Some("steady"));
        let rising: Vec<f64> = (0..60).map(|i| i as f64).collect();
        assert_eq!(trend(&rising), Some("rising"));
        let falling: Vec<f64> = (0..60).map(|i| 100.0 - i as f64).collect();
        assert_eq!(trend(&falling), Some("falling"));
        let noisy: Vec<f64> = (0..60).map(|i| 50.0 + if i % 2 == 0 { 0.5 } else { -0.5 }).collect();
        assert_eq!(trend(&noisy), Some("steady"));
    }

    #[test]
    fn pearson_detects_linear_relationships() {
        let a: Vec<Option<f64>> = (0..50).map(|i| Some(i as f64)).collect();
        let b: Vec<Option<f64>> = (0..50).map(|i| Some(2.0 * i as f64 + 3.0)).collect();
        let c: Vec<Option<f64>> = (0..50).map(|i| Some(-(i as f64))).collect();
        let flat: Vec<Option<f64>> = vec![Some(1.0); 50];
        assert!((pearson(&a, &b).unwrap().0 - 1.0).abs() < 1e-9);
        assert!((pearson(&a, &c).unwrap().0 + 1.0).abs() < 1e-9);
        assert!(pearson(&a, &flat).is_none());
    }
}
