import React from "react";
import { LayoutGrid, Cpu, HardDrive, PackageMinus, Settings, Rocket, Home, History, LogOut } from "lucide-react";
import { useProcessStore } from "../../stores/process-store";
import { useStartupStore } from "../../stores/startup-store";
import { useAuthStore } from "../../stores/auth-store";
import type { AppRoute } from "../../types/process";

export const Sidebar: React.FC = () => {
  const currentRoute = useProcessStore((s) => s.currentRoute);
  const setRoute = useProcessStore((s) => s.setRoute);
  const systemMetrics = useProcessStore((s) => s.systemMetrics);
  const startupItemsCount = useStartupStore((s) => s.items.length);
  const email = useAuthStore((s) => s.session?.user.email);
  const signOut = useAuthStore((s) => s.signOut);

  const totalProcs = systemMetrics?.totalProcesses ?? 0;

  const navItemClass = (route: AppRoute) =>
    `group relative w-full flex items-center justify-center px-0 py-3 rounded-lg text-xs font-medium transition-colors cursor-pointer ${
      currentRoute === route
        ? "bg-lunar-text/15 text-lunar-white border border-transparent"
        : "text-lunar-text-sec hover:text-lunar-text hover:bg-lunar-text/10 border border-transparent"
    }`;

  return (
    <aside className="w-16 bg-lunar-elevated border-r border-lunar-text/15 flex flex-col justify-between items-center p-2 shrink-0 select-none">
      {/* Top Navigation: Dashboard, Processes, Startup, Storage & Debloat */}
      <nav className="space-y-1 w-full">
        <button
          type="button"
          onClick={() => setRoute("assistant")}
          className={navItemClass("assistant")}
        >
          <span className="flex items-center">
            <Home className="w-5 h-5 text-lunar-ai" />
            <span className="pointer-events-none absolute left-full ml-2 z-50 whitespace-nowrap rounded-md border border-lunar-border bg-lunar-elevated px-2 py-1 text-xs text-lunar-white opacity-0 shadow-lg transition-opacity group-hover:opacity-100">Cal</span>
          </span>
        </button>

        <button
          type="button"
          onClick={() => setRoute("dashboard")}
          className={navItemClass("dashboard")}
        >
          <span className="flex items-center">
            <LayoutGrid className="w-5 h-5 text-lunar-text-sec" />
            <span className="pointer-events-none absolute left-full ml-2 z-50 whitespace-nowrap rounded-md border border-lunar-border bg-lunar-elevated px-2 py-1 text-xs text-lunar-white opacity-0 shadow-lg transition-opacity group-hover:opacity-100">Dashboard</span>
          </span>
        </button>

        <button
          type="button"
          onClick={() => setRoute("processes")}
          className={navItemClass("processes")}
        >
          <span className="flex items-center">
            <Cpu className="w-5 h-5 text-lunar-text-sec" />
            <span className="pointer-events-none absolute left-full ml-2 z-50 whitespace-nowrap rounded-md border border-lunar-border bg-lunar-elevated px-2 py-1 text-xs text-lunar-white opacity-0 shadow-lg transition-opacity group-hover:opacity-100">Processes</span>
          </span>
        </button>

        <button
          type="button"
          onClick={() => setRoute("startup")}
          className={navItemClass("startup")}
        >
          <span className="flex items-center">
            <Rocket className="w-5 h-5 text-lunar-text-sec" />
            <span className="pointer-events-none absolute left-full ml-2 z-50 whitespace-nowrap rounded-md border border-lunar-border bg-lunar-elevated px-2 py-1 text-xs text-lunar-white opacity-0 shadow-lg transition-opacity group-hover:opacity-100">Startup</span>
          </span>
        </button>

        <button
          type="button"
          onClick={() => setRoute("storage")}
          className={navItemClass("storage")}
        >
          <span className="flex items-center">
            <HardDrive className="w-5 h-5 text-lunar-text-sec" />
            <span className="pointer-events-none absolute left-full ml-2 z-50 whitespace-nowrap rounded-md border border-lunar-border bg-lunar-elevated px-2 py-1 text-xs text-lunar-white opacity-0 shadow-lg transition-opacity group-hover:opacity-100">Storage</span>
          </span>
        </button>

        <button
          type="button"
          onClick={() => setRoute("debloat")}
          className={navItemClass("debloat")}
        >
          <span className="flex items-center">
            <PackageMinus className="w-5 h-5 text-lunar-text-sec" />
            <span className="pointer-events-none absolute left-full ml-2 z-50 whitespace-nowrap rounded-md border border-lunar-border bg-lunar-elevated px-2 py-1 text-xs text-lunar-white opacity-0 shadow-lg transition-opacity group-hover:opacity-100">Debloat</span>
          </span>
        </button>

        <button
          type="button"
          onClick={() => setRoute("audit")}
          className={navItemClass("audit")}
        >
          <span className="flex items-center">
            <History className="w-5 h-5 text-lunar-text-sec" />
            <span className="pointer-events-none absolute left-full ml-2 z-50 whitespace-nowrap rounded-md border border-lunar-border bg-lunar-elevated px-2 py-1 text-xs text-lunar-white opacity-0 shadow-lg transition-opacity group-hover:opacity-100">Audit log</span>
          </span>
        </button>
      </nav>

      {/* Assistant and settings stay anchored to the bottom of the sidebar. */}
      <div className="pt-2 border-t border-lunar-text/15 space-y-1 w-full">
        <button
          type="button"
          onClick={() => setRoute("settings")}
          className={navItemClass("settings")}
        >
          <span className="flex items-center">
            <Settings className="w-5 h-5 text-lunar-text-sec" />
            <span className="pointer-events-none absolute left-full ml-2 z-50 whitespace-nowrap rounded-md border border-lunar-border bg-lunar-elevated px-2 py-1 text-xs text-lunar-white opacity-0 shadow-lg transition-opacity group-hover:opacity-100">Settings</span>
          </span>
        </button>
        {email && (
          <div className="flex items-center gap-2 pl-3 pr-1 pt-2 mt-1 border-t border-lunar-border/60">
            <span className="flex-1 min-w-0 text-[11px] text-lunar-text-sec truncate" title={email}>
              {email}
            </span>
            <button
              type="button"
              onClick={() => void signOut()}
              title="Sign out"
              aria-label="Sign out"
              className="p-1.5 rounded text-lunar-muted hover:text-lunar-white hover:bg-lunar-surface-2 transition-colors cursor-pointer shrink-0"
            >
              <LogOut className="w-3.5 h-3.5" />
            </button>
          </div>
        )}
      </div>
    </aside>
  );
};
