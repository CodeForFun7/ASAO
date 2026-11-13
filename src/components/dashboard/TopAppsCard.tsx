import React, { useMemo } from "react";
import { ArrowUpRight, Cpu } from "lucide-react";
import type { ProcessInfo } from "../../types/process";
import { formatBytes } from "../../services/tauri";
import { useProcessStore } from "../../stores/process-store";

const EXCLUDED_PROCESS_NAMES = new Set([
  "system idle process", "system", "registry", "smss.exe", "csrss.exe",
  "wininit.exe", "lsass.exe", "services.exe", "svchost.exe", "dwm.exe",
  "winlogon.exe", "fontdrvhost.exe", "memory compression", "secure system",
  "ntoskrnl.exe", "interruptservice",
]);

function resourceScore(p: ProcessInfo): number {
  return p.cpuPercent * 0.5 + (p.memoryBytes / (1024 * 1024 * 1024)) * 30;
}

interface TopAppsCardProps {
  processes: ProcessInfo[];
}

export const TopAppsCard: React.FC<TopAppsCardProps> = ({ processes }) => {
  const setRoute                   = useProcessStore((s) => s.setRoute);
  const selectProcess              = useProcessStore((s) => s.selectProcess);
  const navigateToAttentionProcesses = useProcessStore((s) => s.navigateToAttentionProcesses);

  const topApps = useMemo(() =>
    [...processes]
      .filter((p) => {
        const n = p.name.toLowerCase();
        if (EXCLUDED_PROCESS_NAMES.has(n)) return false;
        if (p.isSystemCritical && p.category === "windows-core") return false;
        if (p.cpuPercent < 0.1 && p.memoryBytes < 10 * 1024 * 1024) return false;
        return true;
      })
      .sort((a, b) => resourceScore(b) - resourceScore(a))
      .slice(0, 5),
  [processes]);

  const handleOpen = (pid: number) => { selectProcess(pid); setRoute("processes"); };

  return (
    <section className="h-full min-h-0 rounded-xl lunar-glass-card p-5 flex flex-col gap-4">

      {/* Header */}
      <header className="flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <Cpu className="w-3.5 h-3.5 text-lunar-text-sec shrink-0" />
          <h2 className="text-[11px] font-mono uppercase tracking-[0.14em] text-lunar-text-sec">
            Top Applications
          </h2>
        </div>
        <button
          type="button"
          onClick={() => navigateToAttentionProcesses()}
          className="inline-flex items-center gap-1 text-[10px] font-mono text-lunar-muted hover:text-lunar-white transition-colors cursor-pointer shrink-0"
          title="View All Processes"
        >
          <span>All</span>
          <ArrowUpRight className="w-3 h-3" />
        </button>
      </header>

      {/* List */}
      {topApps.length === 0 ? (
        <div className="flex-1 min-h-0 flex flex-col items-center justify-center text-center gap-2 py-4">
          <p className="text-xs text-lunar-text-sec">
            No resource-intensive applications detected.
          </p>
        </div>
      ) : (
        <ul className="flex-1 min-h-0 overflow-y-auto flex flex-col gap-1">
          {topApps.map((proc) => {
            const score   = resourceScore(proc);
            const barPct  = Math.min(100, score * 2);
            const barColor =
              proc.cpuPercent > 50 || barPct > 70 ? "bg-lunar-critical" :
              proc.cpuPercent > 25 || barPct > 40 ? "bg-lunar-warning"  :
              "bg-lunar-white";

            const initials    = (proc.productName ?? proc.name.replace(".exe", "")).slice(0, 2).toUpperCase();
            const displayName = proc.productName ?? proc.name.replace(/\.exe$/i, "");

            return (
              <li key={proc.pid}>
                <button
                  type="button"
                  onClick={() => handleOpen(proc.pid)}
                  className="w-full flex items-center gap-3 px-2.5 py-2 rounded-lg hover:bg-lunar-elevated/50 transition-colors cursor-pointer group text-left"
                >
                  {/* Initials badge */}
                  <span className="w-8 h-8 rounded-lg bg-lunar-elevated border border-lunar-border flex items-center justify-center shrink-0 text-[10px] font-semibold text-lunar-text-sec font-mono">
                    {initials}
                  </span>

                  <div className="flex-1 min-w-0">
                    {/* Name + CPU */}
                    <div className="flex items-baseline justify-between gap-2 mb-1">
                      <span className="text-xs font-medium text-lunar-text group-hover:text-lunar-white transition-colors truncate">
                        {displayName}
                      </span>
                      <span className="text-[10px] font-mono text-lunar-muted shrink-0">
                        {proc.cpuPercent.toFixed(1)}%
                      </span>
                    </div>
                    {/* Resource bar */}
                    <div className="h-1 rounded-full bg-lunar-bg border border-lunar-border/40 overflow-hidden">
                      <div
                        className={`h-full rounded-full transition-[width] duration-300 ${barColor}`}
                        style={{ width: `${barPct}%` }}
                      />
                    </div>
                    {/* RAM */}
                    <div className="text-[9px] font-mono text-lunar-muted mt-0.5">
                      {formatBytes(proc.memoryBytes)} RAM
                    </div>
                  </div>
                </button>
              </li>
            );
          })}
        </ul>
      )}

      {/* Footer link */}
      <div className="shrink-0 pt-2 border-t border-lunar-border/40">
        <button
          type="button"
          onClick={() => navigateToAttentionProcesses()}
          className="w-full text-center text-[10px] font-mono text-lunar-muted hover:text-lunar-white transition-colors cursor-pointer py-0.5"
        >
          View All Processes →
        </button>
      </div>
    </section>
  );
};
