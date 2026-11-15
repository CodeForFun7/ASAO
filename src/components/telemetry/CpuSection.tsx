import React from "react";
import { useTelemetryStore } from "../../stores/telemetry-store";
import type { CpuTelemetry } from "../../types/telemetry";
import { LineChart } from "./charts";
import { fmtMhz, fmtPercent, fmtTemp, fmtWatts, loadTone, TONE_COLOR } from "./format";
import { SERIES_COLORS } from "./PerformanceGraph";
import { SectionCard, Stat, SubHeading } from "./ui";
import { useSeries } from "./useSeries";

const CoreGrid: React.FC<{ cpu: CpuTelemetry }> = ({ cpu }) => {
  return (
    <div
      className="grid gap-1.5"
      style={{ gridTemplateColumns: "repeat(auto-fill, minmax(54px, 1fr))" }}
      role="list"
      aria-label="Load of each logical processor"
    >
      {cpu.perCore.map((v, i) => {
        const tone = loadTone(v);
        return (
          <div
            key={i}
            role="listitem"
            title={`Logical processor ${i}: ${v.toFixed(0)}%`}
            className="relative overflow-hidden rounded-md px-1.5 py-1 text-center"
            style={{ background: "var(--tel-elevated)", border: "1px solid var(--tel-border)" }}
          >
            <div
              className="absolute inset-x-0 bottom-0"
              style={{
                height: `${Math.max(2, v)}%`,
                background: tone === "good" ? "var(--tel-accent)" : TONE_COLOR[tone],
                opacity: 0.28,
                transition: "height 0.5s ease",
              }}
              aria-hidden="true"
            />
            <div className="relative text-[10px] text-[var(--tel-muted)]">CPU {i}</div>
            <div className="relative text-xs font-semibold">{v.toFixed(0)}%</div>
          </div>
        );
      })}
    </div>
  );
};

export const CpuSection: React.FC = () => {
  const cpu = useTelemetryStore((s) => s.snapshot?.cpu);
  const stats = useTelemetryStore((s) => s.snapshot?.sessionStats);
  const usage = useSeries(["cpu.usage"]);
  const clock = useSeries(["cpu.clock"]);
  const temp = useSeries(["cpu.temp"]);
  const power = useSeries(["cpu.power"]);
  if (!cpu) return <SectionCard id="tel-cpu" title="CPU"><div className="tel-skeleton h-40" aria-busy="true" /></SectionCard>;

  const peakClock = stats?.["cpu.clock"]?.max ?? null;
  const maxKnown = cpu.maxMhz !== null;
  return (
    <SectionCard id="tel-cpu" title="CPU" subtitle={cpu.name ?? "Processor"}>
      <div className="grid grid-cols-2 gap-x-4 gap-y-3 sm:grid-cols-4 lg:grid-cols-5">
        <Stat label="Utilization" value={fmtPercent(cpu.usage)} tone={loadTone(cpu.usage)} />
        <Stat label="Clock speed" value={fmtMhz(cpu.frequencyMhz)} reason="Clock speed counters are not available." />
        <Stat label="Base clock" value={fmtMhz(cpu.baseMhz)} reason="Windows did not report a base clock." />
        <Stat
          label={maxKnown ? "Max clock" : "Max clock (seen)"}
          value={fmtMhz(maxKnown ? cpu.maxMhz : peakClock)}
          sub={maxKnown ? undefined : "Windows reports no turbo limit"}
          reason="No clock reading yet."
        />
        <Stat
          label="Temperature"
          value={fmtTemp(cpu.temperatureC)}
          sub={cpu.temperatureSource ?? undefined}
          reason="Windows exposes no CPU temperature sensor to normal programs on this PC."
        />
        <Stat
          label="Package power"
          value={fmtWatts(cpu.powerW)}
          sub={cpu.powerW === null ? undefined : "Windows Energy Meter"}
          reason="This CPU does not expose an energy meter to Windows."
        />
        <Stat label="Peak" value={fmtPercent(stats?.["cpu.usage"]?.max ?? null)} sub="since ASAO started" />
        <Stat label="Average" value={fmtPercent(stats?.["cpu.usage"]?.avg ?? null)} sub="since ASAO started" />
        <Stat
          label="System load"
          value={fmtPercent(cpu.kernelPercent, 1)}
          sub={`Kernel work, of which interrupts and DPCs ${cpu.interruptPercent.toFixed(1)}%`}
        />
        <Stat label="User-mode load" value={fmtPercent(cpu.userPercent, 1)} sub="Programs and services" />
      </div>

      {cpu.perCore.length > 0 && (
        <div>
          <SubHeading>Load per logical processor</SubHeading>
          <CoreGrid cpu={cpu} />
        </div>
      )}

      <div className="grid grid-cols-1 gap-4 xl:grid-cols-2 xl:[&>*:last-child:nth-child(odd)]:col-span-2">
        <div>
          <SubHeading>Utilization</SubHeading>
          <LineChart
            data={usage}
            series={[{ key: "cpu.usage", label: "CPU", color: SERIES_COLORS.cpu, unit: "percent" }]}
            height={150}
            area
            legend={false}
            ariaLabel="CPU utilization"
          />
        </div>
        {(clock.stats["cpu.clock"]?.samples ?? 0) > 0 && (
        <div>
          <SubHeading>Clock speed</SubHeading>
          <LineChart
            data={clock}
            series={[{ key: "cpu.clock", label: "Clock", color: SERIES_COLORS.cpu, unit: "mhz" }]}
            height={150}
            legend={false}
            marks={cpu.baseMhz ? [{ value: cpu.baseMhz, label: "Base clock", color: "var(--tel-muted)" }] : []}
            ariaLabel="CPU clock speed"
          />
        </div>
        )}
        {(temp.stats["cpu.temp"]?.samples ?? 0) > 0 && (
          <div>
            <SubHeading>Temperature</SubHeading>
            <LineChart
              data={temp}
              series={[{ key: "cpu.temp", label: "CPU", color: "var(--tel-warn)", unit: "celsius" }]}
              height={150}
              legend={false}
              ariaLabel="CPU temperature"
            />
          </div>
        )}
        {(power.stats["cpu.power"]?.samples ?? 0) > 0 && (
          <div>
            <SubHeading>Package power</SubHeading>
            <LineChart
              data={power}
              series={[{ key: "cpu.power", label: "Package power", color: SERIES_COLORS.cpu, unit: "watts" }]}
              height={150}
              legend={false}
              ariaLabel="CPU package power"
            />
          </div>
        )}
      </div>
    </SectionCard>
  );
};
