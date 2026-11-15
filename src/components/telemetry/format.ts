// Number formatting for the Telemetry page. Every formatter takes null for "not available".
import type { StrainClass } from "../../types/telemetry";

export const NA = "N/A";

const KIB = 1024;
const MIB = KIB * 1024;
const GIB = MIB * 1024;
const TIB = GIB * 1024;

export function fmtPercent(value: number | null | undefined, digits = 0): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return NA;
  return `${value.toFixed(digits)}%`;
}

export function fmtNumber(value: number | null | undefined, digits = 0, unit = ""): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return NA;
  return `${value.toFixed(digits)}${unit ? ` ${unit}` : ""}`;
}

/** Binary sizes, the way Windows shows them. */
export function fmtBytes(bytes: number | null | undefined, digits?: number): string {
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes)) return NA;
  const abs = Math.abs(bytes);
  if (abs >= TIB) return `${(bytes / TIB).toFixed(digits ?? 2)} TB`;
  if (abs >= GIB) return `${(bytes / GIB).toFixed(digits ?? 1)} GB`;
  if (abs >= MIB) return `${(bytes / MIB).toFixed(digits ?? 0)} MB`;
  if (abs >= KIB) return `${(bytes / KIB).toFixed(0)} KB`;
  return `${Math.round(bytes)} B`;
}

/** Throughput in MB/s, with a finer unit below 1 MB/s. */
export function fmtRate(bytesPerSec: number | null | undefined): string {
  if (bytesPerSec === null || bytesPerSec === undefined || !Number.isFinite(bytesPerSec)) return NA;
  if (bytesPerSec >= MIB) return `${(bytesPerSec / MIB).toFixed(bytesPerSec >= 100 * MIB ? 0 : 1)} MB/s`;
  if (bytesPerSec >= KIB) return `${(bytesPerSec / KIB).toFixed(0)} KB/s`;
  return `${Math.round(bytesPerSec)} B/s`;
}

/** Link speeds are quoted in bits per second. */
export function fmtLinkSpeed(bps: number | null | undefined): string {
  if (bps === null || bps === undefined || !Number.isFinite(bps) || bps <= 0) return NA;
  if (bps >= 1e9) return `${(bps / 1e9).toFixed(bps % 1e9 === 0 ? 0 : 1)} Gbps`;
  return `${Math.round(bps / 1e6)} Mbps`;
}

export function fmtMhz(mhz: number | null | undefined): string {
  if (mhz === null || mhz === undefined || !Number.isFinite(mhz)) return NA;
  return mhz >= 1000 ? `${(mhz / 1000).toFixed(2)} GHz` : `${Math.round(mhz)} MHz`;
}

export function fmtTemp(c: number | null | undefined): string {
  if (c === null || c === undefined || !Number.isFinite(c)) return NA;
  return `${c.toFixed(0)}\u00B0C`;
}

export function fmtWatts(w: number | null | undefined, digits = 1): string {
  if (w === null || w === undefined || !Number.isFinite(w)) return NA;
  return `${w.toFixed(digits)} W`;
}

export function fmtMs(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms)) return NA;
  return ms >= 100 ? `${ms.toFixed(0)} ms` : `${ms.toFixed(1)} ms`;
}

export function fmtCount(n: number | null | undefined): string {
  if (n === null || n === undefined || !Number.isFinite(n)) return NA;
  return Math.round(n).toLocaleString();
}

export function fmtDuration(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds)) return NA;
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${s % 60}s`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h}h ${m % 60}m`;
  return `${Math.floor(h / 24)}d ${h % 24}h`;
}

export function fmtClock(ts: number, withSeconds = true): string {
  const d = new Date(ts);
  return d.toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    ...(withSeconds ? { second: "2-digit" } : {}),
  });
}

export function fmtDateTime(ts: number): string {
  return new Date(ts).toLocaleString([], {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function titleCase(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

// -- Status colors ---------------------------------------------------------------------------------
// Semantic colors come from the app theme.
export const HEALTHY = "var(--color-lunar-healthy)";
export const WARNING = "var(--color-lunar-warning)";
export const CRITICAL = "var(--color-lunar-critical)";

export type Tone = "good" | "warn" | "bad" | "neutral";

export const TONE_COLOR: Record<Tone, string> = {
  good: HEALTHY,
  warn: WARNING,
  bad: CRITICAL,
  neutral: "var(--tel-muted)",
};

/** Tone for a load percentage. */
export function loadTone(percent: number | null | undefined, warn = 70, bad = 90): Tone {
  if (percent === null || percent === undefined) return "neutral";
  if (percent >= bad) return "bad";
  if (percent >= warn) return "warn";
  return "good";
}

export function strainTone(cls: StrainClass | undefined): Tone {
  switch (cls) {
    case "healthy":
      return "good";
    case "moderate":
      return "warn";
    case "high":
    case "critical":
      return "bad";
    default:
      return "neutral";
  }
}

export function strainColor(cls: StrainClass | undefined, score?: number): string {
  if (cls === "critical") return CRITICAL;
  if (cls === "high") return CRITICAL;
  if (cls === "moderate") return WARNING;
  if (cls === "healthy") return HEALTHY;
  return score === undefined ? "var(--tel-muted)" : HEALTHY;
}

export function tempTone(c: number | null | undefined, warn: number | null, critical: number | null): Tone {
  if (c === null || c === undefined) return "neutral";
  if (critical !== null && c >= critical) return "bad";
  if (warn !== null && c >= warn) return "warn";
  return "good";
}
