import React, { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, RefreshCw } from "lucide-react";
import "../styles/telemetry.css";
import { useProcessStore } from "../stores/process-store";
import { useTelemetryStore } from "../stores/telemetry-store";
import { CpuSection } from "../components/telemetry/CpuSection";
import { DiskSection } from "../components/telemetry/DiskSection";
import { GpuSection } from "../components/telemetry/GpuSection";
import { MemorySection } from "../components/telemetry/MemorySection";
import { NetworkSection } from "../components/telemetry/NetworkSection";
import { OverviewCards, scrollToSection } from "../components/telemetry/OverviewCards";
import { PerformanceGraph } from "../components/telemetry/PerformanceGraph";
import { PowerSection } from "../components/telemetry/PowerSection";
import { StrainSection } from "../components/telemetry/StrainSection";
import { ThermalSection } from "../components/telemetry/ThermalSection";
import { TextButton } from "../components/telemetry/ui";

const SECTIONS: { id: string; label: string }[] = [
  { id: "tel-overview", label: "Overview" },
  { id: "tel-performance", label: "Performance" },
  { id: "tel-strain", label: "Strain" },
  { id: "tel-cpu", label: "CPU" },
  { id: "tel-memory", label: "Memory" },
  { id: "tel-gpu", label: "GPU" },
  { id: "tel-disk", label: "Disk" },
  { id: "tel-network", label: "Network" },
  { id: "tel-power", label: "Battery" },
  { id: "tel-thermal", label: "Thermal" },
];

/** True when no snapshot has arrived for several seconds (monitoring paused, or the backend stopped). */
function useStale(): boolean {
  const last = useTelemetryStore((s) => s.lastUpdateAt);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), 2000);
    return () => window.clearInterval(id);
  }, []);
  return last > 0 && now - last > 6000;
}

const SectionNav: React.FC<{ hidden: string[] }> = ({ hidden }) => {
  const [active, setActive] = useState("tel-overview");
  const sections = SECTIONS.filter((s) => !hidden.includes(s.id));
  useEffect(() => {
    const root = document.getElementById("tel-scroll");
    if (!root) return;
    const observer = new IntersectionObserver(
      (entries) => {
        const visible = entries.filter((e) => e.isIntersecting).sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top);
        if (visible[0]) setActive(visible[0].target.id);
      },
      { root, rootMargin: "-48px 0px -65% 0px", threshold: 0 }
    );
    sections.forEach((s) => {
      const el = document.getElementById(s.id);
      if (el) observer.observe(el);
    });
    return () => observer.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hidden.join("|")]);
  return (
    <nav
      aria-label="Telemetry sections"
      className="sticky top-0 z-20 -mx-4 mb-4 overflow-x-auto border-b px-4 py-2 lg:-mx-6 lg:px-6"
      style={{ background: "var(--tel-bg)", borderColor: "var(--tel-border)" }}
    >
      <ul className="flex gap-1">
        {sections.map((s) => (
          <li key={s.id}>
            <button
              type="button"
              onClick={() => {
                setActive(s.id);
                scrollToSection(s.id);
              }}
              aria-current={active === s.id ? "true" : undefined}
              className="cursor-pointer whitespace-nowrap rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors"
              style={{
                background: active === s.id ? "var(--tel-accent-soft)" : "transparent",
                color: active === s.id ? "var(--tel-accent-2)" : "var(--tel-text-2)",
              }}
            >
              {s.label}
            </button>
          </li>
        ))}
      </ul>
    </nav>
  );
};

export const Telemetry: React.FC = () => {
  const initialize = useTelemetryStore((s) => s.initialize);
  const status = useTelemetryStore((s) => s.status);
  const error = useTelemetryStore((s) => s.error);
  const snapshot = useTelemetryStore((s) => s.snapshot);
  const ready = useTelemetryStore((s) => s.snapshot?.ready ?? true);
  const monitoring = useProcessStore((s) => s.monitoringStatus);
  const stale = useStale();
  // Sections the page leaves out because this PC has nothing to show for them.
  const hiddenKey = useTelemetryStore((s) => {
    const snap = s.snapshot;
    if (!snap) return "";
    const out: string[] = [];
    if (!snap.battery.hasBattery) out.push("tel-power");
    if (snap.gpu.adapters.length === 0 && snap.gpu.usage === null) out.push("tel-gpu");
    if (!snap.network.activeAdapter) out.push("tel-network");
    if (snap.thermal.sensors.length === 0) out.push("tel-thermal");
    return out.join("|");
  });
  const hiddenSections = useMemo(() => (hiddenKey ? hiddenKey.split("|") : []), [hiddenKey]);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let cleanup: (() => void) | undefined;
    let cancelled = false;
    void initialize().then((fn) => {
      if (cancelled) fn();
      else cleanup = fn;
    });
    return () => {
      cancelled = true;
      cleanup?.();
    };
  }, [initialize, attempt]);

  return (
    <div id="tel-scroll" ref={scrollRef} className="tel-root flex-1 min-h-0 overflow-y-auto px-4 pb-8 lg:px-6">
      <div className="mx-auto max-w-[1500px]">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 pt-4 pb-2">
          <h1 className="text-lg font-semibold tracking-tight">Telemetry</h1>
          <p className="text-xs text-[var(--tel-muted)]">Live readings from this PC. Anything it cannot measure is marked N/A or Unsupported.</p>
        </div>

        <SectionNav hidden={hiddenSections} />

        {status === "error" && !snapshot && (
          <div className="tel-card mb-4 flex flex-col items-center gap-2 p-6 text-center" role="alert">
            <AlertTriangle className="h-6 w-6" style={{ color: "var(--tel-bad)" }} aria-hidden="true" />
            <div className="text-sm font-semibold">Telemetry could not be read</div>
            <p className="max-w-md text-xs text-[var(--tel-text-2)]">{error ?? "The monitoring service did not answer."}</p>
            <TextButton onClick={() => setAttempt((n) => n + 1)}>
              <RefreshCw className="h-3 w-3" aria-hidden="true" />
              Try again
            </TextButton>
          </div>
        )}

        {(stale || monitoring === "paused") && snapshot && (
          <div
            className="mb-4 rounded-lg border px-3 py-2 text-xs"
            style={{ borderColor: "var(--tel-warn)", background: "color-mix(in srgb, var(--tel-warn) 10%, transparent)" }}
            role="status"
          >
            {monitoring === "paused"
              ? "Monitoring is paused, so these readings are not updating."
              : "No new readings for several seconds. The values below are the last ones received."}
          </div>
        )}

        {!ready && snapshot && (
          <p className="mb-3 text-[11px] text-[var(--tel-muted)]" role="status">
            Temperatures, battery and drive details are still being read.
          </p>
        )}

        <div className="space-y-4">
          <div id="tel-overview" className="scroll-mt-16">
            <OverviewCards />
          </div>
          <PerformanceGraph />
          <StrainSection />
          <CpuSection />
          <MemorySection />
          <GpuSection />
          <DiskSection />
          <NetworkSection />
          <PowerSection />
          <ThermalSection />
        </div>
      </div>
    </div>
  );
};
