import { useMemo } from "react";
import type { RangeId } from "../../types/telemetry";
import { isLiveRange, liveWindow, statsOf, useTelemetryStore, type SeriesWindow } from "../../stores/telemetry-store";

/**
 * Readings of the given metrics over the selected range. Short ranges come from the live buffer
 * that the one-second snapshots fill. Longer ranges come from the backend history (memory plus
 * SQLite) and refresh on a timer. `override` pins a chart to its own range.
 */
export function useSeries(keys: string[], override?: RangeId): SeriesWindow {
  const selected = useTelemetryStore((s) => s.range);
  const range = override ?? selected;
  const live = isLiveRange(range);
  const version = useTelemetryStore((s) => (live ? s.liveVersion : 0));
  const remote = useTelemetryStore((s) => s.remote);
  const loading = useTelemetryStore((s) => s.remoteLoading);
  const error = useTelemetryStore((s) => s.remoteError);
  const signature = keys.join("|");

  return useMemo<SeriesWindow>(() => {
    const wanted = signature.split("|").filter(Boolean);
    if (live) return liveWindow(range, wanted);
    if (!remote || remote.range !== range) {
      return { timestamps: [], series: {}, stats: {}, loading: true, error };
    }
    const series: SeriesWindow["series"] = {};
    const stats: SeriesWindow["stats"] = {};
    for (const key of wanted) {
      series[key] = remote.series[key] ?? remote.timestampsMs.map(() => null);
      stats[key] =
        remote.stats[key] ?? { current: null, min: null, max: null, avg: null, peakTimestampMs: null, samples: 0, trend: null };
    }
    return { timestamps: remote.timestampsMs, series, stats, loading, error };
    // `version` re-reads the live buffer once per snapshot.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [live, range, version, remote, loading, error, signature]);
}

/** Last `seconds` of one metric for a sparkline, always from the live buffer. */
export function useSparkline(key: string, seconds = 60): (number | null)[] {
  const version = useTelemetryStore((s) => s.liveVersion);
  return useMemo(() => {
    const w = liveWindow("1m", [key]);
    const values = w.series[key] ?? [];
    return seconds >= values.length ? values : values.slice(values.length - seconds);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, seconds, version]);
}

/**
 * A new series computed point by point from one that is already loaded, with its own statistics
 * from the derived values (for example the charge and discharge halves of a signed power reading).
 */
export function deriveSeries(
  window: SeriesWindow,
  from: string,
  to: string,
  map: (value: number) => number | null
): SeriesWindow {
  const values = (window.series[from] ?? []).map((v) => (v === null ? null : map(v)));
  return {
    ...window,
    series: { ...window.series, [to]: values },
    stats: { ...window.stats, [to]: statsOf(window.timestamps, values) },
  };
}