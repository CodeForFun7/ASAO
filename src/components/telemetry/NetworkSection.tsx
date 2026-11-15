import React from "react";
import { ArrowDown, ArrowUp } from "lucide-react";
import { useTelemetryStore } from "../../stores/telemetry-store";
import { LineChart } from "./charts";
import { fmtBytes, fmtCount, fmtLinkSpeed, fmtPercent, fmtRate } from "./format";
import { SERIES_COLORS } from "./PerformanceGraph";
import { Badge, KeyValue, ProgressBarRow, SectionCard, Stat, SubHeading, Unavailable } from "./ui";
import { useSeries } from "./useSeries";

export const NetworkSection: React.FC = () => {
  const net = useTelemetryStore((s) => s.snapshot?.network);
  const stats = useTelemetryStore((s) => s.snapshot?.sessionStats);
  const speed = useSeries(["net.down", "net.up"]);
  if (!net) return <SectionCard id="tel-network" title="Network"><div className="tel-skeleton h-40" aria-busy="true" /></SectionCard>;

  const a = net.activeAdapter;
  const link = a?.linkSpeedBps ?? null;
  // Scale the direction bars to the link speed when known, else to the busiest second so far.
  const linkBytes = link ? link / 8 : null;
  const downPeak = stats?.["net.down"]?.max ?? 0;
  const upPeak = stats?.["net.up"]?.max ?? 0;
  const scale = linkBytes ?? Math.max(1, downPeak, upPeak);
  const pct = (v: number | null) => (v === null ? null : Math.min(100, (v / scale) * 100));

  return (
    <SectionCard
      id="tel-network"
      title="Network"
      subtitle={a ? `${a.name} - ${a.description}` : "No connected network adapter"}
    >
      {!a ? (
        <Unavailable
          title="Not connected"
          reason={
            net.adapters.length > 0
              ? "None of the physical network adapters is connected. Virtual adapters (VPN, Hyper-V, WSL) are not counted."
              : "Windows lists no physical network adapter."
          }
        />
      ) : (
        <>
          <div className="grid grid-cols-2 gap-x-4 gap-y-3 sm:grid-cols-4 lg:grid-cols-6">
            <Stat label="Adapter" value={a.name} sub={a.description} />
            <Stat label="Connection type" value={a.kind} />
            <Stat label="Status" value={<Badge tone={a.connected ? "good" : "bad"}>{a.connected ? "Connected" : "Disconnected"}</Badge>} />
            <Stat label="Link speed" value={fmtLinkSpeed(link)} reason="The adapter did not report a link speed." />
            <Stat label="Downloaded" value={fmtBytes(net.sessionDownloadedBytes)} sub="since ASAO started" />
            <Stat label="Uploaded" value={fmtBytes(net.sessionUploadedBytes)} sub="since ASAO started" />
          </div>

          <div className="mt-4 grid grid-cols-1 gap-4 md:grid-cols-2">
            <div className="tel-card-elevated p-3">
              <div className="mb-1 flex items-center gap-2">
                <ArrowDown className="h-4 w-4" style={{ color: SERIES_COLORS.net }} aria-hidden="true" />
                <span className="text-xs font-medium text-[var(--tel-text-2)]">Download</span>
                <span className="ml-auto text-lg font-semibold">{fmtRate(net.downloadBytesPerSec)}</span>
              </div>
              <ProgressBarRow label="Share of link speed" value={pct(net.downloadBytesPerSec)} color={SERIES_COLORS.net} right={link ? undefined : "link speed unknown"} />
              <p className="mt-1 text-[10px] text-[var(--tel-muted)]">
                Peak {fmtRate(stats?.["net.down"]?.max ?? null)}, average {fmtRate(stats?.["net.down"]?.avg ?? null)}
              </p>
            </div>
            <div className="tel-card-elevated p-3">
              <div className="mb-1 flex items-center gap-2">
                <ArrowUp className="h-4 w-4" style={{ color: SERIES_COLORS.net }} aria-hidden="true" />
                <span className="text-xs font-medium text-[var(--tel-text-2)]">Upload</span>
                <span className="ml-auto text-lg font-semibold">{fmtRate(net.uploadBytesPerSec)}</span>
              </div>
              <ProgressBarRow label="Share of link speed" value={pct(net.uploadBytesPerSec)} color={SERIES_COLORS.net} right={link ? undefined : "link speed unknown"} />
              <p className="mt-1 text-[10px] text-[var(--tel-muted)]">
                Peak {fmtRate(stats?.["net.up"]?.max ?? null)}, average {fmtRate(stats?.["net.up"]?.avg ?? null)}
              </p>
            </div>
          </div>

          <div className="mt-4 grid grid-cols-1 gap-x-8 md:grid-cols-2">
            <div>
              <SubHeading>Packets</SubHeading>
              <KeyValue label="Received" value={fmtCount(a.rxPackets)} />
              <KeyValue label="Sent" value={fmtCount(a.txPackets)} />
            </div>
            <div>
              <SubHeading>Errors and drops</SubHeading>
              <KeyValue label="Receive errors / dropped" value={`${fmtCount(a.rxErrors)} / ${fmtCount(a.rxDiscards)}`} />
              <KeyValue label="Send errors / dropped" value={`${fmtCount(a.txErrors)} / ${fmtCount(a.txDiscards)}`} />
            </div>
            <div className="md:col-span-2">
              <p className="text-[10px] text-[var(--tel-muted)]">
                Packet counts and totals are the adapter's own counters since Windows brought it up. Link use: {fmtPercent(net.linkUtilizationPercent, 1)}.
              </p>
            </div>
          </div>
        </>
      )}

      <div className="mt-4">
        <SubHeading>Throughput</SubHeading>
        <LineChart
          data={speed}
          series={[
            { key: "net.down", label: "Download", color: SERIES_COLORS.net, unit: "rate" },
            { key: "net.up", label: "Upload", color: SERIES_COLORS.net, unit: "rate", dashed: true },
          ]}
          height={160}
          unavailableText="Network counters are not available on this PC."
          ariaLabel="Network download and upload speed"
        />
      </div>

      {net.adapters.length > 1 && (
        <details className="mt-3">
          <summary className="cursor-pointer text-[11px] text-[var(--tel-text-2)]">All physical adapters ({net.adapters.length})</summary>
          <ul className="mt-2 space-y-1">
            {net.adapters.map((x) => (
              <li key={x.id} className="flex items-center justify-between text-xs">
                <span className="truncate">
                  {x.name} <span className="text-[var(--tel-muted)]">{x.kind}</span>
                </span>
                <span className="text-[var(--tel-muted)]">{x.connected ? fmtLinkSpeed(x.linkSpeedBps) : "Disconnected"}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
    </SectionCard>
  );
};
