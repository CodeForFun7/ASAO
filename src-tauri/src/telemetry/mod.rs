//! System telemetry: one engine that turns the shared one-second monitoring loop into the
//! Telemetry page's live data, history, statistics, events and insights.
//!
//! - `engine`: the shared engine; assembles snapshots and owns state and persistence.
//! - `sampler`: telemetry-only collectors (fast ones in the loop, slow ones on their own thread).
//! - `history`: in-memory ring buffer and range queries over memory plus SQLite.
//! - `aggregator`: one-second samples to one-minute rows for SQLite.
//! - `statistics`: minimum, maximum, average, peak time, trend, correlation.
//! - `strain`: explains the existing System Strain score, adds context and finds bottlenecks.
//! - `events`: sustained-condition event rules.
//! - `insights`: explanations and recommendations written from the readings.
//! - `health`: drive health on demand.
//! - `report`: JSON and CSV export.
pub mod aggregator;
pub mod engine;
pub mod events;
pub mod health;
pub mod history;
pub mod insights;
pub mod model;
pub mod report;
pub mod sampler;
pub mod statistics;
pub mod strain;

pub use engine::TelemetryEngine;
