//! SQLite persistence.
//!
//! - `connection`: opens the database file and owns the shared connection.
//! - `migrations`: versioned schema (tracked with `PRAGMA user_version`).
//! - `scan_cache`: stores the result of every Startup, Storage, Leftover and Unused apps run.
//! - `scan_diff`: compares two stored runs of the same kind (what got better or worse).
//! - `telemetry`: system telemetry history (per-minute and per-hour aggregates, events, sessions).

pub mod audit_log;
pub mod connection;
pub mod migrations;
pub mod scan_cache;
pub mod scan_diff;
pub mod telemetry;

pub use audit_log::AuditLog;
pub use connection::Database;
pub use scan_cache::{CachedRun, RunSummary, ScanCache, ScanKind};
pub use telemetry::{InMemoryTelemetryBuffer, TelemetryRepository, TelemetryStore, SQLITE_SCHEMA_DDL};
