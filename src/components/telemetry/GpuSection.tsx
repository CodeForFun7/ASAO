import React from "react";
import { useTelemetryStore } from "../../stores/telemetry-store";
import type { GpuAdapterTelemetry } from "../../types/telemetry";
import { LineChart } from "./charts";
import { fmtBytes, fmtMhz, fmtPercent, fmtTemp, fmtWatts, loadTone } from "./format";
import { SERIES_COLORS } from "./PerformanceGraph";
import { Badge, KeyValue, ProgressBarRow, SectionCard, Stat, SubHeading } from "./ui";
import { useSeries } from "./useSeries";

const NO_SENSOR = "This GPU's driver does not report this to normal programs. NVIDIA drivers do.";

const AdapterDetails: React.FC<{ g: GpuAdapterTelemetry; primary: boolean }> = ({ g, primary }) => {
  const hasOwnMemory = (g.vramTotalBytes ?? 0) >= 512 * 1024 * 1024;
  return (
    <div className="tel-card-elevated p-3">
      <div className="mb-2 flex items-center justify-between gap-2">
        <div className="min-w-0">
          <div className="truncate text-sm font-semibold">{g.name}</div>
          <div className="text-[11px] text-[var(--tel-muted)]">
            {g.vendor}
            {hasOwnMemory ? " dedicated graphics" : " integrated graphics, shares system memory"}
            {primary ? "" : " (not the main adapter)"}
          </div>
        </div>
        {g.thermalThrottling === true && <Badge tone="bad">Thermal throttling</Badge>}
      </div>
      <div className="grid grid-cols-1 gap-x-10 sm:grid-cols-2 xl:grid-cols-3">
        <KeyValue label="Utilization" value={fmtPercent(g.usagePercent)} reason="GPU engine counters are not available." />
        <KeyValue label="3D" value={fmtPercent(g.usage3dPercent)} reason="GPU engine counters are not available." />
        <KeyValue label="Compute" value={fmtPercent(g.usageComputePercent)} reason="GPU engine counters are not available." />
        <KeyValue label="Copy" value={fmtPercent(g.usageCopyPercent)} reason="GPU engine counters are not available." />
        <KeyValue label="Video" value={fmtPercent(g.usageVideoPercent)} reason="GPU engine counters are not available." />
        <KeyValue label="Dedicated memory" value={g.vramUsedBytes !== null ? `${fmtBytes(g.vramUsedBytes)}${hasOwnMemory ? ` of ${fmtBytes(g.vramTotalBytes)}` : ""}` : "N/A"} reason="GPU memory counters are not available." />
        <KeyValue label="Shared memory" value={g.sharedUsedBytes !== null ? `${fmtBytes(g.sharedUsedBytes)} of ${fmtBytes(g.sharedTotalBytes)}` : "N/A"} reason="GPU memory counters are not available." />
        <KeyValue label="Temperature" value={fmtTemp(g.temperatureC)} reason={NO_SENSOR} />
        <KeyValue label="Hotspot" value={fmtTemp(g.hotspotC)} reason="Neither Windows nor NVIDIA's command-line tool reports a hotspot reading." />
        <KeyValue label="Fan" value={g.fanRpm !== null ? `${g.fanRpm.toFixed(0)} RPM` : g.fanPercent !== null ? `${g.fanPercent.toFixed(0)}%` : "N/A"} reason={NO_SENSOR} />
        <KeyValue label="Core clock" value={fmtMhz(g.coreClockMhz)} reason={NO_SENSOR} />
        <KeyValue label="Memory clock" value={fmtMhz(g.memoryClockMhz)} reason={NO_SENSOR} />
        <KeyValue label="Power" value={fmtWatts(g.powerW)} reason={NO_SENSOR} />
        <KeyValue label="Sensor source" value={g.sensorSource ?? "N/A"} />
      </div>
      {g.vramTotalBytes && hasOwnMemory && g.vramUsedBytes !== null && (
        <div className="mt-2">
          <ProgressBarRow
            label="Dedicated memory"
            value={(g.vramUsedBytes / g.vramTotalBytes) * 100}
            color="var(--tel-gpu)"
            right={`${fmtBytes(g.vramUsedBytes)} / ${fmtBytes(g.vramTotalBytes)}`}
          />
        </div>
      )}
    </div>
  );
};

export const GpuSection: React.FC = () => {
  const gpu = useTelemetryStore((s) => s.snapshot?.gpu);
  const stats = useTelemetryStore((s) => s.snapshot?.sessionStats);
  const usage = useSeries(["gpu.usage"]);
  const vram = useSeries(["gpu.vram"]);
  const temp = useSeries(["gpu.temp"]);
  const clock = useSeries(["gpu.clock"]);
  const power = useSeries(["gpu.power"]);
  if (!gpu) return <SectionCard id="tel-gpu" title="GPU"><div className="tel-skeleton h-40" aria-busy="true" /></SectionCard>;

  const primary = gpu.primary !== null ? gpu.adapters[gpu.primary] : undefined;
  if (gpu.adapters.length === 0 && gpu.usage === null) return null;

  const has = (w: typeof usage, key: string) => (w.stats[key]?.samples ?? 0) > 0;
  const vramTotal = primary?.vramTotalBytes ?? undefined;
  const hasOwnMemory = (vramTotal ?? 0) >= 512 * 1024 * 1024;

  return (
    <SectionCard
      id="tel-gpu"
      title="GPU"
      subtitle={primary ? `${primary.name}${gpu.adapters.length > 1 ? ` and ${gpu.adapters.length - 1} more` : ""}` : undefined}
    >
      <div className="grid grid-cols-3 gap-x-4 gap-y-3 text-center">
        <Stat label="Utilization" value={fmtPercent(gpu.usage)} tone={gpu.usage === null ? undefined : loadTone(gpu.usage, 85, 97)} reason="GPU engine counters are not available." />
        <Stat label="Peak" value={fmtPercent(stats?.["gpu.usage"]?.max ?? null)} sub="since ASAO started" />
        <Stat label="Average" value={fmtPercent(stats?.["gpu.usage"]?.avg ?? null)} sub="since ASAO started" />
      </div>

      <div className="space-y-3">
        {gpu.adapters.map((g, i) => (
          <AdapterDetails key={`${g.name}-${i}`} g={g} primary={i === gpu.primary} />
        ))}
      </div>

      <div className="grid grid-cols-1 gap-4 xl:grid-cols-2 xl:[&>*:last-child:nth-child(odd)]:col-span-2">
        <div>
          <SubHeading>Utilization</SubHeading>
          <LineChart
            data={usage}
            series={[{ key: "gpu.usage", label: "GPU (3D)", color: SERIES_COLORS.gpu, unit: "percent" }]}
            height={150}
            area
            legend={false}
            ariaLabel="GPU utilization"
          />
        </div>
        {(vram.stats["gpu.vram"]?.max ?? 0) > 0 && (
          <div>
            <SubHeading>{hasOwnMemory ? "Video memory" : "Dedicated video memory"}</SubHeading>
            <LineChart
              data={vram}
              series={[{ key: "gpu.vram", label: "Dedicated memory", color: SERIES_COLORS.gpu, unit: "bytes", max: hasOwnMemory ? vramTotal : undefined }]}
              height={150}
              legend={false}
              ariaLabel="GPU dedicated memory"
            />
          </div>
        )}
        {has(temp, "gpu.temp") && (
          <div>
            <SubHeading>Temperature</SubHeading>
            <LineChart
              data={temp}
              series={[{ key: "gpu.temp", label: "GPU", color: "var(--tel-warn)", unit: "celsius" }]}
              height={150}
              legend={false}
              marks={[{ value: 80, label: "Warm", color: "var(--tel-warn)" }]}
              ariaLabel="GPU temperature"
            />
          </div>
        )}
        {has(clock, "gpu.clock") && (
          <div>
            <SubHeading>Clock speed</SubHeading>
            <LineChart
              data={clock}
              series={[{ key: "gpu.clock", label: "Core clock", color: SERIES_COLORS.gpu, unit: "mhz" }]}
              height={150}
              legend={false}
              ariaLabel="GPU clock speed"
            />
          </div>
        )}
        {has(power, "gpu.power") && (
          <div>
            <SubHeading>Power</SubHeading>
            <LineChart
              data={power}
              series={[{ key: "gpu.power", label: "Power draw", color: SERIES_COLORS.gpu, unit: "watts" }]}
              height={150}
              legend={false}
              ariaLabel="GPU power draw"
            />
          </div>
        )}
      </div>
    </SectionCard>
  );
};
