import React, { useMemo, useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { useProcessStore } from "../../stores/process-store";
import { RANGE_LABEL, useTelemetryStore } from "../../stores/telemetry-store";
import { askNyra, telemetryPrompt } from "../../services/ask-nyra";
import type { AppRoute } from "../../types/process";
import type { Insight, SessionRecord, Severity } from "../../types/telemetry";
import { NA, TONE_COLOR, fmtBytes, fmtDateTime, fmtDuration, fmtPercent } from "./format";
import { SectionCard, SubHeading, TextButton } from "./ui";

const SEVERITY_COLOR: Record<Severity, string> = {
  info: "var(--tel-accent-2)",
  warning: TONE_COLOR.warn,
  critical: TONE_COLOR.bad,
};

const ROUTE_LABEL: Record<string, string> = {
  processes: "Open Processes",
  startup: "Open Startup",
  storage: "Open Storage",
};

const InsightRow: React.FC<{ insight: Insight }> = ({ insight }) => {
  const setRoute = useProcessStore((s) => s.setRoute);
  return (
    <li className="flex gap-2.5 border-t py-2.5 first:border-t-0" style={{ borderColor: "var(--tel-border)" }}>
      <span className="mt-1 h-2 w-2 shrink-0 rounded-full" style={{ background: SEVERITY_COLOR[insight.severity] }} aria-hidden="true" />
      <div className="min-w-0 flex-1">
        <div className="text-xs font-semibold">{insight.title}</div>
        <p className="tel-selectable mt-0.5 text-[11px] leading-relaxed text-[var(--tel-text-2)]">{insight.explanation}</p>
        {insight.recommendation && (
          <p className="tel-selectable mt-0.5 text-[11px] leading-relaxed text-[var(--tel-text)]">{insight.recommendation}</p>
        )}
        {insight.actionRoute && ROUTE_LABEL[insight.actionRoute] && (
          <TextButton className="mt-1.5" onClick={() => setRoute(insight.actionRoute as AppRoute)}>
            {ROUTE_LABEL[insight.actionRoute]}
          </TextButton>
        )}
      </div>
    </li>
  );
};

type MetricRow = {
  label: string;
  pick: (s: SessionRecord) => number | null;
  format: (v: number | null) => string;
  /** True when a higher number is worse. */
  higherIsWorse: boolean;
};

const ROWS: MetricRow[] = [
  { label: "CPU average", pick: (s) => s.summary.cpuAvg, format: (v) => fmtPercent(v), higherIsWorse: true },
  { label: "CPU peak", pick: (s) => s.summary.cpuMax, format: (v) => fmtPercent(v), higherIsWorse: true },
  { label: "Memory average", pick: (s) => s.summary.memoryAvg, format: (v) => fmtPercent(v), higherIsWorse: true },
  { label: "Memory peak", pick: (s) => s.summary.memoryMax, format: (v) => fmtPercent(v), higherIsWorse: true },
  { label: "GPU average", pick: (s) => s.summary.gpuAvg, format: (v) => fmtPercent(v), higherIsWorse: false },
  { label: "Strain average", pick: (s) => s.summary.strainAvg, format: (v) => fmtPercent(v), higherIsWorse: true },
  { label: "Strain peak", pick: (s) => s.summary.strainMax, format: (v) => fmtPercent(v), higherIsWorse: true },
  { label: "Time under high strain", pick: (s) => s.summary.elevatedSeconds, format: (v) => (v === null ? NA : fmtDuration(v)), higherIsWorse: true },
  { label: "Disk active (average)", pick: (s) => s.summary.diskActiveAvg, format: (v) => fmtPercent(v), higherIsWorse: true },
  { label: "Warnings", pick: (s) => s.summary.warningEvents, format: (v) => (v === null ? NA : String(v)), higherIsWorse: true },
  { label: "Critical events", pick: (s) => s.summary.criticalEvents, format: (v) => (v === null ? NA : String(v)), higherIsWorse: true },
  { label: "Downloaded", pick: (s) => s.summary.downloadedBytes, format: (v) => fmtBytes(v), higherIsWorse: false },
  { label: "Uploaded", pick: (s) => s.summary.uploadedBytes, format: (v) => fmtBytes(v), higherIsWorse: false },
];

const SessionLabel: React.FC<{ s: SessionRecord }> = ({ s }) => (
  <div>
    <div className="font-medium">{s.current ? "This session" : fmtDateTime(s.startedMs)}</div>
    <div className="text-[10px] font-normal text-[var(--tel-muted)]">{fmtDuration((s.endedMs - s.startedMs) / 1000)} long</div>
  </div>
);

const SessionComparison: React.FC = () => {
  const sessions = useTelemetryStore((s) => s.sessions);
  const [otherId, setOtherId] = useState<number | null>(null);
  const current = sessions.find((s) => s.current);
  const others = sessions.filter((s) => !s.current && s.summary.samples >= 30);
  const other = others.find((s) => s.id === otherId) ?? others[0];

  if (!current) {
    return <p className="text-[11px] text-[var(--tel-muted)]">Session history is not stored on this PC, so there is nothing to compare.</p>;
  }
  if (!other) {
    return <p className="text-[11px] text-[var(--tel-muted)]">There is no earlier session with enough readings yet. Sessions are saved each time ASAO runs.</p>;
  }
  return (
    <div className="overflow-x-auto">
      <div className="mb-2 flex items-center gap-2 text-[11px] text-[var(--tel-text-2)]">
        <label htmlFor="tel-compare">Compare with</label>
        <select
          id="tel-compare"
          value={other.id}
          onChange={(e) => setOtherId(Number(e.target.value))}
          className="rounded border px-1.5 py-0.5 text-[11px]"
          style={{ background: "var(--tel-elevated)", borderColor: "var(--tel-border-strong)", color: "var(--tel-text)" }}
        >
          {others.map((s) => (
            <option key={s.id} value={s.id}>
              {fmtDateTime(s.startedMs)} ({fmtDuration((s.endedMs - s.startedMs) / 1000)})
            </option>
          ))}
        </select>
      </div>
      <table className="w-full text-[11px]">
        <thead>
          <tr className="text-left text-[var(--tel-muted)]">
            <th className="pb-1 font-normal">Measure</th>
            <th className="pb-1 text-right"><SessionLabel s={current} /></th>
            <th className="pb-1 text-right"><SessionLabel s={other} /></th>
            <th className="pb-1 text-right font-normal">Change</th>
          </tr>
        </thead>
        <tbody>
          {ROWS.map((r) => {
            const a = r.pick(current);
            const b = r.pick(other);
            const delta = a !== null && b !== null ? a - b : null;
            const meaningful = delta !== null && Math.abs(delta) > Math.max(1, Math.abs(b ?? 0) * 0.05);
            const worse = meaningful && (delta! > 0) === r.higherIsWorse;
            return (
              <tr key={r.label} className="border-t" style={{ borderColor: "var(--tel-border)" }}>
                <td className="py-1">{r.label}</td>
                <td className="py-1 text-right font-medium">{r.format(a)}</td>
                <td className="py-1 text-right">{r.format(b)}</td>
                <td
                  className="py-1 text-right"
                  style={{ color: !meaningful || r.label.includes("Down") || r.label.includes("Up") ? "var(--tel-muted)" : worse ? TONE_COLOR.warn : TONE_COLOR.good }}
                >
                  {!meaningful ? "Similar" : delta! > 0 ? "Higher" : "Lower"}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
};

export const InsightsSection: React.FC = () => {
  const insights = useTelemetryStore((s) => s.insights);
  const correlations = useTelemetryStore((s) => s.correlations);
  const snapshot = useTelemetryStore((s) => s.snapshot);
  const range = useTelemetryStore((s) => s.range);
  const exportReport = useTelemetryStore((s) => s.exportReport);
  const message = useTelemetryStore((s) => s.exportMessage);
  const [busy, setBusy] = useState<"json" | "csv" | null>(null);

  const sorted = useMemo(() => insights, [insights]);

  const run = async (format: "json" | "csv") => {
    setBusy(format);
    const path = await exportReport(format);
    setBusy(null);
    if (path) {
      try {
        await revealItemInDir(path);
      } catch {
        // The report is saved. The message below still shows where.
      }
    }
  };

  return (
    <SectionCard
      id="tel-insights"
      title="Insights and reports"
      subtitle="Explanations written from the readings above. Correlation shows what moves together, not what causes what."
      actions={
        <TextButton
          variant="primary"
          disabled={!snapshot}
          onClick={() => snapshot && askNyra(telemetryPrompt(snapshot, insights))}
        >
          Ask Cal to explain
        </TextButton>
      }
    >
      <div className="grid grid-cols-1 gap-5 xl:grid-cols-2">
        <div>
          <SubHeading>What the readings mean</SubHeading>
          <ul>
            {sorted.map((i) => (
              <InsightRow key={i.id} insight={i} />
            ))}
          </ul>
        </div>
        <div>
          <SubHeading>Readings that move together (last 15 minutes)</SubHeading>
          {correlations.length === 0 ? (
            <p className="text-[11px] text-[var(--tel-muted)]">No pair of readings has moved together strongly yet.</p>
          ) : (
            <ul className="space-y-1.5">
              {correlations.slice(0, 6).map((c) => (
                <li key={`${c.a}-${c.b}`} className="flex items-baseline justify-between gap-3 text-xs">
                  <span className="text-[var(--tel-text-2)]">{c.description}</span>
                  <span className="shrink-0 font-medium" title={`${c.samples} samples`}>
                    r = {c.coefficient.toFixed(2)}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>

      <div className="mt-5">
        <SubHeading>Compare sessions</SubHeading>
        <SessionComparison />
      </div>

      <div className="mt-5 border-t pt-3" style={{ borderColor: "var(--tel-border)" }}>
        <SubHeading>Export</SubHeading>
        <div className="flex flex-wrap items-center gap-2">
          <TextButton onClick={() => void run("json")} disabled={busy !== null}>
            {busy === "json" ? "Saving..." : `Full report (JSON), ${RANGE_LABEL[range].toLowerCase()}`}
          </TextButton>
          <TextButton onClick={() => void run("csv")} disabled={busy !== null}>
            {busy === "csv" ? "Saving..." : `Readings (CSV), ${RANGE_LABEL[range].toLowerCase()}`}
          </TextButton>
          {message && (
            <span role="status" className="text-[11px]" style={{ color: message.kind === "ok" ? "var(--tel-good)" : "var(--tel-bad)" }}>
              {message.text} {message.path ?? ""}
            </span>
          )}
        </div>
      </div>
    </SectionCard>
  );
};
