import React from "react";
import { useProcessStore } from "../../stores/process-store";
import { useTelemetryStore } from "../../stores/telemetry-store";
import type { ProcessShare } from "../../types/telemetry";
import { fmtBytes, fmtPercent, fmtRate } from "./format";
import { ProgressBar } from "./charts";
import { SectionCard, SubHeading, TextButton } from "./ui";

const ProcessList: React.FC<{
  title: string;
  items: ProcessShare[] | null;
  format: (v: number) => string;
  color: string;
  unsupported: string;
  sort: "cpu" | "memory" | "disk" | "none";
}> = ({ title, items, format, color, unsupported, sort }) => {
  const openProcess = (pid: number) => {
    const store = useProcessStore.getState();
    if (sort === "cpu") store.navigateToCpuProcesses();
    else if (sort === "memory") store.navigateToMemoryProcesses();
    else store.navigateToAttentionProcesses();
    store.selectProcess(pid);
  };
  return (
    <div className="min-w-0">
      <SubHeading>{title}</SubHeading>
      {items === null ? (
        <p className="text-[11px] leading-relaxed text-[var(--tel-muted)]">{unsupported}</p>
      ) : items.length === 0 ? (
        <p className="text-[11px] text-[var(--tel-muted)]">Nothing is using this right now.</p>
      ) : (
        <ul className="space-y-2">
          {items.map((p) => (
            <li key={p.pid}>
              <button
                type="button"
                onClick={() => openProcess(p.pid)}
                className="w-full cursor-pointer rounded-md text-left transition-colors hover:bg-[var(--tel-elevated)]"
                title={`Open ${p.name} (PID ${p.pid}) in Processes`}
              >
                <div className="flex items-baseline justify-between gap-2 text-xs">
                  <span className="truncate font-medium">{p.name}</span>
                  <span className="shrink-0 font-semibold">{format(p.value)}</span>
                </div>
                <div className="mb-1 flex items-baseline justify-between text-[10px] text-[var(--tel-muted)]">
                  <span>PID {p.pid}</span>
                  <span>{p.sharePercent !== null ? `${fmtPercent(p.sharePercent)} share` : ""}</span>
                </div>
                <ProgressBar value={p.sharePercent} color={color} height={4} label={`${p.name} share`} />
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
};

export const ProcessSection: React.FC = () => {
  const p = useTelemetryStore((s) => s.snapshot?.processes);
  const setRoute = useProcessStore((s) => s.setRoute);
  return (
    <SectionCard
      id="tel-processes"
      title="Who is using what"
      subtitle="The five biggest users of each resource right now."
      actions={
        <TextButton onClick={() => setRoute("processes")}>Open Processes</TextButton>
      }
    >
      {!p ? (
        <div className="tel-skeleton h-32" aria-busy="true" />
      ) : (
        <div className="grid grid-cols-1 gap-5 md:grid-cols-2 xl:grid-cols-5">
          <ProcessList title="CPU" items={p.cpu} format={(v) => fmtPercent(v, 1)} color="var(--tel-cpu)" unsupported="" sort="cpu" />
          <ProcessList title="Memory" items={p.memory} format={(v) => fmtBytes(v)} color="var(--tel-ram)" unsupported="" sort="memory" />
          <ProcessList
            title="GPU"
            items={p.gpu}
            format={(v) => fmtPercent(v, 1)}
            color="var(--tel-gpu)"
            unsupported="Windows GPU counters are not available on this PC."
            sort="none"
          />
          <ProcessList title="Disk I/O" items={p.disk} format={(v) => fmtRate(v)} color="var(--tel-disk)" unsupported="" sort="disk" />
          <ProcessList
            title="Network"
            items={p.network}
            format={(v) => fmtRate(v)}
            color="var(--tel-net)"
            unsupported="Windows reports network use per program only to administrators, so it is unsupported here."
            sort="none"
          />
        </div>
      )}
      <p className="mt-3 text-[10px] text-[var(--tel-muted)]">
        Disk I/O counts all reads and writes a program makes, including to devices and pipes, so it can exceed the disk's own throughput.
      </p>
    </SectionCard>
  );
};
