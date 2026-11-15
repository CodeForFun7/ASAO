import React from "react";
import { useTelemetryStore } from "../../stores/telemetry-store";
import { Donut, LineChart, type DonutSegment } from "./charts";
import { fmtBytes, fmtPercent, loadTone, titleCase } from "./format";
import { SERIES_COLORS } from "./PerformanceGraph";
import { Badge, KeyValue, SectionCard, Stat, SubHeading } from "./ui";
import { useSeries } from "./useSeries";

const PART_COLORS = {
  active: "var(--tel-ram)",
  modified: "var(--tel-accent)",
  standby: "var(--tel-accent-2)",
  free: "var(--tel-track)",
};

export const MemorySection: React.FC = () => {
  const mem = useTelemetryStore((s) => s.snapshot?.memory);
  const stats = useTelemetryStore((s) => s.snapshot?.sessionStats);
  const usage = useSeries(["mem.usage"]);
  const used = useSeries(["mem.used"]);
  const commit = useSeries(["mem.commit"]);
  if (!mem) return <SectionCard id="tel-memory" title="Memory"><div className="tel-skeleton h-40" aria-busy="true" /></SectionCard>;

  const usedVsAvailable: DonutSegment[] = [
    { label: "Used", value: mem.usedBytes, color: "var(--tel-ram)" },
    { label: "Available", value: mem.availableBytes, color: "var(--tel-track)" },
  ];
  // Four parts that never overlap and add up to the installed memory.
  const known = mem.freeBytes !== null && mem.standbyBytes !== null && mem.modifiedBytes !== null;
  const parts: DonutSegment[] = known
    ? [
        { label: "In use by programs", value: mem.activeBytes, color: PART_COLORS.active },
        { label: "Modified", value: mem.modifiedBytes ?? 0, color: PART_COLORS.modified },
        { label: "Standby (cached)", value: mem.standbyBytes ?? 0, color: PART_COLORS.standby },
        { label: "Free", value: mem.freeBytes ?? 0, color: PART_COLORS.free },
      ]
    : [];
  const level = mem.pressure.level;
  const pressureTone = level === "low" ? "good" : level === "moderate" ? "warn" : "bad";

  return (
    <SectionCard id="tel-memory" title="Memory" subtitle={`${fmtBytes(mem.totalBytes)} installed`}>
      <div className="grid grid-cols-1 gap-5 lg:grid-cols-[auto_1fr_1fr]">
        <div className="flex flex-col items-center gap-2">
          <Donut
            segments={usedVsAvailable}
            label="Used versus available memory"
            center={
              <>
                <div className="text-xl font-semibold">{fmtPercent(mem.usagePercent)}</div>
                <div className="text-[10px] text-[var(--tel-muted)]">in use</div>
              </>
            }
          />
          <div className="flex gap-3 text-[11px] text-[var(--tel-text-2)]">
            <span className="inline-flex items-center gap-1.5">
              <span className="h-2 w-2 rounded-full" style={{ background: "var(--tel-ram)" }} />
              Used {fmtBytes(mem.usedBytes)}
            </span>
            <span className="inline-flex items-center gap-1.5">
              <span className="h-2 w-2 rounded-full" style={{ background: "var(--tel-track)", border: "1px solid var(--tel-border-strong)" }} />
              Available {fmtBytes(mem.availableBytes)}
            </span>
          </div>
        </div>

        <div className="min-w-0">
          <SubHeading>Where the memory is</SubHeading>
          {known ? (
            <>
              <div className="flex h-3 w-full overflow-hidden rounded-full" style={{ background: "var(--tel-track)" }} role="img" aria-label="Memory composition">
                {parts.map((p) => (
                  <div key={p.label} title={`${p.label}: ${fmtBytes(p.value)}`} style={{ width: `${(p.value / mem.totalBytes) * 100}%`, background: p.color, transition: "width 0.5s ease" }} />
                ))}
              </div>
              <ul className="mt-2 space-y-0.5">
                {parts.map((p) => (
                  <li key={p.label} className="flex items-center justify-between text-xs">
                    <span className="inline-flex items-center gap-1.5 text-[var(--tel-text-2)]">
                      <span className="h-2 w-2 rounded-sm" style={{ background: p.color, border: p.label === "Free" ? "1px solid var(--tel-border-strong)" : undefined }} />
                      {p.label}
                    </span>
                    <span className="font-medium">{fmtBytes(p.value)}</span>
                  </li>
                ))}
              </ul>
              <p className="mt-2 text-[10px] leading-relaxed text-[var(--tel-muted)]">
                Used = in use + modified. Available = standby + free. Cached (standby + modified) overlaps Used by the modified pages, so it is not added again.
              </p>
            </>
          ) : (
            <p className="text-xs text-[var(--tel-muted)]">Memory list counters are not available on this PC.</p>
          )}
        </div>

        <div className="min-w-0">
          <SubHeading>Details</SubHeading>
          <KeyValue label="Total installed" value={fmtBytes(mem.totalBytes, 1)} />
          <KeyValue label="Used" value={fmtBytes(mem.usedBytes, 1)} />
          <KeyValue label="Available" value={fmtBytes(mem.availableBytes, 1)} />
          <KeyValue label="Free" value={fmtBytes(mem.freeBytes, 1)} reason="Memory list counters are not available." />
          <KeyValue label="Cached" value={fmtBytes(mem.cachedBytes, 1)} reason="Memory list counters are not available." />
          <KeyValue label="Committed" value={fmtBytes(mem.committedBytes, 1)} />
          <KeyValue label="Commit limit" value={fmtBytes(mem.commitLimitBytes, 1)} />
          <KeyValue
            label="Page file"
            value={mem.pageFileUsedBytes !== null ? `${fmtBytes(mem.pageFileUsedBytes, 1)} of ${fmtBytes(mem.pageFileTotalBytes, 1)}` : "N/A"}
          />
          <div className="mt-2 flex items-center justify-between gap-2">
            <span className="text-xs text-[var(--tel-text-2)]">Memory pressure</span>
            <Badge tone={pressureTone} title={mem.pressure.reason}>
              {titleCase(level)}
            </Badge>
          </div>
          <p className="mt-1 text-[11px] text-[var(--tel-muted)]">{mem.pressure.reason}</p>
        </div>
      </div>

      <div className="mt-4 grid grid-cols-2 gap-x-4 gap-y-3 sm:grid-cols-4">
        <Stat label="Peak use" value={fmtPercent(stats?.["mem.usage"]?.max ?? null)} sub="since ASAO started" />
        <Stat label="Average use" value={fmtPercent(stats?.["mem.usage"]?.avg ?? null)} sub="since ASAO started" />
        <Stat label="Lowest use" value={fmtPercent(stats?.["mem.usage"]?.min ?? null)} sub="since ASAO started" />
        <Stat label="Commit charge" value={fmtPercent(mem.commitPercent)} tone={loadTone(mem.commitPercent, 80, 95)} sub="of the commit limit" />
      </div>

      <div className="mt-4 grid grid-cols-1 gap-4 xl:grid-cols-2">
        <div>
          <SubHeading>Memory use</SubHeading>
          <LineChart
            data={usage}
            series={[{ key: "mem.usage", label: "Memory use", color: SERIES_COLORS.ram, unit: "percent" }]}
            height={150}
            area
            legend={false}
            ariaLabel="Memory use"
          />
        </div>
        <div>
          <SubHeading>Memory usage history</SubHeading>
          <LineChart
            data={used}
            series={[{ key: "mem.used", label: "Used", color: SERIES_COLORS.ram, unit: "bytes", max: mem.totalBytes }]}
            height={150}
            legend={false}
            ariaLabel="Used memory in bytes"
          />
        </div>
        <div className="xl:col-span-2">
          <SubHeading>Commit charge</SubHeading>
          <LineChart
            data={commit}
            series={[{ key: "mem.commit", label: "Committed", color: "var(--tel-accent-2)", unit: "percent" }]}
            height={110}
            legend={false}
            stats={false}
            marks={[{ value: 90, label: "90%", color: "var(--tel-warn)" }]}
            ariaLabel="Commit charge"
          />
        </div>
      </div>
    </SectionCard>
  );
};
