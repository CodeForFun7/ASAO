import { create } from "zustand";
import type {
  Correlation,
  DriveHealth,
  EventThresholds,
  HistoryResponse,
  Insight,
  MetricStats,
  RangeId,
  SessionRecord,
  TelemetryEvent,
  TelemetrySnapshot,
} from "../types/telemetry";
import {
  exportTelemetryReport,
  getDriveHealth,
  getTelemetryCorrelations,
  getTelemetryEvents,
  getTelemetryHistory,
  getTelemetryInsights,
  getTelemetrySessions,
  getTelemetrySnapshot,
  getTelemetryThresholds,
  setTelemetryThresholds,
  subscribeToTelemetrySnapshots,
} from "../services/telemetry";

/** The live chart buffer keeps the last 16 minutes of one-second readings (15 min plus slack). */
const RING_WINDOW_MS = 16 * 60_000;

export const RANGE_MS: Record<RangeId, number | null> = {
  "1m": 60_000,
  "5m": 5 * 60_000,
  "15m": 15 * 60_000,
  "1h": 60 * 60_000,
  "24h": 24 * 60 * 60_000,
  session: null,
};

export const RANGE_LABEL: Record<RangeId, string> = {
  "1m": "1 min",
  "5m": "5 min",
  "15m": "15 min",
  "1h": "1 hour",
  "24h": "24 hours",
  session: "Session",
};

/** Ranges short enough to be drawn from the live buffer without asking the backend. */
export function isLiveRange(range: RangeId): boolean {
  return range === "1m" || range === "5m" || range === "15m";
}

interface Ring {
  t: number[];
  v: Record<string, (number | null)[]>;
}

/** Mutable on purpose: it changes every second, and `liveVersion` tells hooks to re-read it. */
const ring: Ring = { t: [], v: {} };

function pushToRing(ts: number, metrics: Record<string, number | null>) {
  const len = ring.t.length;
  ring.t.push(ts);
  for (const key of Object.keys(metrics)) {
    if (!ring.v[key]) ring.v[key] = new Array<number | null>(len).fill(null);
  }
  for (const key of Object.keys(ring.v)) {
    ring.v[key].push(metrics[key] ?? null);
  }
  trimRing(ts);
}

function trimRing(now: number) {
  let drop = 0;
  while (drop < ring.t.length && ring.t[drop] < now - RING_WINDOW_MS) drop++;
  if (drop > 0) {
    ring.t.splice(0, drop);
    for (const key of Object.keys(ring.v)) ring.v[key].splice(0, drop);
  }
}

function seedRing(history: HistoryResponse) {
  ring.t = [...history.timestampsMs];
  ring.v = {};
  for (const [key, values] of Object.entries(history.series)) ring.v[key] = [...values];
}

export function readRing(): Ring {
  return ring;
}

interface TelemetryState {
  status: "loading" | "live" | "error";
  error: string | null;
  snapshot: TelemetrySnapshot | null;
  lastUpdateAt: number;
  liveVersion: number;

  range: RangeId;
  remote: HistoryResponse | null;
  remoteLoading: boolean;
  remoteError: string | null;

  events: TelemetryEvent[];
  insights: Insight[];
  correlations: Correlation[];
  sessions: SessionRecord[];
  thresholds: EventThresholds | null;
  driveHealth: DriveHealth[] | null;
  driveHealthLoading: boolean;
  driveHealthError: string | null;
  exportMessage: { kind: "ok" | "error"; text: string; path?: string } | null;

  initialize: () => Promise<() => void>;
  setRange: (range: RangeId) => void;
  refreshRemote: () => Promise<void>;
  refreshEvents: () => Promise<void>;
  refreshInsights: () => Promise<void>;
  refreshSessions: () => Promise<void>;
  loadDriveHealth: (force?: boolean) => Promise<void>;
  saveThresholds: (thresholds: EventThresholds) => Promise<void>;
  exportReport: (format: "json" | "csv") => Promise<string | null>;
}

function errorText(err: unknown, fallback: string): string {
  if (typeof err === "string" && err) return err;
  if (err instanceof Error && err.message) return err.message;
  return fallback;
}

export const useTelemetryStore = create<TelemetryState>((set, get) => ({
  status: "loading",
  error: null,
  snapshot: null,
  lastUpdateAt: 0,
  liveVersion: 0,

  range: "5m",
  remote: null,
  remoteLoading: false,
  remoteError: null,

  events: [],
  insights: [],
  correlations: [],
  sessions: [],
  thresholds: null,
  driveHealth: null,
  driveHealthLoading: false,
  driveHealthError: null,
  exportMessage: null,

  initialize: async () => {
    set({ status: get().snapshot ? "live" : "loading", error: null });
    let lastRevision = -1;
    let disposed = false;
    const timers: number[] = [];

    const apply = (snapshot: TelemetrySnapshot) => {
      if (disposed) return;
      pushToRing(snapshot.timestampMs, snapshot.metrics);
      set({
        snapshot,
        status: "live",
        error: null,
        lastUpdateAt: Date.now(),
        liveVersion: get().liveVersion + 1,
      });
      if (snapshot.eventRevision !== lastRevision) {
        lastRevision = snapshot.eventRevision;
        void get().refreshEvents();
        void get().refreshInsights();
      }
    };

    const unlisten = await subscribeToTelemetrySnapshots(apply);

    // Backfill the live buffer so charts are not empty after switching pages.
    try {
      const [history, snapshot] = await Promise.all([getTelemetryHistory("15m"), getTelemetrySnapshot()]);
      if (!disposed) {
        seedRing(history);
        if (snapshot) apply(snapshot);
        else set({ liveVersion: get().liveVersion + 1 });
      }
    } catch (err) {
      if (!get().snapshot) {
        set({ status: "error", error: errorText(err, "Telemetry is not available yet.") });
      }
    }

    void get().refreshEvents();
    void get().refreshInsights();
    void get().refreshSessions();
    void getTelemetryThresholds()
      .then((thresholds) => !disposed && set({ thresholds }))
      .catch(() => undefined);
    void getTelemetryCorrelations()
      .then((correlations) => !disposed && set({ correlations }))
      .catch(() => undefined);
    void get().loadDriveHealth(false);
    if (!isLiveRange(get().range)) void get().refreshRemote();

    // Slower panels refresh on their own timers. Nothing here polls the hardware.
    timers.push(window.setInterval(() => void get().refreshInsights(), 10_000));
    timers.push(
      window.setInterval(() => {
        void getTelemetryCorrelations()
          .then((correlations) => !disposed && set({ correlations }))
          .catch(() => undefined);
        void get().refreshSessions();
      }, 30_000)
    );
    timers.push(
      window.setInterval(() => {
        const { range } = get();
        if (!isLiveRange(range)) void get().refreshRemote();
      }, 10_000)
    );
    timers.push(window.setInterval(() => void get().loadDriveHealth(false), 5 * 60_000));

    return () => {
      disposed = true;
      unlisten();
      timers.forEach((id) => window.clearInterval(id));
    };
  },

  setRange: (range) => {
    set({ range, remoteError: null });
    if (!isLiveRange(range)) {
      set({ remote: null, remoteLoading: true });
      void get().refreshRemote();
    }
  },

  refreshRemote: async () => {
    const { range } = get();
    if (isLiveRange(range)) return;
    try {
      const remote = await getTelemetryHistory(range);
      // The user may have picked another range while this one was loading.
      if (get().range === range) set({ remote, remoteLoading: false, remoteError: null });
    } catch (err) {
      if (get().range === range) {
        set({ remoteLoading: false, remoteError: errorText(err, "History could not be loaded.") });
      }
    }
  },

  refreshEvents: async () => {
    try {
      set({ events: await getTelemetryEvents(200) });
    } catch {
      // The timeline keeps its last contents.
    }
  },

  refreshInsights: async () => {
    try {
      set({ insights: await getTelemetryInsights() });
    } catch {
      // Insights keep their last contents.
    }
  },

  refreshSessions: async () => {
    try {
      set({ sessions: await getTelemetrySessions(20) });
    } catch {
      // Sessions keep their last contents.
    }
  },

  loadDriveHealth: async (force = false) => {
    if (get().driveHealthLoading) return;
    set({ driveHealthLoading: true, driveHealthError: null });
    try {
      set({ driveHealth: await getDriveHealth(force), driveHealthLoading: false });
    } catch (err) {
      set({ driveHealthLoading: false, driveHealthError: errorText(err, "Drive health could not be read.") });
    }
  },

  saveThresholds: async (thresholds) => {
    set({ thresholds: await setTelemetryThresholds(thresholds) });
  },

  exportReport: async (format) => {
    try {
      const path = await exportTelemetryReport(get().range, format);
      set({ exportMessage: { kind: "ok", text: `Report saved as ${format.toUpperCase()}.`, path } });
      return path;
    } catch (err) {
      set({ exportMessage: { kind: "error", text: errorText(err, "The report could not be written.") } });
      return null;
    }
  },
}));

// -- Series for charts ----------------------------------------------------------------------------

export interface SeriesWindow {
  timestamps: number[];
  series: Record<string, (number | null)[]>;
  stats: Record<string, MetricStats>;
  /** True while a long range is still being loaded. */
  loading: boolean;
  error: string | null;
}

/** Same rule as the backend: first and last third of the window, 10% of the spread. */
export function trendOf(values: number[]): MetricStats["trend"] {
  if (values.length < 20) return null;
  const third = Math.floor(values.length / 3);
  const mean = (s: number[]) => s.reduce((a, b) => a + b, 0) / s.length;
  const first = mean(values.slice(0, third));
  const last = mean(values.slice(values.length - third));
  let lo = Infinity;
  let hi = -Infinity;
  for (const v of values) {
    if (v < lo) lo = v;
    if (v > hi) hi = v;
  }
  const spread = hi - lo;
  if (spread < 1e-9) return "steady";
  const tolerance = Math.max(spread * 0.1, Math.abs(first) * 0.03);
  const delta = last - first;
  return delta > tolerance ? "rising" : delta < -tolerance ? "falling" : "steady";
}

export function statsOf(timestamps: number[], values: (number | null)[]): MetricStats {
  let min = Infinity;
  let max = -Infinity;
  let sum = 0;
  let n = 0;
  let peakTs: number | null = null;
  let current: number | null = null;
  const present: number[] = [];
  for (let i = 0; i < values.length; i++) {
    const v = values[i];
    if (v === null || v === undefined || !Number.isFinite(v)) continue;
    if (v < min) min = v;
    if (v > max) {
      max = v;
      peakTs = timestamps[i] ?? null;
    }
    sum += v;
    n++;
    current = v;
    present.push(v);
  }
  if (n === 0) {
    return { current: null, min: null, max: null, avg: null, peakTimestampMs: null, samples: 0, trend: null };
  }
  return { current, min, max, avg: sum / n, peakTimestampMs: peakTs, samples: n, trend: trendOf(present) };
}

/** Window of the live buffer for a short range, with statistics from the real samples in it. */
export function liveWindow(range: RangeId, keys: string[]): SeriesWindow {
  const span = RANGE_MS[range] ?? RANGE_MS["15m"]!;
  const end = ring.t.length ? ring.t[ring.t.length - 1] : 0;
  const from = end - span;
  let start = 0;
  while (start < ring.t.length && ring.t[start] < from) start++;
  const timestamps = ring.t.slice(start);
  const series: Record<string, (number | null)[]> = {};
  const stats: Record<string, MetricStats> = {};
  for (const key of keys) {
    const col = ring.v[key];
    series[key] = col ? col.slice(start) : timestamps.map(() => null);
    stats[key] = statsOf(timestamps, series[key]);
  }
  return { timestamps, series, stats, loading: false, error: null };
}
