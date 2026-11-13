import React, { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { SystemMetrics, SystemTelemetryPoint } from "../../types/process";
import { formatRate } from "../../services/tauri";

interface MultiLineResourceChartProps {
  metrics: SystemMetrics;
  history: SystemTelemetryPoint[];
  onSelectCpu: () => void;
  onSelectMemory: () => void;
}

function buildSmoothPath(coords: { x: number; y: number }[]): string {
  if (coords.length === 0) return "";
  if (coords.length === 1) return `M ${coords[0].x.toFixed(1)},${coords[0].y.toFixed(1)}`;
  let d = `M ${coords[0].x.toFixed(1)},${coords[0].y.toFixed(1)}`;
  for (let i = 0; i < coords.length - 1; i++) {
    const p0 = coords[i], p1 = coords[i + 1];
    const midX = (p0.x + p1.x) / 2;
    d += ` C ${midX.toFixed(1)},${p0.y.toFixed(1)} ${midX.toFixed(1)},${p1.y.toFixed(1)} ${p1.x.toFixed(1)},${p1.y.toFixed(1)}`;
  }
  return d;
}

function useElementSize<T extends HTMLElement>() {
  const ref = useRef<T | null>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const update = () => {
      const { width, height } = el.getBoundingClientRect();
      setSize((prev) =>
        Math.abs(prev.width - width) < 1 && Math.abs(prev.height - height) < 1 ? prev : { width, height }
      );
    };
    update();
    const obs = new ResizeObserver(update);
    obs.observe(el);
    return () => obs.disconnect();
  }, []);
  return [ref, size] as const;
}

const DISK_ACTIVITY_MAX = 500 * 1024 * 1024;
function diskActivityPercent(bytesPerSec: number): number {
  return Math.min(100, (bytesPerSec / DISK_ACTIVITY_MAX) * 100);
}

export const MultiLineResourceChart: React.FC<MultiLineResourceChartProps> = ({
  metrics, history, onSelectCpu, onSelectMemory,
}) => {
  const [chartRef, { width, height }] = useElementSize<HTMLDivElement>();
  const [tooltip, setTooltip] = useState<{ x: number; idx: number } | null>(null);
  const [visibleLines, setVisibleLines] = useState({ cpu: true, ram: true, disk: true });

  const TARGET = 24;
  const PAD_TOP = 8; const PAD_BOTTOM = 24; const PAD_LEFT = 30; const PAD_RIGHT = 8;

  const series = useMemo(() => {
    const fill = (arr: number[], current: number) =>
      arr.length < TARGET
        ? [...Array(TARGET - arr.length).fill(arr[0] ?? current), ...arr]
        : arr.slice(arr.length - TARGET);
    return {
      cpu:  fill(history.map((h) => h.cpuPercent),                          metrics.cpuUsagePercent),
      ram:  fill(history.map((h) => h.memoryPercent),                       metrics.memoryUsagePercent),
      disk: fill(history.map((h) => diskActivityPercent(h.diskBytesPerSec)), diskActivityPercent(metrics.diskBytesPerSec ?? 0)),
    };
  }, [history, metrics]);

  const buildCoords = (values: number[]) => {
    const usableW = Math.max(8, width  - PAD_LEFT - PAD_RIGHT);
    const usableH = Math.max(8, height - PAD_TOP  - PAD_BOTTOM);
    return values.map((v, i) => ({
      x: PAD_LEFT + (i / (TARGET - 1)) * usableW,
      y: PAD_TOP  + usableH - (Math.min(100, Math.max(0, v)) / 100) * usableH,
      val: v,
    }));
  };

  const cpuCoords  = useMemo(() => buildCoords(series.cpu),  [series.cpu,  width, height]);
  const ramCoords  = useMemo(() => buildCoords(series.ram),  [series.ram,  width, height]);
  const diskCoords = useMemo(() => buildCoords(series.disk), [series.disk, width, height]);

  const cpuPath  = useMemo(() => buildSmoothPath(cpuCoords),  [cpuCoords]);
  const ramPath  = useMemo(() => buildSmoothPath(ramCoords),  [ramCoords]);
  const diskPath = useMemo(() => buildSmoothPath(diskCoords), [diskCoords]);

  const yLabels = [0, 25, 50, 75, 100];
  const usableH = Math.max(8, height - PAD_TOP - PAD_BOTTOM);

  const handleMouseMove = (e: React.MouseEvent<SVGSVGElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const mouseX = e.clientX - rect.left;
    const usableW = Math.max(8, width - PAD_LEFT - PAD_RIGHT);
    const ratio = Math.max(0, Math.min(1, (mouseX - PAD_LEFT) / usableW));
    setTooltip({ x: mouseX, idx: Math.round(ratio * (TARGET - 1)) });
  };

  const toggleLine = (key: "cpu" | "ram" | "disk") => {
    setVisibleLines((prev) => {
      const next = { ...prev, [key]: !prev[key] };
      if (!next.cpu && !next.ram && !next.disk) return prev;
      return next;
    });
  };

  const lines = [
    { key: "cpu"  as const, label: "CPU",  color: "var(--color-lunar-white)",   path: cpuPath,  current: metrics.cpuUsagePercent,                          onClick: onSelectCpu },
    { key: "ram"  as const, label: "RAM",  color: "var(--color-lunar-healthy)", path: ramPath,  current: metrics.memoryUsagePercent,                       onClick: onSelectMemory },
    { key: "disk" as const, label: "Disk", color: "var(--color-lunar-ai)",      path: diskPath, current: diskActivityPercent(metrics.diskBytesPerSec ?? 0) },
  ];

  const tooltipData = tooltip
    ? { cpu: series.cpu[tooltip.idx] ?? 0, ram: series.ram[tooltip.idx] ?? 0, disk: series.disk[tooltip.idx] ?? 0 }
    : null;

  return (
    <section className="h-full min-h-0 rounded-xl lunar-glass-card p-5 flex flex-col gap-4">
      {/* Header row: title left, legend right */}
      <header className="flex items-center justify-between gap-4 shrink-0">
        <h2 className="text-[11px] font-mono uppercase tracking-[0.14em] text-lunar-text-sec">
          Resource Usage
        </h2>
        <div className="flex items-center gap-4">
          {lines.map((l) => (
            <button
              key={l.key}
              type="button"
              onClick={() => toggleLine(l.key)}
              className="flex items-center gap-1.5 cursor-pointer group"
              title={`Toggle ${l.label}`}
            >
              <span
                className="w-4 h-0.5 rounded-full transition-opacity"
                style={{ backgroundColor: l.color, opacity: visibleLines[l.key] ? 1 : 0.25 }}
              />
              <span
                className={`text-xs font-mono transition-colors group-hover:text-lunar-white ${
                  visibleLines[l.key] ? "text-lunar-text" : "text-lunar-muted"
                }`}
              >
                {l.label}
              </span>
            </button>
          ))}
        </div>
      </header>

      {/* Live value chips */}
      <div className="flex items-center gap-5 shrink-0">
        {lines.map((l) => (
          <button
            key={l.key}
            type="button"
            onClick={l.onClick}
            disabled={!l.onClick}
            className={`flex items-center gap-2 ${
              l.onClick ? "cursor-pointer hover:opacity-75 transition-opacity" : "cursor-default"
            }`}
          >
            <span className="w-2 h-2 rounded-full shrink-0" style={{ backgroundColor: l.color }} />
            <span className="text-xs text-lunar-text-sec font-medium">{l.label}</span>
            <span className="text-xs font-mono font-semibold text-lunar-white">{l.current.toFixed(0)}%</span>
          </button>
        ))}
        {(metrics.diskBytesPerSec ?? 0) > 512 && (
          <span className="text-[10px] font-mono text-lunar-muted ml-auto">
            {formatRate(metrics.diskBytesPerSec ?? 0)}
          </span>
        )}
      </div>

      {/* Chart — fills remaining height */}
      <div
        ref={chartRef}
        className="relative flex-1 min-h-[72px]"
        onMouseLeave={() => setTooltip(null)}
      >
        {width > 0 && height > 0 && (
          <svg
            width={width} height={height}
            viewBox={`0 0 ${width} ${height}`}
            className="absolute inset-0"
            onMouseMove={handleMouseMove}
          >
            <defs>
              {lines.map((l) => (
                <linearGradient key={l.key} id={`grad-mlc-${l.key}`} x1="0" y1="0" x2="0" y2="1">
                  <stop offset="0%"   stopColor={l.color} stopOpacity="0.15" />
                  <stop offset="100%" stopColor={l.color} stopOpacity="0"    />
                </linearGradient>
              ))}
            </defs>

            {/* Y-axis grid + labels */}
            {yLabels.map((v) => {
              const y = PAD_TOP + usableH - (v / 100) * usableH;
              return (
                <g key={v}>
                  <line
                    x1={PAD_LEFT} y1={y} x2={width - PAD_RIGHT} y2={y}
                    stroke="var(--color-lunar-border)" strokeWidth="0.5" strokeOpacity="0.5"
                  />
                  <text
                    x={PAD_LEFT - 5} y={y + 3.5}
                    textAnchor="end" fontSize="8"
                    fill="var(--color-lunar-muted)" fontFamily="var(--font-mono)"
                  >
                    {v}
                  </text>
                </g>
              );
            })}

            {/* Area fills */}
            {lines.map((l) => {
              if (!visibleLines[l.key]) return null;
              const coords = l.key === "cpu" ? cpuCoords : l.key === "ram" ? ramCoords : diskCoords;
              if (coords.length < 2) return null;
              const usableW = Math.max(8, width - PAD_LEFT - PAD_RIGHT);
              const area = `${l.path} L ${PAD_LEFT + usableW},${height - PAD_BOTTOM} L ${PAD_LEFT},${height - PAD_BOTTOM} Z`;
              return <path key={`area-${l.key}`} d={area} fill={`url(#grad-mlc-${l.key})`} />;
            })}

            {/* Lines */}
            {lines.map((l) => {
              if (!visibleLines[l.key]) return null;
              return (
                <path
                  key={`line-${l.key}`}
                  d={l.path} fill="none"
                  stroke={l.color} strokeWidth="1.5"
                  strokeLinecap="round" strokeLinejoin="round"
                />
              );
            })}

            {/* Hover crosshair */}
            {tooltip && (
              <line
                x1={tooltip.x} y1={PAD_TOP}
                x2={tooltip.x} y2={height - PAD_BOTTOM}
                stroke="var(--color-lunar-border)" strokeWidth="1" strokeDasharray="2,3"
              />
            )}

            {/* Tooltip */}
            {tooltip && tooltipData && (() => {
              const visCount = [visibleLines.cpu, visibleLines.ram, visibleLines.disk].filter(Boolean).length;
              const boxH = 18 + visCount * 16;
              const boxW = 100;
              const bx = Math.min(tooltip.x + 10, width - boxW - 4);
              const by = PAD_TOP + 4;
              const rows = [
                { vis: visibleLines.cpu,  color: "var(--color-lunar-white)",   label: `CPU  ${tooltipData.cpu.toFixed(1)}%` },
                { vis: visibleLines.ram,  color: "var(--color-lunar-healthy)", label: `RAM  ${tooltipData.ram.toFixed(1)}%` },
                { vis: visibleLines.disk, color: "var(--color-lunar-ai)",      label: `Disk ${tooltipData.disk.toFixed(1)}%` },
              ].filter((r) => r.vis);
              return (
                <g>
                  <rect x={bx} y={by} width={boxW} height={boxH} rx="5"
                    fill="#1A1A1A" stroke="var(--color-lunar-border)" strokeWidth="1" />
                  {rows.map((r, i) => (
                    <text key={i} x={bx + 10} y={by + 13 + i * 16}
                      fontSize="9" fill={r.color} fontFamily="var(--font-mono)">
                      {r.label}
                    </text>
                  ))}
                </g>
              );
            })()}

            {/* X-axis */}
            <line
              x1={PAD_LEFT} y1={height - PAD_BOTTOM}
              x2={width - PAD_RIGHT} y2={height - PAD_BOTTOM}
              stroke="var(--color-lunar-border)" strokeWidth="0.5" strokeOpacity="0.5"
            />
          </svg>
        )}
      </div>
    </section>
  );
};
