import React, { useEffect, useMemo, useState } from "react";
import { AlertOctagon, AlertTriangle, Info } from "lucide-react";
import { useTelemetryStore } from "../../stores/telemetry-store";
import type { EventThresholds, Severity, TelemetryEvent } from "../../types/telemetry";
import { TONE_COLOR, fmtClock, fmtDateTime, fmtDuration } from "./format";
import { SectionCard, Segmented, TextButton } from "./ui";

const SEVERITY_COLOR: Record<Severity, string> = {
  info: "var(--tel-accent-2)",
  warning: TONE_COLOR.warn,
  critical: TONE_COLOR.bad,
};

const SEVERITY_LABEL: Record<Severity, string> = { info: "Info", warning: "Warning", critical: "Critical" };

const SeverityIcon: React.FC<{ severity: Severity }> = ({ severity }) => {
  const props = { className: "h-4 w-4 shrink-0", style: { color: SEVERITY_COLOR[severity] }, "aria-hidden": true as const };
  if (severity === "critical") return <AlertOctagon {...props} />;
  if (severity === "warning") return <AlertTriangle {...props} />;
  return <Info {...props} />;
};

const METRIC_LABEL: Record<string, string> = {
  "cpu.usage": "CPU use",
  "cpu.temp": "CPU temperature",
  "cpu.clock": "CPU clock",
  "mem.usage": "Memory use",
  "gpu.usage": "GPU use",
  "gpu.temp": "GPU temperature",
  "gpu.clock": "GPU clock",
  "disk.response": "Disk response time",
  "net.down": "Network",
  "battery.percent": "Battery",
  "strain.score": "System strain",
};

function metricLabel(metric: string): string {
  if (METRIC_LABEL[metric]) return METRIC_LABEL[metric];
  if (metric.startsWith("bottleneck.")) return `${metric.slice(11)} bottleneck`;
  if (metric.startsWith("temp.")) return "Drive temperature";
  return metric;
}

const EventRow: React.FC<{ e: TelemetryEvent }> = ({ e }) => {
  const open = e.endedMs === null;
  const duration = e.endedMs !== null ? (e.endedMs - e.timestampMs) / 1000 : null;
  return (
    <li className="flex gap-2.5 border-t py-2.5 first:border-t-0" style={{ borderColor: "var(--tel-border)" }}>
      <SeverityIcon severity={e.severity} />
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-baseline gap-x-2">
          <span className="text-xs font-semibold">{e.title}</span>
          <span className="text-[10px] uppercase tracking-wide" style={{ color: SEVERITY_COLOR[e.severity] }}>
            {SEVERITY_LABEL[e.severity]}
          </span>
        </div>
        <p className="tel-selectable mt-0.5 text-[11px] leading-relaxed text-[var(--tel-text-2)]">{e.detail}</p>
        <p className="mt-0.5 text-[10px] text-[var(--tel-muted)]">
          {fmtDateTime(e.timestampMs)} {fmtClock(e.timestampMs)} - {metricLabel(e.metric)}
          {duration !== null && duration >= 1 ? ` - lasted ${fmtDuration(duration)}` : ""}
          {open && e.timestampMs > Date.now() - 6 * 3600_000 && isSustainedKind(e.kind) ? " - ongoing" : ""}
        </p>
      </div>
    </li>
  );
};

/** Instant events (network and battery changes) never have an end time. */
function isSustainedKind(kind: string): boolean {
  return !(kind.startsWith("network-") || kind.startsWith("battery-"));
}

const NumberField: React.FC<{
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  unit: string;
  onChange: (v: number) => void;
}> = ({ label, value, min, max, step = 1, unit, onChange }) => (
  <label className="flex items-center justify-between gap-2 text-[11px] text-[var(--tel-text-2)]">
    <span>{label}</span>
    <span className="inline-flex items-center gap-1">
      <input
        type="number"
        value={value}
        min={min}
        max={max}
        step={step}
        onChange={(e) => {
          const v = Number(e.target.value);
          if (Number.isFinite(v)) onChange(Math.min(max, Math.max(min, v)));
        }}
        className="w-16 rounded border px-1.5 py-0.5 text-right text-xs"
        style={{ background: "var(--tel-elevated)", borderColor: "var(--tel-border-strong)", color: "var(--tel-text)" }}
      />
      <span className="w-7 text-[var(--tel-muted)]">{unit}</span>
    </span>
  </label>
);

const ThresholdEditor: React.FC = () => {
  const stored = useTelemetryStore((s) => s.thresholds);
  const save = useTelemetryStore((s) => s.saveThresholds);
  const [draft, setDraft] = useState<EventThresholds | null>(stored);
  const [state, setState] = useState<"idle" | "saving" | "saved" | "error">("idle");
  useEffect(() => setDraft(stored), [stored]);
  if (!draft) return null;
  const set = <K extends keyof EventThresholds>(key: K, value: EventThresholds[K]) => setDraft({ ...draft, [key]: value });

  return (
    <details className="mt-3">
      <summary className="cursor-pointer text-[11px] text-[var(--tel-text-2)]">Event thresholds</summary>
      <div className="mt-2 grid grid-cols-1 gap-x-8 gap-y-1.5 md:grid-cols-2">
        <NumberField label="CPU above" value={draft.cpuPercent} min={50} max={100} unit="%" onChange={(v) => set("cpuPercent", v)} />
        <NumberField label="for at least" value={draft.cpuSeconds} min={5} max={600} unit="s" onChange={(v) => set("cpuSeconds", v)} />
        <NumberField label="Memory above" value={draft.memoryPercent} min={50} max={100} unit="%" onChange={(v) => set("memoryPercent", v)} />
        <NumberField label="for at least" value={draft.memorySeconds} min={5} max={600} unit="s" onChange={(v) => set("memorySeconds", v)} />
        <NumberField label="GPU above" value={draft.gpuPercent} min={50} max={100} unit="%" onChange={(v) => set("gpuPercent", v)} />
        <NumberField label="for at least" value={draft.gpuSeconds} min={5} max={600} unit="s" onChange={(v) => set("gpuSeconds", v)} />
        <NumberField label="GPU temperature above" value={draft.gpuTempC} min={50} max={120} unit="C" onChange={(v) => set("gpuTempC", v)} />
        <NumberField label="CPU temperature above" value={draft.cpuTempC} min={50} max={120} unit="C" onChange={(v) => set("cpuTempC", v)} />
        <NumberField label="Drive temperature above" value={draft.driveTempC} min={40} max={100} unit="C" onChange={(v) => set("driveTempC", v)} />
        <NumberField label="Disk response above" value={draft.diskResponseMs} min={5} max={2000} unit="ms" onChange={(v) => set("diskResponseMs", v)} />
        <NumberField label="for at least" value={draft.diskSeconds} min={5} max={600} unit="s" onChange={(v) => set("diskSeconds", v)} />
        <NumberField label="Critical strain for" value={draft.strainCriticalSeconds} min={3} max={600} unit="s" onChange={(v) => set("strainCriticalSeconds", v)} />
        <NumberField label="Battery low at" value={draft.batteryLowPercent} min={5} max={50} unit="%" onChange={(v) => set("batteryLowPercent", v)} />
        <label className="flex items-center gap-2 text-[11px] text-[var(--tel-text-2)] md:col-span-2">
          <input type="checkbox" checked={draft.instantThresholds} onChange={(e) => set("instantThresholds", e.target.checked)} />
          Raise temperature events on a single reading instead of after the usual wait
        </label>
      </div>
      <div className="mt-2 flex items-center gap-2">
        <TextButton
          variant="primary"
          disabled={state === "saving"}
          onClick={() => {
            setState("saving");
            save(draft)
              .then(() => setState("saved"))
              .catch(() => setState("error"));
          }}
        >
          Save thresholds
        </TextButton>
        <TextButton onClick={() => setDraft(stored)}>Reset changes</TextButton>
        {state === "saved" && <span className="text-[11px] text-[var(--tel-good)]">Saved</span>}
        {state === "error" && <span className="text-[11px] text-[var(--tel-bad)]">Could not save</span>}
      </div>
      <p className="mt-1 text-[10px] text-[var(--tel-muted)]">
        A reading must stay past its limit for the whole time before an event is raised, so a brief spike never creates one.
      </p>
    </details>
  );
};

type Filter = "all" | "warnings" | "critical";

export const EventsSection: React.FC = () => {
  const events = useTelemetryStore((s) => s.events);
  const [filter, setFilter] = useState<Filter>("all");
  const shown = useMemo(
    () =>
      events.filter((e) =>
        filter === "all" ? true : filter === "warnings" ? e.severity !== "info" : e.severity === "critical"
      ),
    [events, filter]
  );
  return (
    <SectionCard
      id="tel-events"
      title="Event timeline"
      subtitle="Sustained conditions and changes. Isolated spikes do not create events."
      actions={
        <Segmented
          label="Event filter"
          value={filter}
          onChange={setFilter}
          options={[
            { id: "all", label: "All" },
            { id: "warnings", label: "Warnings" },
            { id: "critical", label: "Critical" },
          ]}
        />
      }
    >
      {shown.length === 0 ? (
        <p className="py-6 text-center text-xs text-[var(--tel-muted)]" role="status">
          {events.length === 0 ? "No events yet. Nothing has stayed past its threshold." : "No events match this filter."}
        </p>
      ) : (
        <ul className="max-h-[420px] overflow-y-auto pr-1">
          {shown.slice(0, 100).map((e) => (
            <EventRow key={e.id} e={e} />
          ))}
        </ul>
      )}
      <ThresholdEditor />
    </SectionCard>
  );
};
