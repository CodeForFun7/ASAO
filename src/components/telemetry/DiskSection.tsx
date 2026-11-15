import React from "react";
import { useTelemetryStore } from "../../stores/telemetry-store";
import type { DiskEntry, DriveHealth } from "../../types/telemetry";
import { Donut, LineChart, type DonutSegment } from "./charts";
import {
  NA,
  fmtBytes,
  fmtCount,
  fmtDuration,
  fmtMs,
  fmtNumber,
  fmtPercent,
  fmtRate,
  fmtTemp,
  loadTone,
  tempTone,
} from "./format";
import { SERIES_COLORS } from "./PerformanceGraph";
import { Badge, KeyValue, ProgressBarRow, SectionCard, Stat, SubHeading, TextButton, Unavailable } from "./ui";
import { useSeries } from "./useSeries";

const HEALTH_TONE: Record<string, "good" | "warn" | "bad"> = { Healthy: "good", Warning: "warn", Unhealthy: "bad" };

const DriveHealthPanel: React.FC<{ disk: DiskEntry; health: DriveHealth | undefined }> = ({ disk, health }) => {
  if (!health) return <p className="text-[11px] text-[var(--tel-muted)]">Health has not been read yet.</p>;
  const nvme = health.nvme;
  return (
    <div className="mt-2 rounded-md border p-2" style={{ borderColor: "var(--tel-border)" }}>
      <div className="mb-1 flex items-center justify-between">
        <span className="text-[11px] font-medium text-[var(--tel-text-2)]">Drive health</span>
        {health.healthStatus ? (
          <Badge tone={HEALTH_TONE[health.healthStatus] ?? "neutral"}>{health.healthStatus}</Badge>
        ) : (
          <span className="text-[11px] text-[var(--tel-muted)]">{NA}</span>
        )}
      </div>
      <div className="grid grid-cols-2 gap-x-4">
        <KeyValue label="Wear (life used)" value={health.wearPercent !== null ? `${health.wearPercent.toFixed(0)}%` : NA} reason="The drive did not report wear." />
        <KeyValue label="Power-on time" value={health.powerOnHours !== null ? fmtDuration(health.powerOnHours * 3600) : NA} reason="The drive did not report power-on hours." />
        {nvme && <KeyValue label="Spare capacity" value={`${nvme.availableSparePercent}%`} />}
        {nvme && <KeyValue label="Unsafe shutdowns" value={fmtCount(nvme.unsafeShutdowns)} />}
        {nvme && <KeyValue label="Media errors" value={fmtCount(nvme.mediaErrors)} />}
        {nvme && <KeyValue label="Data written" value={fmtBytes(nvme.dataWrittenBytes)} />}
        {nvme && <KeyValue label="Data read" value={fmtBytes(nvme.dataReadBytes)} />}
        {!nvme && <KeyValue label="Read errors" value={fmtCount(health.readErrors)} reason="Windows needs administrator rights for error counters on this drive." />}
        {!nvme && <KeyValue label="Write errors" value={fmtCount(health.writeErrors)} reason="Windows needs administrator rights for error counters on this drive." />}
      </div>
      {nvme && nvme.criticalWarning !== 0 && (
        <p className="mt-1 text-[11px]" style={{ color: "var(--tel-bad)" }}>
          The drive reports a critical warning (code {nvme.criticalWarning}).
        </p>
      )}
      <p className="mt-1 text-[10px] text-[var(--tel-muted)]">Source: {health.source}</p>
      {disk.mediaType === "HDD" && !health.nvme && health.wearPercent === null && (
        <p className="mt-1 text-[10px] text-[var(--tel-muted)]">Full SMART attributes for SATA drives need administrator rights.</p>
      )}
    </div>
  );
};

const DiskCard: React.FC<{ disk: DiskEntry; health: DriveHealth | undefined }> = ({ disk, health }) => {
  const segments: DonutSegment[] = [
    { label: "Used", value: disk.usedBytes, color: "var(--tel-disk)" },
    { label: "Free", value: disk.freeBytes, color: "var(--tel-track)" },
  ];
  const volumeTotal = disk.usedBytes + disk.freeBytes;
  const usedPct = volumeTotal > 0 ? (disk.usedBytes / volumeTotal) * 100 : null;
  return (
    <div className="tel-card-elevated p-3">
      <div className="mb-2 flex flex-wrap items-center gap-2">
        <span className="text-sm font-semibold">{disk.model}</span>
        <Badge tone="neutral">{disk.mediaType === "Unknown" ? "Type unknown" : disk.mediaType}</Badge>
        <span className="text-[11px] text-[var(--tel-muted)]">
          Disk {disk.number} - {disk.busType}
          {disk.driveLetters.length ? ` - ${disk.driveLetters.join(", ")}` : ""}
        </span>
      </div>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-[auto_1fr]">
        <div className="flex justify-center">
          <Donut
            segments={segments}
            size={112}
            thickness={12}
            label={`Capacity of disk ${disk.number}`}
            center={
              <>
                <div className="text-base font-semibold">{usedPct === null ? NA : `${usedPct.toFixed(0)}%`}</div>
                <div className="text-[10px] text-[var(--tel-muted)]">used</div>
              </>
            }
          />
        </div>
        <div className="min-w-0">
          <KeyValue label="Capacity" value={fmtBytes(disk.capacityBytes > 0 ? disk.capacityBytes : volumeTotal)} reason="Windows did not report the size of this drive." />
          <KeyValue label="Used (partitions)" value={fmtBytes(disk.usedBytes)} />
          <KeyValue label="Free" value={fmtBytes(disk.freeBytes)} />
          <KeyValue
            label="Temperature"
            value={disk.temperatureC !== null ? <span style={{ color: tempTone(disk.temperatureC, 70, 80) === "good" ? undefined : "var(--tel-warn)" }}>{fmtTemp(disk.temperatureC)}</span> : NA}
            reason="This drive does not answer temperature queries without administrator rights."
          />
          <KeyValue label="Read" value={fmtRate(disk.activity?.readBytesPerSec)} reason="Disk counters are not available." />
          <KeyValue label="Write" value={fmtRate(disk.activity?.writeBytesPerSec)} reason="Disk counters are not available." />
        </div>
      </div>
      {disk.partitions.length > 0 && (
        <div className="mt-3 space-y-2">
          <SubHeading>Partitions</SubHeading>
          {disk.partitions.map((p) => (
            <ProgressBarRow
              key={p.drive}
              label={`${p.drive} ${p.label}${p.fileSystem ? ` (${p.fileSystem})` : ""}`}
              value={p.totalBytes > 0 ? (p.usedBytes / p.totalBytes) * 100 : null}
              color={p.totalBytes > 0 && p.usedBytes / p.totalBytes > 0.9 ? "var(--tel-bad)" : "var(--tel-disk)"}
              right={`${fmtBytes(p.usedBytes)} used of ${fmtBytes(p.totalBytes)}, ${fmtBytes(p.freeBytes)} free`}
            />
          ))}
        </div>
      )}
      <DriveHealthPanel disk={disk} health={health} />
    </div>
  );
};

export const DiskSection: React.FC = () => {
  const disk = useTelemetryStore((s) => s.snapshot?.disk);
  const health = useTelemetryStore((s) => s.driveHealth);
  const healthLoading = useTelemetryStore((s) => s.driveHealthLoading);
  const healthError = useTelemetryStore((s) => s.driveHealthError);
  const loadHealth = useTelemetryStore((s) => s.loadDriveHealth);
  const speed = useSeries(["disk.read", "disk.write"]);
  const active = useSeries(["disk.active"]);
  const response = useSeries(["disk.response"]);
  const queue = useSeries(["disk.queue", "disk.iops"]);
  if (!disk) return <SectionCard id="tel-disk" title="Disk"><div className="tel-skeleton h-40" aria-busy="true" /></SectionCard>;

  const t = disk.total;
  return (
    <SectionCard
      id="tel-disk"
      title="Disk"
      subtitle="Capacity is how much a drive holds. Activity is how busy it is right now."
      actions={
        <TextButton onClick={() => void loadHealth(true)} disabled={healthLoading}>
          {healthLoading ? "Reading health..." : "Refresh drive health"}
        </TextButton>
      }
    >
      <SubHeading>Activity (all disks)</SubHeading>
      {t ? (
        <div className="grid grid-cols-2 gap-x-4 gap-y-3 sm:grid-cols-4 lg:grid-cols-7">
          <Stat label="Read" value={fmtRate(t.readBytesPerSec)} />
          <Stat label="Write" value={fmtRate(t.writeBytesPerSec)} />
          <Stat label="Active time" value={fmtPercent(t.activePercent)} tone={loadTone(t.activePercent, 70, 95)} />
          <Stat label="Avg response" value={fmtMs(t.responseMs)} sub={`read ${fmtMs(t.readResponseMs)}, write ${fmtMs(t.writeResponseMs)}`} />
          <Stat label="Queue length" value={fmtNumber(t.queueLength, 2)} />
          <Stat label="Read IOPS" value={fmtCount(t.readIops)} />
          <Stat label="Write IOPS" value={fmtCount(t.writeIops)} />
        </div>
      ) : (
        <Unavailable compact title="Disk activity unavailable" reason="The Windows PhysicalDisk performance counters could not be read on this PC." />
      )}

      {healthError && (
        <p role="alert" className="mt-2 text-[11px]" style={{ color: "var(--tel-bad)" }}>
          {healthError}
        </p>
      )}

      <div className="mt-4 grid grid-cols-1 gap-3 xl:grid-cols-2">
        {disk.disks.length === 0 ? (
          <div className="xl:col-span-2">
            <Unavailable title="No physical disks found" reason="Windows did not list any physical drives to normal programs." />
          </div>
        ) : (
          disk.disks.map((d) => <DiskCard key={d.number} disk={d} health={health?.find((h) => h.number === d.number)} />)
        )}
      </div>

      {disk.otherVolumes.length > 0 && (
        <div className="mt-3">
          <SubHeading>Other volumes</SubHeading>
          <div className="space-y-2">
            {disk.otherVolumes.map((p) => (
              <ProgressBarRow
                key={p.drive}
                label={`${p.drive} ${p.label}`}
                value={p.totalBytes > 0 ? (p.usedBytes / p.totalBytes) * 100 : null}
                color="var(--tel-disk)"
                right={`${fmtBytes(p.usedBytes)} of ${fmtBytes(p.totalBytes)}`}
              />
            ))}
          </div>
        </div>
      )}

      <div className="mt-4 grid grid-cols-1 gap-4 xl:grid-cols-2">
        <div className="xl:col-span-2">
          <SubHeading>Read and write speed</SubHeading>
          <LineChart
            data={speed}
            series={[
              { key: "disk.read", label: "Read", color: SERIES_COLORS.disk, unit: "rate" },
              { key: "disk.write", label: "Write", color: SERIES_COLORS.disk, unit: "rate", dashed: true },
            ]}
            height={160}
            unavailableText="Disk counters are not available on this PC."
            ariaLabel="Disk read and write speed"
          />
        </div>
        <div>
          <SubHeading>Active time</SubHeading>
          <LineChart
            data={active}
            series={[{ key: "disk.active", label: "Active time", color: SERIES_COLORS.disk, unit: "percent" }]}
            height={140}
            area
            legend={false}
            ariaLabel="Disk active time"
          />
        </div>
        <div>
          <SubHeading>Response time</SubHeading>
          <LineChart
            data={response}
            series={[{ key: "disk.response", label: "Response", color: "var(--tel-accent-2)", unit: "ms" }]}
            height={140}
            legend={false}
            marks={[{ value: 50, label: "Slow", color: "var(--tel-warn)" }]}
            ariaLabel="Disk response time"
          />
        </div>
        <div className="xl:col-span-2">
          <SubHeading>Queue length and operations per second</SubHeading>
          <LineChart
            data={queue}
            series={[
              { key: "disk.queue", label: "Queue length", color: "var(--tel-accent)", unit: "count", group: "queue" },
              { key: "disk.iops", label: "IOPS", color: "var(--tel-net)", unit: "count", group: "iops", dashed: true },
            ]}
            height={120}
            stats={false}
            ariaLabel="Disk queue length and IOPS"
          />
        </div>
      </div>
    </SectionCard>
  );
};
