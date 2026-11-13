import React, { useEffect } from "react";
import { HardDrive, ArrowUpRight } from "lucide-react";
import { useStorageStore } from "../../stores/storage-store";
import { useProcessStore } from "../../stores/process-store";
import { formatStorageBytes } from "../../services/storage";
import { STORAGE_CATEGORY_META } from "../../types/storage";
import type { StorageCategorySlice } from "../../types/storage";

export const AllDrivesStorageCard: React.FC = () => {
  const snapshot         = useStorageStore((s) => s.snapshot);
  const drives           = useStorageStore((s) => s.drives);
  const scanState        = useStorageStore((s) => s.scanState);
  const loadCachedStorage = useStorageStore((s) => s.loadCachedStorage);
  const setRoute         = useProcessStore((s) => s.setRoute);

  useEffect(() => { void loadCachedStorage(); }, [loadCachedStorage]);

  const totalCapacity = drives.reduce((acc, d) => acc + d.totalCapacity, 0);
  const totalUsed     = drives.reduce((acc, d) => acc + d.usedCapacity,  0);
  const totalFree     = drives.reduce((acc, d) => acc + d.freeCapacity,  0);
  const usedPercent   = totalCapacity > 0 ? Math.min(100, (totalUsed / totalCapacity) * 100) : 0;

  const slices: StorageCategorySlice[] = (snapshot?.distribution ?? []).filter((s) => s.bytes > 0);
  const barTotal = Math.max(slices.reduce((acc, s) => acc + s.bytes, 0), 1);

  return (
    <section className="h-full min-h-0 rounded-xl lunar-glass-card p-5 flex flex-col gap-4">

      {/* Header */}
      <header className="flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <HardDrive className="w-3.5 h-3.5 text-lunar-text-sec shrink-0" />
          <h2 className="text-[11px] font-mono uppercase tracking-[0.14em] text-lunar-text-sec truncate">
            Storage Distribution
          </h2>
        </div>
        <button
          type="button"
          onClick={() => setRoute("storage")}
          className="inline-flex items-center gap-1 text-[10px] font-mono text-lunar-muted hover:text-lunar-white transition-colors cursor-pointer shrink-0"
          title="Explore Storage"
        >
          <span>Explore</span>
          <ArrowUpRight className="w-3 h-3" />
        </button>
      </header>

      {/* Overall capacity bar */}
      {totalCapacity > 0 && (
        <div className="shrink-0 space-y-2">
          <div className="flex items-baseline justify-between gap-2 text-xs font-mono">
            <span className="text-lunar-white font-semibold">
              {formatStorageBytes(totalUsed)}
              <span className="text-lunar-muted font-normal"> of {formatStorageBytes(totalCapacity)}</span>
            </span>
            <span className="text-lunar-text-sec">{usedPercent.toFixed(0)}% used</span>
          </div>
          <div className="h-2 rounded-full bg-lunar-bg border border-lunar-border/70 overflow-hidden">
            <div
              className={`h-full rounded-full transition-[width] duration-500 ${
                usedPercent > 85 ? "bg-lunar-critical" : usedPercent > 70 ? "bg-lunar-warning" : "bg-lunar-white"
              }`}
              style={{ width: `${usedPercent}%` }}
            />
          </div>
          <div className="text-[10px] text-lunar-muted font-mono">
            {drives.length} drive{drives.length !== 1 ? "s" : ""} · {formatStorageBytes(totalFree)} free
          </div>
        </div>
      )}

      {/* Stacked category bar */}
      {slices.length > 0 && (
        <div className="shrink-0 space-y-2">
          <div className="text-[10px] font-mono text-lunar-muted uppercase tracking-wider">
            File breakdown{snapshot?.selectedDrive ? ` · ${snapshot.selectedDrive}` : ""}
          </div>
          <div className="h-2.5 rounded-full overflow-hidden flex bg-lunar-bg border border-lunar-border/60">
            {slices.map((slice) => {
              const meta = STORAGE_CATEGORY_META[slice.category] ?? STORAGE_CATEGORY_META.UNKNOWN;
              return (
                <div
                  key={slice.category}
                  title={`${slice.label}: ${formatStorageBytes(slice.bytes)}`}
                  style={{ width: `${(slice.bytes / barTotal) * 100}%`, backgroundColor: meta.strokeColor }}
                  className="transition-[width] duration-500"
                />
              );
            })}
          </div>
        </div>
      )}

      {/* Category list */}
      {slices.length > 0 ? (
        <ul className="flex-1 min-h-0 overflow-y-auto flex flex-col gap-2">
          {slices.map((slice) => {
            const meta  = STORAGE_CATEGORY_META[slice.category] ?? STORAGE_CATEGORY_META.UNKNOWN;
            const share = (slice.bytes / barTotal) * 100;
            return (
              <li key={slice.category} className="flex items-center gap-2.5 text-xs min-w-0">
                <span
                  className="w-2.5 h-2.5 rounded-sm shrink-0"
                  style={{ backgroundColor: meta.strokeColor }}
                />
                <span className="text-lunar-text truncate flex-1">{slice.label}</span>
                <span className="font-mono text-lunar-muted shrink-0">{share.toFixed(0)}%</span>
                <span className="font-mono text-lunar-white font-semibold shrink-0 w-[4.5rem] text-right">
                  {formatStorageBytes(slice.bytes)}
                </span>
              </li>
            );
          })}
        </ul>
      ) : (
        <div className="flex-1 min-h-0 flex flex-col items-center justify-center text-center gap-2.5 py-4">
          {drives.length > 0 ? (
            <>
              <p className="text-sm font-semibold text-lunar-white">
                {totalCapacity > 0
                  ? `${formatStorageBytes(totalUsed)} used of ${formatStorageBytes(totalCapacity)}`
                  : "Drives detected"}
              </p>
              <p className="text-xs text-lunar-text-sec leading-relaxed">
                {scanState === "scanning"
                  ? "Scanning drives…"
                  : "Open Storage to scan and see a breakdown."}
              </p>
            </>
          ) : (
            <p className="text-xs text-lunar-text-sec">Reading drives…</p>
          )}
        </div>
      )}
    </section>
  );
};
