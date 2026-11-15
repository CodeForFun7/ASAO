import React from "react";
import { useTelemetryStore } from "../../stores/telemetry-store";
import type { TelemetrySnapshot } from "../../types/telemetry";
import { Sparkline } from "./charts";
import {
  NA,
  TONE_COLOR,
  fmtBytes,
  fmtMhz,
  fmtPercent,
  fmtTemp,
  loadTone,
  strainColor,
  strainTone,
  titleCase,
  type Tone,
} from "./format";
import { Badge, Stat, StatusDot } from "./ui";
import { useSparkline } from "./useSeries";

export function scrollToSection(id: string) {
  const el = document.getElementById(id);
  if (!el) return;
  const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  el.scrollIntoView({ behavior: reduce ? "auto" : "smooth", block: "start" });
}

const CardShell: React.FC<{
  title: string;
  target: string;
  tone: Tone;
  statusLabel: string;
  children: React.ReactNode;
}> = ({ title, target, tone, statusLabel, children }) => (
  <div
    role="button"
    tabIndex={0}
    aria-label={`${title}. Show details.`}
    onClick={() => scrollToSection(target)}
    onKeyDown={(e) => {
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        scrollToSection(target);
      }
    }}
    className="tel-card tel-card-interactive p-4 flex flex-col gap-3 min-w-0"
  >
    <div className="flex items-center justify-between">
      <span className="text-xs font-medium text-[var(--tel-text-2)]">{title}</span>
      <StatusDot tone={tone} label={statusLabel} />
    </div>
    {children}
  </div>
);

const Big: React.FC<{ children: React.ReactNode; color?: string }> = ({ children, color }) => (
  <div className="text-[32px] leading-none font-semibold tracking-tight" style={{ color: color ?? "var(--tel-text)" }}>
    {children}
  </div>
);

function sessionStat(s: TelemetrySnapshot, key: string, which: "max" | "avg"): number | null {
  return s.sessionStats[key]?.[which] ?? null;
}

const CpuCard: React.FC<{ s: TelemetrySnapshot }> = ({ s }) => {
  const spark = useSparkline("cpu.usage");
  const tone = loadTone(s.cpu.usage);
  return (
    <CardShell title="CPU" target="tel-cpu" tone={tone} statusLabel={`CPU load ${tone === "good" ? "normal" : tone === "warn" ? "elevated" : "high"}`}>
      <Big>{fmtPercent(s.cpu.usage)}</Big>
      <Sparkline values={spark} color="var(--tel-cpu)" max={100} label="CPU use, last minute" />
      <div className="grid grid-cols-2 gap-x-3 gap-y-2 [&>*:last-child:nth-child(odd)]:col-span-2">
        <Stat label="Clock" value={fmtMhz(s.cpu.frequencyMhz)} reason="Clock speed counters are not available." />
        <Stat
          label="Temperature"
          value={fmtTemp(s.cpu.temperatureC)}
          reason="Windows exposes no CPU temperature sensor to normal programs on this PC."
        />
        <Stat label="Peak" value={fmtPercent(sessionStat(s, "cpu.usage", "max"))} sub="since ASAO started" />
        <Stat label="Average" value={fmtPercent(sessionStat(s, "cpu.usage", "avg"))} sub="since ASAO started" />
      </div>
    </CardShell>
  );
};

const RamCard: React.FC<{ s: TelemetrySnapshot }> = ({ s }) => {
  const spark = useSparkline("mem.usage");
  const tone = loadTone(s.memory.usagePercent, 75, 90);
  return (
    <CardShell title="RAM" target="tel-memory" tone={tone} statusLabel={`Memory use ${tone === "good" ? "normal" : tone === "warn" ? "elevated" : "high"}`}>
      <Big>{fmtPercent(s.memory.usagePercent)}</Big>
      <Sparkline values={spark} color="var(--tel-ram)" max={100} label="Memory use, last minute" />
      <div className="grid grid-cols-2 gap-x-3 gap-y-2 [&>*:last-child:nth-child(odd)]:col-span-2">
        <Stat label="Used" value={fmtBytes(s.memory.usedBytes)} sub={`of ${fmtBytes(s.memory.totalBytes)}`} />
        <Stat label="Available" value={fmtBytes(s.memory.availableBytes)} />
        <Stat label="Peak" value={fmtPercent(sessionStat(s, "mem.usage", "max"))} sub="since ASAO started" />
        <Stat label="Pressure" value={titleCase(s.memory.pressure.level)} tone={s.memory.pressure.level === "low" ? "good" : s.memory.pressure.level === "moderate" ? "warn" : "bad"} />
      </div>
    </CardShell>
  );
};

const GpuCard: React.FC<{ s: TelemetrySnapshot }> = ({ s }) => {
  const spark = useSparkline("gpu.usage");
  const usage = s.gpu.usage;
  const gpu = s.gpu.primary !== null ? s.gpu.adapters[s.gpu.primary] : undefined;
  const tone: Tone = usage === null ? "neutral" : loadTone(usage, 85, 97);
  // A GPU without its own memory (integrated) uses shared memory instead.
  const dedicated = gpu?.vramTotalBytes ?? 0;
  const hasOwnMemory = dedicated >= 512 * 1024 * 1024;
  return (
    <CardShell
      title="GPU"
      target="tel-gpu"
      tone={tone}
      statusLabel={usage === null ? "GPU counters unavailable" : `GPU load ${tone === "good" ? "normal" : "high"}`}
    >
      <Big>{usage === null ? <span className="text-[var(--tel-muted)] text-2xl">Unsupported</span> : fmtPercent(usage)}</Big>
      <Sparkline values={spark} color="var(--tel-gpu)" max={100} label="GPU use, last minute" />
      <div className="grid grid-cols-2 gap-x-3 gap-y-2 [&>*:last-child:nth-child(odd)]:col-span-2">
        <Stat
          label={hasOwnMemory ? "VRAM" : "Shared memory"}
          value={
            hasOwnMemory
              ? gpu?.vramUsedBytes != null
                ? `${fmtBytes(gpu.vramUsedBytes)}`
                : NA
              : gpu?.sharedUsedBytes != null
                ? fmtBytes(gpu.sharedUsedBytes)
                : NA
          }
          sub={hasOwnMemory && gpu?.vramTotalBytes ? `of ${fmtBytes(gpu.vramTotalBytes)}` : undefined}
        />
        <Stat label="Temperature" value={fmtTemp(gpu?.temperatureC)} reason="This GPU's driver does not report a temperature to normal programs." />
        <Stat label="Peak" value={fmtPercent(sessionStat(s, "gpu.usage", "max"))} sub="since ASAO started" />
        <Stat label="Adapter" value={gpu ? gpu.name.replace(/\(R\)|\(TM\)/g, "") : NA} />
      </div>
    </CardShell>
  );
};

const StrainCard: React.FC<{ s: TelemetrySnapshot }> = ({ s }) => {
  const spark = useSparkline("strain.score");
  const cls = s.strain.classification;
  const color = strainColor(cls);
  const b = s.strain.bottleneck;
  return (
    <CardShell title="System Strain" target="tel-strain" tone={strainTone(cls)} statusLabel={`System strain ${cls}`}>
      <div className="flex items-end gap-3">
        <Big color={color}>{s.strain.score.toFixed(0)}</Big>
        <Badge tone={strainTone(cls)}>{titleCase(cls)}</Badge>
      </div>
      <Sparkline values={spark} color={color} max={100} label="System strain, last minute" />
      <div className="grid grid-cols-2 gap-x-3 gap-y-2 [&>*:last-child:nth-child(odd)]:col-span-2">
        <Stat
          label="Bottleneck"
          value={b ? (b.expectedWorkload ? `${b.label} (expected)` : b.label) : "None"}
          tone={b && !b.expectedWorkload ? "warn" : "good"}
        />
        <Stat label="Primary load" value={s.strain.primaryResource ?? "None"} />
        <Stat label="Peak" value={fmtPercent(sessionStat(s, "strain.score", "max"))} sub="since ASAO started" />
        <Stat label="Average" value={fmtPercent(sessionStat(s, "strain.score", "avg"))} sub="since ASAO started" />
      </div>
    </CardShell>
  );
};

export const OverviewCards: React.FC = () => {
  const snapshot = useTelemetryStore((s) => s.snapshot);
  if (!snapshot) {
    return (
      <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-4" aria-busy="true">
        {[0, 1, 2, 3].map((i) => (
          <div key={i} className="tel-card p-4 space-y-3">
            <div className="tel-skeleton h-3 w-16" />
            <div className="tel-skeleton h-8 w-24" />
            <div className="tel-skeleton h-9 w-full" />
            <div className="grid grid-cols-2 gap-3">
              <div className="tel-skeleton h-8" />
              <div className="tel-skeleton h-8" />
            </div>
          </div>
        ))}
      </div>
    );
  }
  return (
    <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-4">
      <StrainCard s={snapshot} />
      <CpuCard s={snapshot} />
      <RamCard s={snapshot} />
      {snapshot.gpu.usage !== null && <GpuCard s={snapshot} />}
    </div>
  );
};

// Re-exported for sections that color text by tone.
export { TONE_COLOR };
