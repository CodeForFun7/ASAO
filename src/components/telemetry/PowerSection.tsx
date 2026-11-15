import React, { useMemo } from "react";
import { useTelemetryStore } from "../../stores/telemetry-store";
import { LineChart } from "./charts";
import { NA, fmtDuration, fmtNumber, fmtPercent, fmtWatts } from "./format";
import { Badge, ProgressBarRow, SectionCard, Stat, SubHeading, Unavailable } from "./ui";
import { deriveSeries, useSeries } from "./useSeries";

const STATE_TEXT: Record<string, string> = {
  charging: "Charging",
  discharging: "On battery",
  "plugged-in": "Plugged in",
  unknown: "Unknown",
  "no-battery": "No battery",
};

function mwh(v: number | null): string {
  return v === null ? NA : `${(v / 1000).toFixed(1)} Wh`;
}

export const PowerSection: React.FC = () => {
  const b = useTelemetryStore((s) => s.snapshot?.battery);
  const pct = useSeries(["battery.percent"]);
  const rate = useSeries(["battery.rate"]);
  const power = useMemo(() => {
    const draw = deriveSeries(rate, "battery.rate", "battery.discharge", (v) => (v < 0 ? -v : 0));
    return deriveSeries(draw, "battery.rate", "battery.charge", (v) => (v > 0 ? v : 0));
  }, [rate]);

  if (!b) return <SectionCard id="tel-power" title="Battery and power"><div className="tel-skeleton h-32" aria-busy="true" /></SectionCard>;
  if (!b.hasBattery) {
    return (
      <SectionCard id="tel-power" title="Battery and power">
        <Unavailable
          title="No battery detected"
          reason={`This looks like a desktop PC, or Windows reports no battery.${b.acOnline ? " It is running on mains power." : ""}`}
        />
      </SectionCard>
    );
  }

  const wear = b.healthPercent !== null ? 100 - b.healthPercent : null;
  const remaining = b.state === "discharging" ? b.timeRemainingSecs : null;
  const toFull = b.state === "charging" ? b.timeToFullSecs : null;
  const rateW = b.rateWatts;

  return (
    <SectionCard
      id="tel-power"
      title="Battery and power"
      subtitle={`${STATE_TEXT[b.state] ?? b.state}${b.batterySaver ? ", battery saver on" : ""}`}
      actions={b.batterySaver ? <Badge tone="warn">Battery saver</Badge> : undefined}
    >
      <div className="grid grid-cols-1 gap-5 lg:grid-cols-[1fr_1.4fr]">
        <div>
          <div className="mb-2 flex items-end gap-3">
            <div className="text-[32px] font-semibold leading-none">{b.percent !== null ? `${b.percent}%` : NA}</div>
            <Badge tone={b.state === "charging" ? "good" : b.state === "discharging" && (b.percent ?? 100) <= 20 ? "bad" : "neutral"}>
              {STATE_TEXT[b.state] ?? b.state}
            </Badge>
          </div>
          <ProgressBarRow
            label="Charge"
            value={b.percent}
            color={(b.percent ?? 100) <= 20 && b.state !== "charging" ? "var(--tel-bad)" : "var(--tel-good)"}
            right={mwh(b.remainingMwh)}
          />
          <div className="mt-3">
            <ProgressBarRow label="Battery health" value={b.healthPercent} color={(b.healthPercent ?? 100) < 60 ? "var(--tel-bad)" : (b.healthPercent ?? 100) < 80 ? "var(--tel-warn)" : "var(--tel-good)"} right={b.healthPercent !== null ? `${b.healthPercent}% of design capacity` : NA} />
          </div>
        </div>
        <div className="grid grid-cols-2 gap-x-4 gap-y-3 sm:grid-cols-3">
          <Stat label="Time remaining" value={remaining !== null ? fmtDuration(remaining) : NA} reason={b.state === "discharging" ? "Windows has no estimate yet." : "Only shown while on battery."} />
          <Stat label="Time to full" value={toFull !== null ? fmtDuration(toFull) : NA} reason={b.state === "charging" ? "The driver reports no charge rate." : "Only shown while charging."} />
          <Stat
            label={rateW !== null && rateW > 0 ? "Charge rate" : "Discharge rate"}
            value={rateW !== null ? fmtWatts(Math.abs(rateW)) : NA}
            reason="The battery driver reports no rate while plugged in and full."
          />
          <Stat label="Design capacity" value={mwh(b.designMwh)} reason="The driver reports no design capacity." />
          <Stat label="Full-charge capacity" value={mwh(b.fullChargeMwh)} reason="The driver reports no full-charge capacity." />
          <Stat label="Wear" value={fmtPercent(wear)} reason="Needs design and full-charge capacity." />
          <Stat label="Cycle count" value={b.cycleCount !== null ? fmtNumber(b.cycleCount, 0) : NA} reason="The driver reports no cycle count." />
          <Stat label="Battery saver" value={b.batterySaver ? "On" : "Off"} />
          <Stat label="Mains power" value={b.acOnline === null ? NA : b.acOnline ? "Connected" : "Not connected"} />
        </div>
      </div>

      <div className="mt-4 grid grid-cols-1 gap-4 xl:grid-cols-2">
        <div>
          <SubHeading>Battery percentage</SubHeading>
          <LineChart
            data={pct}
            series={[{ key: "battery.percent", label: "Battery", color: "var(--tel-good)", unit: "percent" }]}
            height={140}
            area
            legend={false}
            ariaLabel="Battery percentage"
          />
        </div>
        <div>
          <SubHeading>Power flow</SubHeading>
          <LineChart
            data={power}
            series={[
              { key: "battery.discharge", label: "Discharge (power drawn)", color: "var(--tel-warn)", unit: "watts" },
              { key: "battery.charge", label: "Charge", color: "var(--tel-good)", unit: "watts", dashed: true },
            ]}
            height={140}
            unavailableText="The battery driver reports no charge or discharge rate."
            ariaLabel="Battery power flow"
          />
        </div>
      </div>
    </SectionCard>
  );
};
