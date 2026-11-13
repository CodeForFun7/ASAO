import React, { useCallback, useEffect, useState } from "react";
import {
  Activity, ArrowUpRight, CheckCircle2,
  Power, Trash2, Wrench, XCircle, Zap,
} from "lucide-react";
import { listAuditEntries } from "../../services/audit";
import { AUDIT_CATEGORY_LABELS, type AuditEntry } from "../../types/audit";
import { useProcessStore } from "../../stores/process-store";

const POLL_MS    = 30_000;
const MAX_ENTRIES = 5;

function timeAgo(ms: number): string {
  const s = Math.floor((Date.now() - ms) / 1000);
  if (s < 60)  return "Just now";
  const m = Math.floor(s / 60);
  if (m < 60)  return `${m}m ago`;
  const h = Math.floor(m / 60);
  if (h < 24)  return `${h}h ago`;
  return `${Math.floor(h / 24)}d ago`;
}

function categoryIcon(category: string): React.ReactNode {
  switch (category) {
    case "startup":     return <Power       className="w-3.5 h-3.5 text-lunar-ai shrink-0" />;
    case "debloat":     return <Wrench      className="w-3.5 h-3.5 text-lunar-warning shrink-0" />;
    case "leftovers":
    case "files":       return <Trash2      className="w-3.5 h-3.5 text-lunar-text-sec shrink-0" />;
    case "apps":        return <XCircle     className="w-3.5 h-3.5 text-lunar-critical shrink-0" />;
    case "recycle-bin": return <Trash2      className="w-3.5 h-3.5 text-lunar-muted shrink-0" />;
    case "restore":     return <CheckCircle2 className="w-3.5 h-3.5 text-lunar-healthy shrink-0" />;
    case "processes":   return <Zap         className="w-3.5 h-3.5 text-lunar-warning shrink-0" />;
    default:            return <Activity    className="w-3.5 h-3.5 text-lunar-text-sec shrink-0" />;
  }
}

export const RecentActivityCard: React.FC = () => {
  const setRoute = useProcessStore((s) => s.setRoute);
  const [entries, setEntries] = useState<AuditEntry[]>([]);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    try {
      const page = await listAuditEntries(MAX_ENTRIES, 0);
      setEntries(page.entries.slice(0, MAX_ENTRIES));
    } catch { /* unavailable */ } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), POLL_MS);
    return () => window.clearInterval(timer);
  }, [load]);

  return (
    <section className="h-full min-h-0 rounded-xl lunar-glass-card p-5 flex flex-col gap-4">

      {/* Header */}
      <header className="flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <Activity className="w-3.5 h-3.5 text-lunar-text-sec shrink-0" />
          <h2 className="text-[11px] font-mono uppercase tracking-[0.14em] text-lunar-text-sec truncate">
            Recent Activity
          </h2>
        </div>
        <button
          type="button"
          onClick={() => setRoute("audit")}
          className="inline-flex items-center gap-1 text-[10px] font-mono text-lunar-muted hover:text-lunar-white transition-colors cursor-pointer shrink-0"
          title="View all activity"
        >
          <span>All</span>
          <ArrowUpRight className="w-3 h-3" />
        </button>
      </header>

      {/* Content */}
      {loading ? (
        <div className="flex-1 min-h-0 flex items-center justify-center">
          <div className="w-4 h-4 rounded-full border border-lunar-border border-t-lunar-white animate-spin" />
        </div>
      ) : entries.length === 0 ? (
        <div className="flex-1 min-h-0 flex flex-col items-center justify-center text-center gap-3 py-4">
          <CheckCircle2 className="w-8 h-8 text-lunar-healthy stroke-[1.5]" />
          <p className="text-xs text-lunar-text-sec">No recent activity yet.</p>
        </div>
      ) : (
        <ul className="flex-1 min-h-0 overflow-y-auto flex flex-col gap-1">
          {entries.map((entry) => {
            const catLabel   = AUDIT_CATEGORY_LABELS[entry.category] ?? entry.category;
            const isRestored = entry.restoredAt !== null;

            return (
              <li
                key={entry.id}
                className="flex items-start gap-3 px-2.5 py-2 rounded-lg hover:bg-lunar-elevated/30 transition-colors"
              >
                {/* Icon */}
                <div className="mt-0.5 shrink-0">
                  {categoryIcon(entry.category)}
                </div>

                {/* Text */}
                <div className="flex-1 min-w-0">
                  <div className="flex items-baseline justify-between gap-1 min-w-0">
                    <span className="text-xs font-medium text-lunar-text truncate">
                      {entry.title}
                    </span>
                    {isRestored && (
                      <span className="text-[9px] font-mono text-lunar-healthy shrink-0">Restored</span>
                    )}
                  </div>
                  <div className="flex items-center gap-1.5 mt-0.5">
                    <span className="text-[9px] font-mono text-lunar-muted">{catLabel}</span>
                    <span className="text-[9px] text-lunar-border">·</span>
                    <span className="text-[9px] font-mono text-lunar-muted">
                      {timeAgo(entry.createdAt * 1000)}
                    </span>
                  </div>
                </div>

                {/* Status dot */}
                <span
                  className={`w-1.5 h-1.5 rounded-full shrink-0 mt-1.5 ${
                    isRestored ? "bg-lunar-ai" : "bg-lunar-healthy"
                  }`}
                />
              </li>
            );
          })}
        </ul>
      )}

      {/* Footer */}
      <div className="shrink-0 pt-2 border-t border-lunar-border/40">
        <button
          type="button"
          onClick={() => setRoute("audit")}
          className="w-full text-center text-[10px] font-mono text-lunar-muted hover:text-lunar-white transition-colors cursor-pointer py-0.5"
        >
          View All Activity →
        </button>
      </div>
    </section>
  );
};
