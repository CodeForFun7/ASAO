import React from "react";
import { LineChart, type SeriesDef } from "./charts";
import { RangeSelector, SectionCard } from "./ui";
import { useSeries } from "./useSeries";
import { RANGE_LABEL, useTelemetryStore } from "../../stores/telemetry-store";

export const SERIES_COLORS = {
  cpu: "var(--tel-cpu)",
  ram: "var(--tel-ram)",
  gpu: "var(--tel-gpu)",
  disk: "var(--tel-disk)",
  net: "var(--tel-net)",
  strain: "var(--tel-strain)",
};

const SERIES: SeriesDef[] = [
  { key: "cpu.usage", label: "CPU", color: SERIES_COLORS.cpu, unit: "percent" },
  { key: "mem.usage", label: "RAM", color: SERIES_COLORS.ram, unit: "percent" },
  { key: "gpu.usage", label: "GPU", color: SERIES_COLORS.gpu, unit: "percent" },
  { key: "strain.score", label: "System Strain", color: SERIES_COLORS.strain, unit: "percent" },
  { key: "disk.read", label: "Disk read", color: SERIES_COLORS.disk, unit: "rate", group: "disk" },
  { key: "disk.write", label: "Disk write", color: SERIES_COLORS.disk, unit: "rate", group: "disk", dashed: true },
  { key: "net.down", label: "Download", color: SERIES_COLORS.net, unit: "rate", group: "net" },
  { key: "net.up", label: "Upload", color: SERIES_COLORS.net, unit: "rate", group: "net", dashed: true },
];

const KEYS = SERIES.map((s) => s.key);

export const PerformanceGraph: React.FC = () => {
  const data = useSeries(KEYS);
  const range = useTelemetryStore((s) => s.range);
  const source = useTelemetryStore((s) => s.remote?.source);
  return (
    <SectionCard
      id="tel-performance"
      title="Real-time performance"
      subtitle={
        <>
          Last {RANGE_LABEL[range].toLowerCase()}
          {range === "session" ? " (since ASAO started)" : ""}. Dashed lines are write and upload.
          {source && range !== "1m" && range !== "5m" && range !== "15m" ? ` Source: ${source}.` : ""}
        </>
      }
      actions={<RangeSelector />}
    >
      <LineChart
        data={data}
        series={SERIES}
        height={260}
        stats
        initiallyHidden={["disk.read", "disk.write", "net.down", "net.up"]}
        ariaLabel="Performance graph"
        unavailableText="No readings in this range yet."
      />
    </SectionCard>
  );
};
