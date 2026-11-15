import React from "react";
import { useTelemetryStore } from "../../stores/telemetry-store";
import { ArcGauge, LineChart } from "./charts";
import { fmtDuration, fmtPercent, strainColor, strainTone, titleCase, TONE_COLOR } from "./format";
import { SERIES_COLORS } from "./PerformanceGraph";
import { Badge, KeyValue, ProgressBarRow, SectionCard, Stat, SubHeading } from "./ui";
import { useSeries } from "./useSeries";

const COMPONENT_COLORS: Record<string, string> = {
  cpu: "var(--tel-cpu)",
  memory: "var(--tel-ram)",
  gpu: "var(--tel-gpu)",
  background: "var(--tel-accent-2)",
};

function pressureColor(score: number | null): string {
  if (score === null) return "var(--tel-muted)";
  return score >= 70 ? TONE_COLOR.bad : score >= 40 ? TONE_COLOR.warn : TONE_COLOR.good;
}

export const StrainSection: React.FC = () => {
  const strain = useTelemetryStore((s) => s.snapshot?.strain);
  const stats = useTelemetryStore((s) => s.snapshot?.sessionStats["strain.score"]);
  const history = useSeries(["strain.score"]);
  if (!strain) return <SectionCard id="tel-strain" title="System Strain"><div className="tel-skeleton h-48" aria-busy="true" /></SectionCard>;

  const color = strainColor(strain.classification);
  const b = strain.bottleneck;
  return (
    <SectionCard
      id="tel-strain"
      title="System Strain"
      subtitle="ASAO's own measure of how hard the PC is working, from 0 (idle) to 100 (at its limit)."
    >
      <div className="grid grid-cols-1 gap-5 lg:grid-cols-[auto_1fr]">
        <div className="flex flex-col items-center gap-2">
          <ArcGauge value={strain.score} color={color} size={190} label={`System strain ${strain.score.toFixed(0)} of 100, ${strain.classification}`}>
            <div className="text-[40px] font-semibold leading-none" style={{ color }}>
              {strain.score.toFixed(0)}
            </div>
            <div className="mt-1">
              <Badge tone={strainTone(strain.classification)}>{titleCase(strain.classification)}</Badge>
            </div>
          </ArcGauge>
          <p className="max-w-[220px] text-center text-[10px] text-[var(--tel-muted)]">
            The class follows the 10-second average, so one busy second does not change it.
          </p>
        </div>

        <div className="min-w-0 space-y-4">
          <p className="tel-selectable text-xs leading-relaxed text-[var(--tel-text-2)]">{strain.explanation}</p>
          <div className="grid grid-cols-2 gap-x-4 gap-y-3 sm:grid-cols-4">
            <Stat label="Peak" value={fmtPercent(stats?.max ?? null)} sub="since ASAO started" />
            <Stat label="Average" value={fmtPercent(stats?.avg ?? null)} sub="since ASAO started" />
            <Stat label="Time under high strain" value={fmtDuration(strain.elevatedSeconds)} sub={strain.elevatedStreakSeconds > 0 ? `now for ${fmtDuration(strain.elevatedStreakSeconds)}` : "not at the moment"} tone={strain.elevatedStreakSeconds > 0 ? "warn" : undefined} />
            <Stat label="Trend" value={stats?.trend ? titleCase(stats.trend) : "N/A"} reason="Needs about 20 seconds of readings." />
          </div>
          <div className="grid grid-cols-1 gap-x-6 sm:grid-cols-2">
            <KeyValue label="Primary contributor" value={strain.primaryResource ?? "None"} />
            <KeyValue label="Secondary contributors" value={strain.secondaryResources.length ? strain.secondaryResources.join(", ") : "None"} />
          </div>
        </div>
      </div>

      <div className="grid grid-cols-1 gap-4 xl:grid-cols-2 xl:[&>*:last-child:nth-child(odd)]:col-span-2">
        <div>
          <SubHeading>What adds to the score</SubHeading>
          <div className="mb-2 flex h-3 w-full overflow-hidden rounded-full" style={{ background: "var(--tel-track)" }} role="img" aria-label="Share of each resource in the strain score">
            {strain.components.map((c) => (
              <div key={c.id} title={`${c.label}: ${c.contribution.toFixed(1)} points`} style={{ width: `${c.sharePercent}%`, background: COMPONENT_COLORS[c.id], transition: "width 0.5s ease" }} />
            ))}
          </div>
          <table className="w-full text-[11px]">
            <thead>
              <tr className="text-[var(--tel-muted)]">
                <th className="pb-1 text-left font-normal">Resource</th>
                <th className="pb-1 text-right font-normal">Reading</th>
                <th className="pb-1 text-right font-normal">Weight</th>
                <th className="pb-1 text-right font-normal">Points</th>
                <th className="pb-1 text-right font-normal">Share</th>
              </tr>
            </thead>
            <tbody>
              {strain.components.map((c) => (
                <tr key={c.id} className="border-t" style={{ borderColor: "var(--tel-border)" }}>
                  <td className="py-1">
                    <span className="inline-flex items-center gap-1.5">
                      <span className="h-2 w-2 rounded-sm" style={{ background: COMPONENT_COLORS[c.id] }} />
                      {c.label}
                    </span>
                  </td>
                  <td className="py-1 text-right">{fmtPercent(c.valuePercent)}</td>
                  <td className="py-1 text-right">{(c.weight * 100).toFixed(0)}%</td>
                  <td className="py-1 text-right font-medium">{c.contribution.toFixed(1)}</td>
                  <td className="py-1 text-right text-[var(--tel-muted)]">{fmtPercent(c.sharePercent)}</td>
                </tr>
              ))}
              <tr className="border-t font-medium" style={{ borderColor: "var(--tel-border-strong)" }}>
                <td className="py-1" colSpan={3}>Score</td>
                <td className="py-1 text-right">{strain.score.toFixed(1)}</td>
                <td />
              </tr>
            </tbody>
          </table>
        </div>

        <div>
          <SubHeading>Other pressure (not part of the score)</SubHeading>
          <div className="space-y-2.5">
            {strain.context.map((c) => (
              <div key={c.id} title={c.detail}>
                <ProgressBarRow label={c.label} value={c.score} color={pressureColor(c.score)} right={c.score === null ? "N/A" : `${c.score.toFixed(0)} / 100`} />
                <p className="mt-0.5 text-[10px] text-[var(--tel-muted)]">{c.detail}</p>
              </div>
            ))}
          </div>
          <p className="mt-2 text-[10px] leading-relaxed text-[var(--tel-muted)]">
            The widget and Cal read the same score, so disk, thermal and network pressure are shown beside it and used for bottleneck detection, but they do not change it.
          </p>
        </div>
      </div>

      <div className="rounded-lg border p-3" style={{ borderColor: b && !b.expectedWorkload ? TONE_COLOR.warn : "var(--tel-border)", background: "var(--tel-elevated)" }}>
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-xs font-semibold">Detected bottleneck</span>
          {b ? (
            <Badge tone={b.expectedWorkload ? "good" : b.severity === "critical" ? "bad" : "warn"}>
              {b.label}
              {b.expectedWorkload ? ", expected workload" : ""}
            </Badge>
          ) : (
            <Badge tone="good">None</Badge>
          )}
        </div>
        {b ? (
          <div className="mt-1.5 space-y-1 text-xs">
            <p className="tel-selectable text-[var(--tel-text-2)]">{b.summary}</p>
            <ul className="list-disc space-y-0.5 pl-4 text-[var(--tel-muted)]">
              {b.evidence.map((e, i) => (
                <li key={i} className="tel-selectable">{e}</li>
              ))}
            </ul>
            {b.recommendation && <p className="tel-selectable text-[var(--tel-text)]">{b.recommendation}</p>}
          </div>
        ) : (
          <p className="mt-1 text-xs text-[var(--tel-muted)]">No resource has been under sustained pressure over the last 30 seconds.</p>
        )}
      </div>

      <div>
        <SubHeading>Strain history</SubHeading>
        <LineChart
          data={history}
          series={[{ key: "strain.score", label: "System Strain", color: SERIES_COLORS.strain, unit: "percent" }]}
          height={150}
          legend={false}
          marks={[
            { value: 35, label: "Moderate", color: "var(--tel-warn)" },
            { value: 58, label: "High", color: "var(--tel-bad)" },
            { value: 82, label: "Critical", color: "var(--tel-bad)" },
          ]}
          ariaLabel="System strain history"
        />
      </div>

      <details className="mt-3 text-[11px] text-[var(--tel-text-2)]">
        <summary className="cursor-pointer text-[var(--tel-text)]">How the score is calculated</summary>
        <div className="tel-selectable mt-2 space-y-2 leading-relaxed">
          <p>
            <strong>Formula.</strong> Score = 0.40 x CPU load + 0.35 x memory use + 0.10 x GPU load + 0.15 x background load, each on a 0 to 100 scale, kept between 1 and 100. This is the same score the companion widget and Cal use.
          </p>
          <p>
            <strong>Normalization.</strong> CPU, memory and GPU are their utilization percentages. Background load is the CPU and memory share of programs you are not working in (0.65 x their CPU + 0.35 x their share of memory). System processes are not counted.
          </p>
          <p>
            <strong>Weighting.</strong> The GPU weighs only 0.10, so a GPU at 100% adds at most 10 points. Games and rendering are expected to use it fully and are not treated as a sign of poor health. A resource can add at most its weight x 100 points, so no single reading decides the score alone.
          </p>
          <p>
            <strong>Classes.</strong> Healthy below 35, Moderate 35 to 58, High 58 to 82, Critical 82 and above, judged on the 10-second average. Time under high strain counts seconds at or above 58.
          </p>
          <p>
            <strong>Bottleneck.</strong> Over the last 30 seconds, CPU, memory, GPU, disk, network and thermal readings are turned into 0 to 100 pressure values with piecewise curves. The highest, at 55 or more, is the bottleneck. One foreground program using the CPU or GPU while everything else is calm is marked as an expected workload.
          </p>
        </div>
      </details>
    </SectionCard>
  );
};
