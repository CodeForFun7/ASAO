import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { MetricStats } from "../../types/telemetry";
import type { SeriesWindow } from "../../stores/telemetry-store";
import { RANGE_MS, useTelemetryStore, isLiveRange } from "../../stores/telemetry-store";
import {
  NA,
  fmtBytes,
  fmtClock,
  fmtDateTime,
  fmtMhz,
  fmtMs,
  fmtNumber,
  fmtPercent,
  fmtRate,
  fmtTemp,
  fmtWatts,
} from "./format";

export type Unit = "percent" | "rate" | "bytes" | "mhz" | "celsius" | "watts" | "ms" | "count";

export interface SeriesDef {
  key: string;
  label: string;
  color: string;
  /** Dashed lines separate the second series of a pair (write, upload). */
  dashed?: boolean;
  unit: Unit;
  /** Series in the same group share one scale. Defaults to the unit. */
  group?: string;
  /** Fixes the top of the scale, e.g. a total memory size. */
  max?: number;
}

export function formatUnit(unit: Unit, v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return NA;
  switch (unit) {
    case "percent":
      return fmtPercent(v, v < 10 && v > 0 ? 1 : 0);
    case "rate":
      return fmtRate(v);
    case "bytes":
      return fmtBytes(v);
    case "mhz":
      return fmtMhz(v);
    case "celsius":
      return fmtTemp(v);
    case "watts":
      return fmtWatts(v);
    case "ms":
      return fmtMs(v);
    default:
      return fmtNumber(v, v < 10 ? 1 : 0);
  }
}

// -- Hooks -----------------------------------------------------------------------------------------

export function useElementWidth<T extends HTMLElement>() {
  // A callback ref, because a chart's host element can appear after the first render
  // (while data is loading it shows a placeholder instead).
  const [el, setEl] = useState<T | null>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    if (!el) return;
    const update = () => {
      const w = Math.round(el.getBoundingClientRect().width);
      setWidth((prev) => (Math.abs(prev - w) < 2 ? prev : w));
    };
    update();
    const obs = new ResizeObserver(update);
    obs.observe(el);
    return () => obs.disconnect();
  }, [el]);
  const ref = useCallback((node: T | null) => setEl(node), []);
  return [ref, width] as const;
}
function prefersReducedMotion(): boolean {
  return typeof window !== "undefined" && window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
}

// -- Scales ----------------------------------------------------------------------------------------

const groupOf = (s: SeriesDef): string => s.group ?? s.unit;

function niceCeil(v: number): number {
  if (!(v > 0)) return 1;
  const exp = Math.pow(10, Math.floor(Math.log10(v)));
  const f = v / exp;
  const nice = f <= 1 ? 1 : f <= 2 ? 2 : f <= 2.5 ? 2.5 : f <= 5 ? 5 : 10;
  return nice * exp;
}

/** Top of the scale for a unit group: fixed for percentages, 10% above the peak otherwise. */
function scaleTop(unit: Unit, values: number[], fixed?: number): number {
  if (fixed !== undefined && fixed > 0) return fixed;
  if (unit === "percent") return 100;
  const peak = values.length ? Math.max(...values) : 0;
  const floor: Partial<Record<Unit, number>> = { rate: 1024 * 1024, mhz: 1000, celsius: 100, watts: 10, ms: 5, bytes: 1, count: 10 };
  return niceCeil(Math.max(peak * 1.1, floor[unit] ?? 1));
}

function monotonePath(points: { x: number; y: number }[]): string {
  if (points.length === 0) return "";
  if (points.length === 1) return `M ${points[0].x.toFixed(1)} ${points[0].y.toFixed(1)}`;
  const n = points.length;
  const dx: number[] = [];
  const slope: number[] = [];
  for (let i = 0; i < n - 1; i++) {
    dx.push(points[i + 1].x - points[i].x);
    slope.push(dx[i] === 0 ? 0 : (points[i + 1].y - points[i].y) / dx[i]);
  }
  const tangent: number[] = [slope[0]];
  for (let i = 1; i < n - 1; i++) {
    tangent.push(slope[i - 1] * slope[i] <= 0 ? 0 : (slope[i - 1] + slope[i]) / 2);
  }
  tangent.push(slope[n - 2]);
  for (let i = 0; i < n - 1; i++) {
    if (slope[i] === 0) {
      tangent[i] = 0;
      tangent[i + 1] = 0;
      continue;
    }
    const a = tangent[i] / slope[i];
    const b = tangent[i + 1] / slope[i];
    const h = Math.hypot(a, b);
    if (h > 3) {
      const t = 3 / h;
      tangent[i] = t * a * slope[i];
      tangent[i + 1] = t * b * slope[i];
    }
  }
  let d = `M ${points[0].x.toFixed(1)} ${points[0].y.toFixed(1)}`;
  for (let i = 0; i < n - 1; i++) {
    const h = dx[i] / 3;
    d += ` C ${(points[i].x + h).toFixed(1)} ${(points[i].y + tangent[i] * h).toFixed(1)} ${(points[i + 1].x - h).toFixed(1)} ${(
      points[i + 1].y -
      tangent[i + 1] * h
    ).toFixed(1)} ${points[i + 1].x.toFixed(1)} ${points[i + 1].y.toFixed(1)}`;
  }
  return d;
}

// -- LineChart -------------------------------------------------------------------------------------

interface LineChartProps {
  data: SeriesWindow;
  series: SeriesDef[];
  height?: number;
  /** Chips that switch single series on and off. */
  legend?: boolean;
  /** Current, minimum, maximum and average under the chart. */
  stats?: boolean;
  /** Fill under the line (single series only). */
  area?: boolean;
  /** Series that start switched off. */
  initiallyHidden?: string[];
  /** Message when none of the series has a reading. */
  unavailableText?: string;
  /** Horizontal reference lines, e.g. a warning temperature. */
  marks?: { value: number; label: string; color: string; unit?: Unit }[];
  ariaLabel: string;
}

const PAD = { top: 8, right: 10, bottom: 20, left: 60 };

const MAX_POINTS = 360;

export const LineChart: React.FC<LineChartProps> = ({
  data,
  series,
  height = 180,
  legend = true,
  stats = false,
  area = false,
  initiallyHidden = [],
  unavailableText = "No readings available on this PC.",
  marks = [],
  ariaLabel,
}) => {
  const [hostRef, width] = useElementWidth<HTMLDivElement>();
  const [hidden, setHidden] = useState<Record<string, boolean>>(() =>
    Object.fromEntries(initiallyHidden.map((k) => [k, true]))
  );
  const [hover, setHover] = useState<number | null>(null);
  const range = useTelemetryStore((s) => s.range);
  const plotRef = useRef<SVGGElement | null>(null);
  const lastEnd = useRef<number>(0);

  const available = useMemo(
    () => series.filter((s) => (data.stats[s.key]?.samples ?? 0) > 0),
    [series, data.stats]
  );
  const visible = useMemo(() => available.filter((s) => !hidden[s.key]), [available, hidden]);

  const plotW = Math.max(40, width - PAD.left - PAD.right);
  const plotH = Math.max(40, height - PAD.top - PAD.bottom);

  const t = data.timestamps;
  const live = isLiveRange(range);
  const spanMs = RANGE_MS[range];
  const tEnd = t.length ? t[t.length - 1] : 0;
  const tStart = spanMs && live ? tEnd - spanMs : t.length ? t[0] : 0;
  const domain = Math.max(1, tEnd - tStart);
  const xOf = useCallback((ts: number) => ((ts - tStart) / domain) * plotW, [tStart, domain, plotW]);

  // Keep every point of short ranges and thin out long ones. The statistics already use all samples.
  const indices = useMemo(() => {
    const n = t.length;
    if (n <= MAX_POINTS) return Array.from({ length: n }, (_, i) => i);
    const step = n / MAX_POINTS;
    const out: number[] = [];
    for (let i = 0; i < MAX_POINTS; i++) out.push(Math.floor(i * step));
    out.push(n - 1);
    return out;
  }, [t]);

  // One scale per unit, so read and write (or download and upload) share an axis.
  const tops = useMemo(() => {
    const byUnit = new Map<string, { values: number[]; fixed?: number; unit: Unit }>();
    for (const s of visible) {
      const entry = byUnit.get(groupOf(s)) ?? { values: [], unit: s.unit };
      for (const v of data.series[s.key] ?? []) if (v !== null && Number.isFinite(v)) entry.values.push(v);
      if (s.max) entry.fixed = Math.max(entry.fixed ?? 0, s.max);
      byUnit.set(groupOf(s), entry);
    }
    const result = new Map<string, number>();
    byUnit.forEach((e, group) => result.set(group, scaleTop(e.unit, e.values, e.fixed)));
    return result;
  }, [visible, data.series]);

  const paths = useMemo(() => {
    return visible.map((s) => {
      const values = data.series[s.key] ?? [];
      const top = tops.get(groupOf(s)) ?? 1;
      const segments: { x: number; y: number }[][] = [];
      let current: { x: number; y: number }[] = [];
      for (const i of indices) {
        const v = values[i];
        if (v === null || v === undefined || !Number.isFinite(v)) {
          if (current.length) segments.push(current);
          current = [];
          continue;
        }
        current.push({ x: xOf(t[i]), y: plotH - Math.min(1, Math.max(0, v / top)) * plotH });
      }
      if (current.length) segments.push(current);
      const d = segments.map(monotonePath).join(" ");
      const fill =
        area && segments.length === 1 && segments[0].length > 1
          ? `${monotonePath(segments[0])} L ${segments[0][segments[0].length - 1].x.toFixed(1)} ${plotH} L ${segments[0][0].x.toFixed(1)} ${plotH} Z`
          : null;
      return { def: s, d, fill };
    });
  }, [visible, data.series, tops, indices, xOf, t, plotH, area]);

  // Slide the lines left between updates instead of jumping once a second.
  useLayoutEffect(() => {
    const g = plotRef.current;
    if (!g || !live || prefersReducedMotion() || hover !== null) {
      lastEnd.current = tEnd;
      return;
    }
    const prevEnd = lastEnd.current;
    lastEnd.current = tEnd;
    if (!prevEnd || tEnd <= prevEnd || !spanMs) return;
    const dx = ((tEnd - prevEnd) / spanMs) * plotW;
    if (dx <= 0 || dx > plotW / 4) return;
    g.style.transition = "none";
    g.style.transform = `translateX(${dx}px)`;
    void g.getBoundingClientRect();
    g.style.transition = "transform 950ms linear";
    g.style.transform = "translateX(0)";
  }, [tEnd, live, spanMs, plotW, hover]);

  const axisUnit = visible[0]?.unit ?? "percent";
  const axisTop = visible[0] ? tops.get(groupOf(visible[0])) ?? 100 : 100;
  const mixedUnits = new Set(visible.map(groupOf)).size > 1;
  const yTicks = [0, 0.25, 0.5, 0.75, 1];

  const xTicks = useMemo(() => {
    const count = Math.max(2, Math.min(6, Math.floor(plotW / 110)));
    return Array.from({ length: count + 1 }, (_, i) => tStart + (domain * i) / count);
  }, [plotW, tStart, domain]);
  const longRange = domain > 20 * 3600_000;

  const onMove = (e: React.PointerEvent<SVGSVGElement>) => {
    if (!t.length) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const x = e.clientX - rect.left - PAD.left;
    const ts = tStart + (x / plotW) * domain;
    // Nearest sample by time.
    let lo = 0;
    let hi = t.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (t[mid] < ts) lo = mid + 1;
      else hi = mid;
    }
    const idx = lo > 0 && Math.abs(t[lo - 1] - ts) < Math.abs(t[lo] - ts) ? lo - 1 : lo;
    setHover(x >= -4 && x <= plotW + 4 ? idx : null);
  };

  const toggle = (key: string) =>
    setHidden((prev) => {
      const next = { ...prev, [key]: !prev[key] };
      // At least one series stays on.
      return available.every((s) => next[s.key]) ? prev : next;
    });

  const hoverX = hover !== null ? xOf(t[hover]) : null;
  const tooltipLeft = hoverX !== null && hoverX > plotW * 0.6;

  useEffect(() => {
    if (hover !== null && hover >= t.length) setHover(null);
  }, [t.length, hover]);

  if (data.loading && t.length === 0) {
    return <div className="tel-skeleton w-full" style={{ height }} aria-busy="true" />;
  }
  if (data.error && t.length === 0) {
    return (
      <div className="flex items-center justify-center text-xs text-[var(--tel-bad)]" style={{ height }} role="alert">
        {data.error}
      </div>
    );
  }
  if (available.length === 0) {
    return (
      <div className="flex items-center justify-center text-xs text-[var(--tel-muted)] text-center px-4" style={{ height }}>
        {t.length === 0 ? "Collecting readings..." : unavailableText}
      </div>
    );
  }

  return (
    <div>
      {legend && (
        <div className="flex flex-wrap gap-1.5 mb-2" role="group" aria-label="Chart series">
          {available.map((s) => {
            const off = !!hidden[s.key];
            return (
              <button
                key={s.key}
                type="button"
                aria-pressed={!off}
                onClick={() => toggle(s.key)}
                className="inline-flex items-center gap-1.5 rounded-md border px-2 py-1 text-[11px] cursor-pointer transition-colors"
                style={{
                  borderColor: off ? "var(--tel-border)" : s.color,
                  color: off ? "var(--tel-muted)" : "var(--tel-text)",
                  background: off ? "transparent" : "var(--tel-elevated)",
                }}
              >
                <svg width="18" height="6" aria-hidden="true">
                  <line
                    x1="0"
                    y1="3"
                    x2="18"
                    y2="3"
                    stroke={off ? "var(--tel-muted)" : s.color}
                    strokeWidth="2.5"
                    strokeDasharray={s.dashed ? "4 3" : undefined}
                    strokeLinecap="round"
                  />
                </svg>
                {s.label}
              </button>
            );
          })}
        </div>
      )}

      <div ref={hostRef} className="relative w-full select-none">
        {width > 0 && (
          <svg
            width={width}
            height={height}
            role="img"
            aria-label={ariaLabel}
            onPointerMove={onMove}
            onPointerLeave={() => setHover(null)}
            style={{ display: "block", touchAction: "none" }}
          >
            <defs>
              <clipPath id={`clip-${ariaLabel.replace(/\W+/g, "-")}`}>
                <rect x={0} y={-2} width={plotW} height={plotH + 4} />
              </clipPath>
            </defs>
            <g transform={`translate(${PAD.left},${PAD.top})`}>
              {yTicks.map((f) => (
                <g key={f}>
                  <line x1={0} x2={plotW} y1={plotH - f * plotH} y2={plotH - f * plotH} stroke="var(--tel-grid)" strokeWidth={1} />
                  <text x={-6} y={plotH - f * plotH + 3.5} textAnchor="end" fontSize={10} fill="var(--tel-muted)">
                    {formatUnit(axisUnit, axisTop * f)}
                  </text>
                </g>
              ))}
              {xTicks.map((ts, i) => (
                <text
                  key={i}
                  x={Math.min(plotW, Math.max(0, xOf(ts)))}
                  y={plotH + 14}
                  textAnchor={i === 0 ? "start" : i === xTicks.length - 1 ? "end" : "middle"}
                  fontSize={10}
                  fill="var(--tel-muted)"
                >
                  {longRange ? fmtDateTime(ts) : fmtClock(ts, domain < 3600_000)}
                </text>
              ))}

              {marks.map((m) => {
                const top = axisTop;
                if (!(m.value <= top)) return null;
                const y = plotH - (m.value / top) * plotH;
                return (
                  <g key={m.label}>
                    <line x1={0} x2={plotW} y1={y} y2={y} stroke={m.color} strokeWidth={1} strokeDasharray="2 4" />
                    <text x={plotW - 2} y={y - 3} textAnchor="end" fontSize={9} fill={m.color}>
                      {m.label}
                    </text>
                  </g>
                );
              })}

              <g clipPath={`url(#clip-${ariaLabel.replace(/\W+/g, "-")})`}>
                <g ref={plotRef}>
                  {paths.map(({ def, d, fill }) => (
                    <g key={def.key}>
                      {fill && <path d={fill} fill={def.color} opacity={0.12} />}
                      <path
                        d={d}
                        fill="none"
                        stroke={def.color}
                        strokeWidth={2}
                        strokeDasharray={def.dashed ? "5 4" : undefined}
                        strokeLinejoin="round"
                        strokeLinecap="round"
                      />
                    </g>
                  ))}
                </g>
              </g>

              {hover !== null && hoverX !== null && (
                <g pointerEvents="none">
                  <line x1={hoverX} x2={hoverX} y1={0} y2={plotH} stroke="var(--tel-border-strong)" strokeWidth={1} />
                  {visible.map((s) => {
                    const v = data.series[s.key]?.[hover];
                    if (v === null || v === undefined) return null;
                    const top = tops.get(groupOf(s)) ?? 1;
                    return <circle key={s.key} cx={hoverX} cy={plotH - Math.min(1, v / top) * plotH} r={3.5} fill={s.color} stroke="var(--tel-card)" strokeWidth={1.5} />;
                  })}
                </g>
              )}
            </g>
          </svg>
        )}

        {hover !== null && hoverX !== null && t[hover] !== undefined && (
          <div
            className="pointer-events-none absolute z-10 rounded-lg border px-2.5 py-2 text-[11px] shadow-lg"
            style={{
              top: PAD.top,
              left: tooltipLeft ? undefined : PAD.left + hoverX + 12,
              right: tooltipLeft ? width - (PAD.left + hoverX) + 12 : undefined,
              background: "var(--tel-elevated)",
              borderColor: "var(--tel-border-strong)",
              color: "var(--tel-text)",
              minWidth: 130,
            }}
          >
            <div className="mb-1 text-[var(--tel-muted)]">
              {longRange || domain > 3600_000 * 2 ? fmtDateTime(t[hover]) : fmtClock(t[hover])}
            </div>
            {visible.map((s) => (
              <div key={s.key} className="flex items-center justify-between gap-3">
                <span className="inline-flex items-center gap-1.5">
                  <span className="inline-block h-0.5 w-3 rounded" style={{ background: s.color }} />
                  {s.label}
                </span>
                <span className="font-medium">{formatUnit(s.unit, data.series[s.key]?.[hover])}</span>
              </div>
            ))}
          </div>
        )}
      </div>

      {mixedUnits && (
        <p className="mt-1 text-[10px] text-[var(--tel-muted)]">
          Series with different units use their own scale. Hover to read exact values.
        </p>
      )}

      {stats && <StatsTable data={data} series={visible} />}
    </div>
  );
};

// -- Stats ------------------------------------------------------------------------------------------

const TREND_TEXT: Record<NonNullable<MetricStats["trend"]>, string> = {
  rising: "Rising",
  falling: "Falling",
  steady: "Steady",
};

export const StatsTable: React.FC<{ data: SeriesWindow; series: SeriesDef[] }> = ({ data, series }) => (
  <div className="mt-2 overflow-x-auto">
    <table className="w-full text-[11px]">
      <thead>
        <tr className="text-[var(--tel-muted)]">
          <th className="text-left font-normal pb-1 pr-2">Series</th>
          <th className="text-right font-normal pb-1 px-2">Current</th>
          <th className="text-right font-normal pb-1 px-2">Min</th>
          <th className="text-right font-normal pb-1 px-2">Max</th>
          <th className="text-right font-normal pb-1 px-2">Avg</th>
          <th className="text-right font-normal pb-1 px-2">Peak at</th>
          <th className="text-right font-normal pb-1 pl-2">Trend</th>
        </tr>
      </thead>
      <tbody>
        {series.map((s) => {
          const st = data.stats[s.key];
          return (
            <tr key={s.key} className="border-t" style={{ borderColor: "var(--tel-border)" }}>
              <td className="py-1 pr-2">
                <span className="inline-flex items-center gap-1.5">
                  <span className="inline-block h-0.5 w-3 rounded" style={{ background: s.color }} />
                  {s.label}
                </span>
              </td>
              <td className="py-1 px-2 text-right font-medium">{formatUnit(s.unit, st?.current)}</td>
              <td className="py-1 px-2 text-right">{formatUnit(s.unit, st?.min)}</td>
              <td className="py-1 px-2 text-right">{formatUnit(s.unit, st?.max)}</td>
              <td className="py-1 px-2 text-right">{formatUnit(s.unit, st?.avg)}</td>
              <td className="py-1 px-2 text-right text-[var(--tel-muted)]">
                {st?.peakTimestampMs ? fmtClock(st.peakTimestampMs, true) : NA}
              </td>
              <td className="py-1 pl-2 text-right text-[var(--tel-muted)]">{st?.trend ? TREND_TEXT[st.trend] : NA}</td>
            </tr>
          );
        })}
      </tbody>
    </table>
  </div>
);

// -- Sparkline ---------------------------------------------------------------------------------------

export const Sparkline = React.memo(function Sparkline({
  values,
  color,
  height = 36,
  max,
  label,
}: {
  values: (number | null)[];
  color: string;
  height?: number;
  max?: number;
  label: string;
}) {
  const [ref, width] = useElementWidth<HTMLDivElement>();
  const present = values.filter((v): v is number => v !== null && Number.isFinite(v));
  const top = max ?? Math.max(1, ...present) * 1.1;
  const points = useMemo(() => {
    if (values.length < 2 || width === 0) return "";
    const segs: string[] = [];
    let cur: string[] = [];
    values.forEach((v, i) => {
      if (v === null || !Number.isFinite(v)) {
        if (cur.length) segs.push(cur.join(" "));
        cur = [];
        return;
      }
      const x = (i / (values.length - 1)) * width;
      const y = height - 2 - Math.min(1, Math.max(0, v / top)) * (height - 4);
      cur.push(`${cur.length ? "L" : "M"}${x.toFixed(1)} ${y.toFixed(1)}`);
    });
    if (cur.length) segs.push(cur.join(" "));
    return segs.join(" ");
  }, [values, width, height, top]);
  return (
    <div ref={ref} className="w-full" style={{ height }}>
      {width > 0 && present.length > 1 ? (
        <svg width={width} height={height} role="img" aria-label={label} style={{ display: "block" }}>
          <path d={points} fill="none" stroke={color} strokeWidth={1.75} strokeLinejoin="round" strokeLinecap="round" />
        </svg>
      ) : (
        <div className="h-full w-full flex items-end">
          <div className="h-px w-full" style={{ background: "var(--tel-track)" }} />
        </div>
      )}
    </div>
  );
});

// -- Donut ------------------------------------------------------------------------------------------

export interface DonutSegment {
  label: string;
  value: number;
  color: string;
}

export const Donut: React.FC<{
  segments: DonutSegment[];
  size?: number;
  thickness?: number;
  center?: React.ReactNode;
  label: string;
}> = ({ segments, size = 132, thickness = 14, center, label }) => {
  const total = segments.reduce((a, s) => a + Math.max(0, s.value), 0);
  const r = (size - thickness) / 2;
  const c = 2 * Math.PI * r;
  let offset = 0;
  return (
    <div className="relative shrink-0" style={{ width: size, height: size }}>
      <svg width={size} height={size} role="img" aria-label={label} style={{ transform: "rotate(-90deg)" }}>
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="var(--tel-track)" strokeWidth={thickness} />
        {total > 0 &&
          segments.map((s) => {
            const len = (Math.max(0, s.value) / total) * c;
            const el = (
              <circle
                key={s.label}
                cx={size / 2}
                cy={size / 2}
                r={r}
                fill="none"
                stroke={s.color}
                strokeWidth={thickness}
                strokeDasharray={`${Math.max(0, len - 1.5)} ${c - Math.max(0, len - 1.5)}`}
                strokeDashoffset={-offset}
              />
            );
            offset += len;
            return el;
          })}
      </svg>
      <div className="absolute inset-0 flex flex-col items-center justify-center text-center pointer-events-none">{center}</div>
    </div>
  );
};

// -- Strain gauge -------------------------------------------------------------------------------------

/** A 270 degree gauge. The arc color is chosen by the caller from the strain class. */
export const ArcGauge: React.FC<{
  value: number;
  color: string;
  size?: number;
  thickness?: number;
  children?: React.ReactNode;
  label: string;
}> = ({ value, color, size = 200, thickness = 14, children, label }) => {
  const r = (size - thickness) / 2;
  const cx = size / 2;
  const cy = size / 2;
  const start = 135;
  const sweep = 270;
  const polar = (deg: number) => {
    const rad = (deg * Math.PI) / 180;
    return { x: cx + r * Math.cos(rad), y: cy + r * Math.sin(rad) };
  };
  const arc = (from: number, to: number) => {
    const a = polar(from);
    const b = polar(to);
    const large = to - from > 180 ? 1 : 0;
    return `M ${a.x.toFixed(2)} ${a.y.toFixed(2)} A ${r} ${r} 0 ${large} 1 ${b.x.toFixed(2)} ${b.y.toFixed(2)}`;
  };
  const clamped = Math.max(0, Math.min(100, value));
  const end = start + (sweep * clamped) / 100;
  return (
    <div className="relative shrink-0" style={{ width: size, height: size }}>
      <svg width={size} height={size} role="img" aria-label={label}>
        <path d={arc(start, start + sweep)} fill="none" stroke="var(--tel-track)" strokeWidth={thickness} strokeLinecap="round" />
        {clamped > 0.5 && <path d={arc(start, end)} fill="none" stroke={color} strokeWidth={thickness} strokeLinecap="round" />}
      </svg>
      <div className="absolute inset-0 flex flex-col items-center justify-center text-center">{children}</div>
    </div>
  );
};

// -- Bars -------------------------------------------------------------------------------------------

export const ProgressBar: React.FC<{ value: number | null; color: string; height?: number; label?: string }> = ({
  value,
  color,
  height = 6,
  label,
}) => (
  <div
    className="w-full overflow-hidden rounded-full"
    style={{ height, background: "var(--tel-track)" }}
    role="progressbar"
    aria-label={label}
    aria-valuemin={0}
    aria-valuemax={100}
    aria-valuenow={value === null ? undefined : Math.round(value)}
  >
    <div
      className="h-full rounded-full"
      style={{ width: `${Math.max(0, Math.min(100, value ?? 0))}%`, background: color, transition: "width 0.6s ease" }}
    />
  </div>
);
