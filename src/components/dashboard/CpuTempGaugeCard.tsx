import React, { useEffect, useState } from "react";
import { Thermometer } from "lucide-react";
import type { SystemTemperatures } from "../../types/thermal";
import { getSystemTemperatures } from "../../services/tauri";

const POLL_MS     = 4000;
const SCALE_MIN_C = 20;
const SCALE_MAX_C = 100;

function tempColor(celsius: number): string {
  const stops: [number, [number, number, number]][] = [
    [30, [59,  130, 246]],
    [50, [34,  197,  94]],
    [65, [234, 179,   8]],
    [80, [249, 115,  22]],
    [95, [239,  68,  68]],
  ];
  if (celsius <= stops[0][0]) return `rgb(${stops[0][1].join(",")})`;
  for (let i = 1; i < stops.length; i++) {
    const [t1, c1] = stops[i];
    const [t0, c0] = stops[i - 1];
    if (celsius <= t1) {
      const f   = (celsius - t0) / (t1 - t0);
      const rgb = c0.map((v, k) => Math.round(v + (c1[k] - v) * f));
      return `rgb(${rgb.join(",")})`;
    }
  }
  return `rgb(${stops[stops.length - 1][1].join(",")})`;
}

function thermalStatus(c: number): { label: string; desc: string } {
  if (c < 45) return { label: "Normal",   desc: "Running cool" };
  if (c < 65) return { label: "Warm",     desc: "Light load"   };
  if (c < 80) return { label: "Hot",      desc: "Under load"   };
  return             { label: "Critical", desc: "Thermal risk"  };
}

function toPct(celsius: number | null): number {
  if (celsius === null) return 0;
  return Math.min(100, Math.max(0,
    ((celsius - SCALE_MIN_C) / (SCALE_MAX_C - SCALE_MIN_C)) * 100,
  ));
}

const GRADIENT = "linear-gradient(to right, #3B82F6 0%, #22C55E 30%, #EAB308 55%, #F97316 75%, #EF4444 100%)";

export const CpuTempGaugeCard: React.FC = () => {
  const [temps, setTemps] = useState<SystemTemperatures | null>(null);

  useEffect(() => {
    let alive = true;
    const load = () =>
      getSystemTemperatures()
        .then((t) => { if (alive) setTemps(t); })
        .catch(() => {});
    load();
    const timer = window.setInterval(load, POLL_MS);
    return () => { alive = false; window.clearInterval(timer); };
  }, []);

  const cpuC   = temps?.cpu?.celsius ?? null;
  const cpuPct = toPct(cpuC);
  const color  = cpuC !== null ? tempColor(cpuC) : "var(--color-lunar-muted)";
  const info   = cpuC !== null ? thermalStatus(cpuC) : null;

  return (
    <section className="h-full min-h-0 rounded-xl lunar-glass-card p-4 flex flex-col gap-4 overflow-hidden">

      {/* ── Header ── */}
      <header className="flex items-center gap-2 shrink-0">
        <Thermometer className="w-3.5 h-3.5 text-lunar-text-sec" />
        <h2 className="text-[11px] font-mono uppercase tracking-[0.14em] text-lunar-text-sec">
          CPU Temperature
        </h2>
      </header>

      {/* ── Main reading ── */}
      <div className="shrink-0 flex items-end gap-3">
        {/* Big number */}
        <span className="text-4xl font-semibold font-mono leading-none" style={{ color }}>
          {cpuC !== null ? `${cpuC.toFixed(0)}°` : "—"}
        </span>

        {/* Unit + status stacked */}
        <div className="flex flex-col gap-0.5 pb-0.5">
          <span className="text-xs font-mono text-lunar-text-sec leading-none">Celsius</span>
          {info && (
            <span className="text-xs font-mono font-semibold leading-none" style={{ color }}>
              {info.label}
            </span>
          )}
        </div>

        {/* Spacer + description (right-aligned) */}
        <span className="ml-auto text-[11px] text-lunar-muted font-mono leading-none self-center">
          {info?.desc ?? (temps === null ? "Loading…" : "Sensor unavailable")}
        </span>
      </div>

      {/* ── Horizontal bar gauge ── */}
      <div className="shrink-0 flex flex-col gap-1.5">
        {/* Track */}
        <div className="relative w-full h-4 rounded-full bg-lunar-bg border border-lunar-border overflow-hidden">
          {/* Filled portion */}
          <div
            className="absolute inset-y-0 left-0 rounded-full transition-[width] duration-700 ease-out"
            style={{
              width: `${cpuPct}%`,
              backgroundImage: GRADIENT,
              backgroundSize: "500px 100%",
            }}
          />
          {/* Needle marker */}
          {cpuC !== null && (
            <div
              className="absolute top-0 bottom-0 w-px bg-white/60 transition-[left] duration-700 ease-out"
              style={{ left: `${cpuPct}%` }}
            />
          )}
        </div>

        {/* Tick labels below the bar */}
        <div className="flex justify-between px-0.5">
          {[20, 40, 60, 80, 100].map((v) => (
            <span key={v} className="text-[9px] font-mono text-lunar-muted leading-none">
              {v}°
            </span>
          ))}
        </div>
      </div>

      {/* ── Zone legend ── */}
      <div className="flex-1 min-h-0 flex items-end">
        <div className="w-full flex items-center justify-between gap-1">
          {(
            [
              { label: "Cool",     color: "#3B82F6", range: "< 45°" },
              { label: "Warm",     color: "#22C55E", range: "45–65°" },
              { label: "Hot",      color: "#EAB308", range: "65–80°" },
              { label: "Critical", color: "#EF4444", range: "> 80°"  },
            ] as const
          ).map(({ label, color: c, range }) => (
            <div key={label} className="flex flex-col items-center gap-1">
              <div className="w-5 h-0.5 rounded-full" style={{ backgroundColor: c }} />
              <span className="text-[8px] font-mono text-lunar-muted leading-none">{label}</span>
              <span className="text-[8px] font-mono text-lunar-muted/60 leading-none">{range}</span>
            </div>
          ))}
        </div>
      </div>

    </section>
  );
};
