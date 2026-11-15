//! Folds one-second samples into one-minute aggregates for the SQLite history.
//!
//! A row holds the average, minimum, maximum and sample count of one metric over one minute, so
//! peaks survive even though only 1,440 rows per metric are kept per day.

use std::collections::HashMap;

use crate::db::telemetry::AggregateRow;

pub const MINUTE_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy)]
pub struct Acc {
    pub sum: f64,
    pub n: u32,
    pub min: f64,
    pub max: f64,
}

impl Acc {
    pub fn new(value: f64) -> Self {
        Self { sum: value, n: 1, min: value, max: value }
    }

    pub fn add(&mut self, value: f64) {
        self.sum += value;
        self.n += 1;
        self.min = self.min.min(value);
        self.max = self.max.max(value);
    }

    /// Merges an aggregate of `n` samples whose average is `avg`.
    pub fn merge(&mut self, avg: f64, min: f64, max: f64, n: u32) {
        self.sum += avg * n as f64;
        self.n += n;
        self.min = self.min.min(min);
        self.max = self.max.max(max);
    }

    pub fn from_aggregate(avg: f64, min: f64, max: f64, n: u32) -> Self {
        Self { sum: avg * n as f64, n, min, max }
    }

    pub fn avg(&self) -> f64 {
        if self.n == 0 {
            0.0
        } else {
            self.sum / self.n as f64
        }
    }
}

#[derive(Default)]
pub struct MinuteAggregator {
    minute_start: Option<u64>,
    acc: HashMap<String, Acc>,
}

impl MinuteAggregator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one second of readings. Returns the rows of the previous minute when this sample
    /// starts a new one.
    pub fn add(&mut self, ts_ms: u64, values: &[(String, Option<f64>)]) -> Vec<AggregateRow> {
        let minute = ts_ms / MINUTE_MS * MINUTE_MS;
        let finished = match self.minute_start {
            Some(m) if m != minute => self.take(),
            _ => Vec::new(),
        };
        self.minute_start = Some(minute);
        for (key, value) in values {
            let Some(v) = value.filter(|v| v.is_finite()) else { continue };
            self.acc
                .entry(key.clone())
                .and_modify(|a| a.add(v))
                .or_insert_with(|| Acc::new(v));
        }
        finished
    }

    /// Rows of the minute in progress, for shutdown. Returns nothing when no sample arrived.
    pub fn flush(&mut self) -> Vec<AggregateRow> {
        self.take()
    }

    fn take(&mut self) -> Vec<AggregateRow> {
        let Some(ts) = self.minute_start else { return Vec::new() };
        self.acc
            .drain()
            .map(|(key, a)| AggregateRow { ts, key, avg: a.avg(), min: a.min, max: a.max, n: a.n })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vals(v: f64) -> Vec<(String, Option<f64>)> {
        vec![("cpu.usage".to_string(), Some(v)), ("gpu.usage".to_string(), None)]
    }

    #[test]
    fn a_minute_is_released_when_the_next_one_starts() {
        let mut agg = MinuteAggregator::new();
        assert!(agg.add(60_000, &vals(10.0)).is_empty());
        assert!(agg.add(90_000, &vals(30.0)).is_empty());
        let rows = agg.add(120_000, &vals(50.0));
        assert_eq!(rows.len(), 1, "unavailable metrics are not stored");
        let r = &rows[0];
        assert_eq!((r.ts, r.n), (60_000, 2));
        assert_eq!((r.avg, r.min, r.max), (20.0, 10.0, 30.0));
    }

    #[test]
    fn flush_returns_the_minute_in_progress_once() {
        let mut agg = MinuteAggregator::new();
        agg.add(5_000, &vals(7.0));
        assert_eq!(agg.flush().len(), 1);
        assert!(agg.flush().is_empty());
    }

    #[test]
    fn acc_merges_aggregates_by_weight() {
        let mut a = Acc::from_aggregate(10.0, 5.0, 15.0, 60);
        a.merge(20.0, 1.0, 40.0, 60);
        assert_eq!(a.avg(), 15.0);
        assert_eq!((a.min, a.max, a.n), (1.0, 40.0, 120));
    }
}
