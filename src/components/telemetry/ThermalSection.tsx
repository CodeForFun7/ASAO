import React from "react";
import { useTelemetryStore } from "../../stores/telemetry-store";
import type { SensorTelemetry } from "../../types/telemetry";
import { LineChart } from "./charts";
import { TONE_COLOR, fmtTemp, tempTone } from "./format";
import { Badge, SectionCard, Stat, SubHeading, Unavailable } from "./ui";
import { useSeries } from "./useSeries";

const KIND_LABEL: Record<SensorTelemetry["kind"], string> = {
  cpu: "CPU",
  gpu: "GPU",
  storage: "Storage",
  "acpi-zone": "ACPI zone",
};

const SensorCard: React.FC<{ sensor: SensorTelemetry }> = ({ sensor }) => {
  const key = `temp.${sensor.id}`;
  const history = useSeries([key]);
  const session = useTelemetryStore((s) => s.snapshot?.sessionStats[key]);
  const tone = tempTone(sensor.celsius, sensor.warnC, sensor.criticalC);
  const status = tone === "good" ? "Normal" : tone === "warn" ? "Warm" : tone === "bad" ? "Hot" : sensor.warnC === null ? "No limit known" : "No reading";
  return (
    <div className="tel-card-elevated p-3">
      <div className="mb-2 flex items-start justify-between gap-2">
        <div className="min-w-0">
          <div className="truncate text-xs font-semibold">{sensor.label}</div>
          <div className="text-[10px] text-[var(--tel-muted)]">
            {KIND_LABEL[sensor.kind]} sensor. {sensor.source}
          </div>
        </div>
        <Badge tone={tone === "neutral" ? "neutral" : tone}>{status}</Badge>
      </div>
      <div className="mb-2 grid grid-cols-4 gap-2">
        <Stat label="Now" value={fmtTemp(sensor.celsius)} tone={tone} />
        <Stat label="Min" value={fmtTemp(session?.min)} />
        <Stat label="Max" value={fmtTemp(session?.max)} />
        <Stat label="Average" value={fmtTemp(session?.avg)} />
      </div>
      {sensor.note && <p className="mb-2 text-[10px] leading-relaxed text-[var(--tel-muted)]">{sensor.note}</p>}
      <LineChart
        data={history}
        series={[{ key, label: sensor.label, color: tone === "neutral" ? "var(--tel-accent)" : TONE_COLOR[tone], unit: "celsius" }]}
        height={110}
        legend={false}
        stats={false}
        marks={[
          ...(sensor.warnC !== null ? [{ value: sensor.warnC, label: "Warm", color: "var(--tel-warn)" }] : []),
          ...(sensor.criticalC !== null ? [{ value: sensor.criticalC, label: "Critical", color: "var(--tel-bad)" }] : []),
        ]}
        ariaLabel={`${sensor.label} history`}
      />
    </div>
  );
};

export const ThermalSection: React.FC = () => {
  const thermal = useTelemetryStore((s) => s.snapshot?.thermal);
  const gpu = useTelemetryStore((s) => s.snapshot?.gpu);
  if (!thermal) return <SectionCard id="tel-thermal" title="Thermal"><div className="tel-skeleton h-32" aria-busy="true" /></SectionCard>;

  const fans = (gpu?.adapters ?? []).filter((g) => g.fanRpm !== null || g.fanPercent !== null);

  return (
    <SectionCard
      id="tel-thermal"
      title="Thermal"
      subtitle="Only sensors this PC really exposes are shown, each with its source. ACPI zones are not labeled as the CPU."
    >
      {thermal.sensors.length === 0 ? (
        <Unavailable title="No temperature sensors" reason="Windows exposes no temperature sensor to normal programs on this PC." />
      ) : (
        <div className="grid grid-cols-1 gap-3 xl:grid-cols-2">
          {thermal.sensors.map((s) => (
            <SensorCard key={s.id} sensor={s} />
          ))}
        </div>
      )}

      <div className="mt-4 grid grid-cols-1 gap-4 lg:grid-cols-2">
        <div>
          <SubHeading>Fans</SubHeading>
          {fans.length > 0 ? (
            <ul className="space-y-1">
              {fans.map((g) => (
                <li key={g.name} className="flex justify-between text-xs">
                  <span className="text-[var(--tel-text-2)]">{g.name}</span>
                  <span className="font-medium">{g.fanRpm !== null ? `${g.fanRpm.toFixed(0)} RPM` : `${g.fanPercent?.toFixed(0)}% of maximum speed`}</span>
                </li>
              ))}
            </ul>
          ) : (
            <Unavailable compact title="Fan speed unsupported" reason="Windows has no standard fan interface for normal programs. NVIDIA drivers report a GPU fan percentage when present." />
          )}
        </div>
        <div>
          <SubHeading>Not available on this PC</SubHeading>
          <ul className="space-y-1.5">
            {thermal.unavailable.map((u) => (
              <li key={u.label} className="text-xs">
                <span className="font-medium text-[var(--tel-text-2)]">{u.label}: </span>
                <span className="text-[var(--tel-muted)]">{u.reason}</span>
              </li>
            ))}
          </ul>
        </div>
      </div>
    </SectionCard>
  );
};
