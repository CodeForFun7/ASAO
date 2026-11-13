import React, { useMemo } from "react";
import { Sparkles } from "lucide-react";
import type { SystemMetrics } from "../../types/process";
import { useProcessStore } from "../../stores/process-store";

interface HalfDonutStrainCardProps {
  metrics: SystemMetrics;
}

type StrainLevel = "Minimal" | "Low" | "Moderate" | "High" | "Critical";

function getStrainLevel(score: number): StrainLevel {
  if (score <= 15) return "Minimal";
  if (score <= 35) return "Low";
  if (score <= 60) return "Moderate";
  if (score <= 80) return "High";
  return "Critical";
}


function getStrainColor(level: StrainLevel): string {
  switch (level) {
    case "Minimal":
    case "Low":     return "var(--color-lunar-healthy)";
    case "Moderate":return "var(--color-lunar-warning)";
    case "High":
    case "Critical":return "var(--color-lunar-critical)";
  }
}

function getPerformanceImpact(metrics: SystemMetrics): { score: number; label: string } {
  const score = Math.min(100, Math.round(
    metrics.cpuUsagePercent * 0.45 +
    metrics.memoryUsagePercent * 0.35 +
    (metrics.gpuUsagePercent ?? 0) * 0.2
  ));
  const label = score <= 20 ? "Excellent" : score <= 40 ? "Good" : score <= 60 ? "Fair" : score <= 80 ? "Degraded" : "Poor";
  return { score, label };
}

function getStartupImpact(metrics: SystemMetrics): { score: number; label: string } {
  const ratio = metrics.totalProcesses > 0
    ? Math.min(1, metrics.highResourceProcesses / Math.max(1, metrics.totalProcesses))
    : 0;
  const score = Math.min(100, Math.round(ratio * 100 * 3 + (metrics.memoryUsagePercent > 80 ? 30 : 0)));
  const label = score <= 20 ? "Minimal" : score <= 40 ? "Low" : score <= 60 ? "Moderate" : score <= 80 ? "High" : "Heavy";
  return { score, label };
}

function getBackgroundImpact(metrics: SystemMetrics): { score: number; label: string } {
  const bgLoad = metrics.backgroundLoadPercent ?? metrics.cpuUsagePercent * 0.4;
  const score = Math.min(100, Math.round(bgLoad));
  const label = score <= 20 ? "Minimal" : score <= 40 ? "Low" : score <= 60 ? "Moderate" : score <= 80 ? "High" : "Heavy";
  return { score, label };
}

interface ImpactBarProps {
  label: string;
  score: number;
  statusLabel: string;
}

const ImpactBar: React.FC<ImpactBarProps> = ({ label, score, statusLabel }) => {
  const barColor = score <= 40 ? "bg-lunar-healthy" : score <= 70 ? "bg-lunar-warning" : "bg-lunar-critical";
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-medium text-lunar-text-sec">{label}</span>
        <span className="text-xs font-mono text-lunar-text shrink-0">{statusLabel}</span>
      </div>
      <div className="h-1.5 rounded-full bg-lunar-bg border border-lunar-border/60 overflow-hidden">
        <div
          className={`h-full rounded-full transition-[width] duration-500 ${barColor}`}
          style={{ width: `${score}%` }}
        />
      </div>
    </div>
  );
};

export const HalfDonutStrainCard: React.FC<HalfDonutStrainCardProps> = ({ metrics }) => {
  const setRoute = useProcessStore((s) => s.setRoute);

  const strainPercent = Math.min(100, Math.max(1, Math.round(
    metrics.systemStrainPercent ??
    (metrics.cpuUsagePercent * 0.45 + metrics.memoryUsagePercent * 0.4 + (metrics.gpuUsagePercent ?? 0) * 0.15)
  )));

  const level       = getStrainLevel(strainPercent);
  const strainColor = getStrainColor(level);

  const perfImpact    = useMemo(() => getPerformanceImpact(metrics),  [metrics]);
  const startupImpact = useMemo(() => getStartupImpact(metrics),      [metrics]);
  const bgImpact      = useMemo(() => getBackgroundImpact(metrics),   [metrics]);

  // Half-donut: 180° arc, open at the bottom
  const radius = 62;
  const circumference = 2 * Math.PI * radius;
  const arcLength     = circumference / 2;            // 180°
  const filledLength  = (strainPercent / 100) * arcLength;

  return (
    <section className="h-full min-h-0 rounded-xl lunar-glass-card p-5 flex flex-col gap-0">
      {/* Header */}
      <header className="flex items-center justify-between gap-2 shrink-0 mb-4">
        <h2 className="text-[11px] font-mono uppercase tracking-[0.14em] text-lunar-text-sec">
          System Strain Index
        </h2>
        <button
          type="button"
          onClick={() => setRoute("assistant")}
          className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md text-[10px] font-medium text-lunar-ai border border-lunar-ai/25 bg-lunar-ai/10 hover:bg-lunar-ai/20 transition-colors cursor-pointer shrink-0"
          title="Analyze with Nyra"
        >
          <Sparkles className="w-3 h-3" />
          <span>Analyze with Nyra</span>
        </button>
      </header>

      {/* Two-column: gauge left, status + bars right */}
      <div className="flex-1 min-h-0 flex items-center gap-6">

        {/* Half-donut gauge */}
        <div className="shrink-0 flex flex-col items-center gap-3">
          <div className="relative" style={{ width: 168, height: 92 }}>
            <svg width={168} height={92} viewBox="0 0 168 92" className="overflow-visible">
              {/* Track */}
              <circle
                cx={84} cy={84} r={radius}
                fill="none"
                stroke="var(--color-lunar-border)"
                strokeWidth="10"
                strokeLinecap="round"
                strokeDasharray={`${arcLength} ${circumference}`}
                transform={`rotate(180 84 84)`}
              />
              {/* Fill — always lunar-white */}
              <circle
                cx={84} cy={84} r={radius}
                fill="none"
                stroke="var(--color-lunar-white)"
                strokeWidth="10"
                strokeLinecap="round"
                strokeDasharray={`${filledLength} ${circumference}`}
                transform={`rotate(180 84 84)`}
                className="transition-all duration-700 ease-out"
              />
            </svg>
            {/* Score overlay — slight top padding to breathe from the arc */}
            <div className="absolute inset-0 flex flex-col items-center justify-end pt-4 pb-0.5">
              <span className="text-3xl font-semibold text-lunar-white font-mono leading-none">
                {strainPercent}
              </span>
              <span className="text-[9px] font-mono uppercase tracking-wider text-lunar-muted mt-0.5">
                / 100
              </span>
            </div>
          </div>

          {/* Status badge */}
          <span
            className="px-2 py-0.5 rounded text-[10px] font-mono font-semibold uppercase tracking-wide border"
            style={{
              color: strainColor,
              borderColor: `${strainColor}40`,
              backgroundColor: `${strainColor}18`,
            }}
          >
            {level}
          </span>
        </div>

        {/* Right side: bars only */}
        <div className="flex-1 min-w-0 flex flex-col gap-3 self-stretch justify-center">
          <ImpactBar label="Performance Impact"  score={perfImpact.score}    statusLabel={perfImpact.label} />
          <ImpactBar label="Startup Impact"       score={startupImpact.score} statusLabel={startupImpact.label} />
          <ImpactBar label="Background Impact"    score={bgImpact.score}      statusLabel={bgImpact.label} />
        </div>
      </div>
    </section>
  );
};
