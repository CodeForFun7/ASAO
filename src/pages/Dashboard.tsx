import React from "react";
import { AlertTriangle, RefreshCw } from "lucide-react";
import { useProcessStore } from "../stores/process-store";
import { RecommendationCarousel }  from "../components/dashboard/RecommendationCarousel";
import { HalfDonutStrainCard }     from "../components/dashboard/HalfDonutStrainCard";
import { MultiLineResourceChart }  from "../components/dashboard/MultiLineResourceChart";
import { AllDrivesStorageCard }    from "../components/dashboard/AllDrivesStorageCard";
import { TopAppsCard }             from "../components/dashboard/TopAppsCard";
import { CpuTempGaugeCard }        from "../components/dashboard/CpuTempGaugeCard";
import { RecentActivityCard }      from "../components/dashboard/RecentActivityCard";

export const Dashboard: React.FC = () => {
  const systemMetrics          = useProcessStore((s) => s.systemMetrics);
  const systemHistory          = useProcessStore((s) => s.systemHistory);
  const monitoringStatus       = useProcessStore((s) => s.monitoringStatus);
  const errorMessage           = useProcessStore((s) => s.errorMessage);
  const retryMonitoring        = useProcessStore((s) => s.retryMonitoring);
  const processes              = useProcessStore((s) => s.processes);
  const navigateToMemoryProcesses = useProcessStore((s) => s.navigateToMemoryProcesses);
  const navigateToCpuProcesses    = useProcessStore((s) => s.navigateToCpuProcesses);

  /* ── Loading ── */
  if (monitoringStatus === "loading" && !systemMetrics) {
    return (
      <div className="flex-1 p-6 flex flex-col items-center justify-center text-center">
        <div className="w-8 h-8 rounded-full border-2 border-lunar-border border-t-lunar-white animate-spin mb-4" />
        <h2 className="text-sm font-medium text-lunar-white">Analyzing system…</h2>
        <p className="text-xs text-lunar-muted mt-1 font-mono">Collecting running processes</p>
      </div>
    );
  }

  /* ── Error ── */
  if (monitoringStatus === "error" && !systemMetrics) {
    return (
      <div className="flex-1 p-6 flex flex-col items-center justify-center text-center max-w-md mx-auto">
        <AlertTriangle className="w-8 h-8 text-lunar-critical mb-3 stroke-[1.5]" />
        <h2 className="text-sm font-semibold text-lunar-white">Unable to read process information.</h2>
        <p className="text-xs text-lunar-text-sec mt-1.5 leading-relaxed">
          {errorMessage ?? "Some Windows processes may require elevated permissions."}
        </p>
        <button
          type="button"
          onClick={() => void retryMonitoring()}
          className="mt-4 inline-flex items-center gap-2 px-4 py-2 rounded bg-lunar-elevated hover:bg-lunar-border text-xs font-medium text-lunar-white border border-lunar-border transition-colors cursor-pointer"
        >
          <RefreshCw className="w-3.5 h-3.5" />
          <span>Retry</span>
        </button>
      </div>
    );
  }

  if (!systemMetrics) return null;

  return (
    /*
     * Outer scroll container. On large screens the inner flex column fills the
     * viewport height and no scrolling occurs. On smaller windows the content
     * stacks and scrolls naturally.
     */
    <div className="flex-1 min-h-0 overflow-y-auto">
      <div className="flex flex-col gap-4 p-5 lg:h-full lg:min-h-[580px]">

        {/* ── Page heading ── */}
        <div className="flex items-baseline gap-3 shrink-0">
          <h1 className="text-lg font-semibold text-lunar-white tracking-tight">Dashboard</h1>
          <p className="text-xs text-lunar-text-sec">Your system is being monitored in real time.</p>
        </div>

        {/*
         * ── ROW 1 ──────────────────────────────────────────────────────
         *  Left  8/12 : HalfDonutStrainCard  (gauge + impact bars)
         *  Right 4/12 : RecommendationCarousel
         */}
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-4 lg:flex-[1.5_1_0] lg:min-h-0">
          <div className="lg:col-span-8 min-h-[220px] lg:min-h-0">
            <HalfDonutStrainCard metrics={systemMetrics} />
          </div>
          <div className="lg:col-span-4 min-h-[220px] lg:min-h-0">
            <RecommendationCarousel />
          </div>
        </div>

        {/*
         * ── ROW 2 ──────────────────────────────────────────────────────
         *  Left  8/12 : MultiLineResourceChart  (CPU + RAM + Disk)
         *  Right 4/12 : AllDrivesStorageCard
         */}
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-4 lg:flex-[1.3_1_0] lg:min-h-0">
          <div className="lg:col-span-8 min-h-[180px] lg:min-h-0">
            <MultiLineResourceChart
              metrics={systemMetrics}
              history={systemHistory}
              onSelectCpu={navigateToCpuProcesses}
              onSelectMemory={navigateToMemoryProcesses}
            />
          </div>
          <div className="lg:col-span-4 min-h-[180px] lg:min-h-0">
            <AllDrivesStorageCard />
          </div>
        </div>

        {/*
         * ── ROW 3 ──────────────────────────────────────────────────────
         *  Left   5/12 : TopAppsCard
         *  Middle 3/12 : CpuTempGaugeCard
         *  Right  4/12 : RecentActivityCard
         */}
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-4 lg:flex-[1.2_1_0] lg:min-h-0">
          <div className="lg:col-span-5 min-h-[200px] lg:min-h-0">
            <TopAppsCard processes={processes} />
          </div>
          <div className="lg:col-span-3 min-h-[200px] lg:min-h-0">
            <CpuTempGaugeCard />
          </div>
          <div className="lg:col-span-4 min-h-[200px] lg:min-h-0">
            <RecentActivityCard />
          </div>
        </div>

      </div>
    </div>
  );
};
