import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  Correlation,
  DriveHealth,
  EventThresholds,
  HistoryResponse,
  Insight,
  RangeId,
  SessionRecord,
  TelemetryEvent,
  TelemetrySnapshot,
} from "../types/telemetry";

export const TELEMETRY_EVENT = "telemetry:snapshot";

export function getTelemetrySnapshot(): Promise<TelemetrySnapshot | null> {
  return invoke<TelemetrySnapshot | null>("telemetry_get_snapshot");
}

export function getTelemetryHistory(range: RangeId): Promise<HistoryResponse> {
  return invoke<HistoryResponse>("telemetry_get_history", { range });
}

export function getTelemetryEvents(limit = 100): Promise<TelemetryEvent[]> {
  return invoke<TelemetryEvent[]>("telemetry_get_events", { limit });
}

export function getTelemetryInsights(): Promise<Insight[]> {
  return invoke<Insight[]>("telemetry_get_insights");
}

export function getTelemetryCorrelations(): Promise<Correlation[]> {
  return invoke<Correlation[]>("telemetry_get_correlations");
}

export function getTelemetrySessions(limit = 20): Promise<SessionRecord[]> {
  return invoke<SessionRecord[]>("telemetry_get_sessions", { limit });
}

export function getTelemetryThresholds(): Promise<EventThresholds> {
  return invoke<EventThresholds>("telemetry_get_thresholds");
}

export function setTelemetryThresholds(thresholds: EventThresholds): Promise<EventThresholds> {
  return invoke<EventThresholds>("telemetry_set_thresholds", { thresholds });
}

export function getDriveHealth(force = false): Promise<DriveHealth[]> {
  return invoke<DriveHealth[]>("telemetry_get_drive_health", { force });
}

/** Writes a report file and resolves to its full path. */
export function exportTelemetryReport(range: RangeId, format: "json" | "csv"): Promise<string> {
  return invoke<string>("telemetry_export_report", { range, format });
}

export async function subscribeToTelemetrySnapshots(
  onSnapshot: (snapshot: TelemetrySnapshot) => void
): Promise<UnlistenFn> {
  return listen<TelemetrySnapshot>(TELEMETRY_EVENT, (event) => onSnapshot(event.payload));
}
