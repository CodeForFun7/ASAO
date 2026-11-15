import React from "react";
import type { RangeId } from "../../types/telemetry";
import { RANGE_LABEL, useTelemetryStore } from "../../stores/telemetry-store";
import { ProgressBar } from "./charts";
import { NA, TONE_COLOR, type Tone } from "./format";

export const SectionCard: React.FC<{
  id?: string;
  title: string;
  subtitle?: React.ReactNode;
  actions?: React.ReactNode;
  children: React.ReactNode;
  className?: string;
}> = ({ id, title, subtitle, actions, children, className = "" }) => (
  <section id={id} aria-labelledby={id ? `${id}-title` : undefined} className={`tel-card p-4 scroll-mt-16 ${className}`}>
    <header className="mb-3 flex items-start justify-between gap-3">
      <div className="min-w-0">
        <h2 id={id ? `${id}-title` : undefined} className="text-sm font-semibold tracking-tight text-[var(--tel-text)]">
          {title}
        </h2>
        {subtitle && <p className="mt-0.5 text-[11px] text-[var(--tel-muted)]">{subtitle}</p>}
      </div>
      {actions && <div className="shrink-0">{actions}</div>}
    </header>
    {children}
  </section>
);

export const SubHeading: React.FC<{ children: React.ReactNode; right?: React.ReactNode }> = ({ children, right }) => (
  <div className="mb-1.5 flex items-center justify-between">
    <h3 className="text-[11px] font-medium uppercase tracking-wide text-[var(--tel-muted)]">{children}</h3>
    {right}
  </div>
);

export const Badge: React.FC<{ tone?: Tone; children: React.ReactNode; title?: string }> = ({ tone = "neutral", children, title }) => {
  const color = TONE_COLOR[tone];
  return (
    <span
      title={title}
      className="inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[11px] font-medium"
      style={{ borderColor: `color-mix(in srgb, ${color} 45%, transparent)`, color, background: `color-mix(in srgb, ${color} 12%, transparent)` }}
    >
      <span className="inline-block h-1.5 w-1.5 rounded-full" style={{ background: color }} aria-hidden="true" />
      {children}
    </span>
  );
};

export const StatusDot: React.FC<{ tone: Tone; label: string }> = ({ tone, label }) => (
  <span
    role="img"
    aria-label={label}
    title={label}
    className="inline-block h-2 w-2 rounded-full"
    style={{ background: TONE_COLOR[tone] }}
  />
);

/** One labelled reading. A null value shows the unavailable text, with the reason on hover. */
export const Stat: React.FC<{
  label: string;
  value: React.ReactNode;
  sub?: React.ReactNode;
  tone?: Tone;
  reason?: string;
}> = ({ label, value, sub, tone, reason }) => {
  const unavailable = value === NA;
  return (
    <div className="min-w-0" title={unavailable ? reason : undefined}>
      <div className="text-[11px] text-[var(--tel-muted)] truncate">{label}</div>
      <div
        className="text-sm font-semibold truncate"
        style={{ color: unavailable ? "var(--tel-muted)" : tone ? TONE_COLOR[tone] : "var(--tel-text)" }}
      >
        {value}
      </div>
      {sub && <div className="text-[10px] text-[var(--tel-muted)] truncate">{sub}</div>}
    </div>
  );
};

export const KeyValue: React.FC<{ label: string; value: React.ReactNode; reason?: string }> = ({ label, value, reason }) => {
  const unavailable = value === NA;
  return (
    <div className="flex items-baseline justify-between gap-3 py-1 text-xs" title={unavailable ? reason : undefined}>
      <span className="text-[var(--tel-text-2)]">{label}</span>
      <span className={`text-right font-medium ${unavailable ? "text-[var(--tel-muted)]" : "text-[var(--tel-text)]"}`}>{value}</span>
    </div>
  );
};

export const Unavailable: React.FC<{ title: string; reason: string; compact?: boolean }> = ({ title, reason, compact }) => (
  <div
    className={`rounded-lg border border-dashed text-center ${compact ? "px-3 py-3" : "px-4 py-6"}`}
    style={{ borderColor: "var(--tel-border-strong)", background: "var(--tel-elevated)" }}
    role="status"
  >
    <div className="text-xs font-medium text-[var(--tel-text-2)]">{title}</div>
    <div className="mx-auto mt-1 max-w-md text-[11px] leading-relaxed text-[var(--tel-muted)]">{reason}</div>
  </div>
);

export const Segmented = <T extends string>({
  options,
  value,
  onChange,
  label,
}: {
  options: { id: T; label: string }[];
  value: T;
  onChange: (id: T) => void;
  label: string;
}) => (
  <div role="tablist" aria-label={label} className="inline-flex rounded-lg border p-0.5" style={{ borderColor: "var(--tel-border)", background: "var(--tel-elevated)" }}>
    {options.map((o) => {
      const on = o.id === value;
      return (
        <button
          key={o.id}
          type="button"
          role="tab"
          aria-selected={on}
          onClick={() => onChange(o.id)}
          className="rounded-md px-2.5 py-1 text-[11px] font-medium cursor-pointer transition-colors"
          style={{
            background: on ? "var(--tel-accent)" : "transparent",
            color: on ? "#ffffff" : "var(--tel-text-2)",
          }}
        >
          {o.label}
        </button>
      );
    })}
  </div>
);

const RANGES: RangeId[] = ["1m", "5m", "15m", "1h", "24h", "session"];

export const RangeSelector: React.FC = () => {
  const range = useTelemetryStore((s) => s.range);
  const setRange = useTelemetryStore((s) => s.setRange);
  return (
    <Segmented
      label="Time range"
      value={range}
      onChange={setRange}
      options={RANGES.map((id) => ({ id, label: RANGE_LABEL[id] }))}
    />
  );
};

export const TextButton: React.FC<
  React.ButtonHTMLAttributes<HTMLButtonElement> & { variant?: "default" | "primary" }
> = ({ variant = "default", className = "", style, ...rest }) => (
  <button
    type="button"
    {...rest}
    className={`inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1 text-[11px] font-medium cursor-pointer transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${className}`}
    style={{
      borderColor: variant === "primary" ? "var(--tel-accent)" : "var(--tel-border-strong)",
      color: variant === "primary" ? "#ffffff" : "var(--tel-text)",
      background: variant === "primary" ? "var(--tel-accent)" : "transparent",
      ...style,
    }}
  />
);

export const ProgressBarRow: React.FC<{ label: string; value: number | null; color: string; right?: React.ReactNode }> = ({
  label,
  value,
  color,
  right,
}) => (
  <div>
    <div className="mb-1 flex items-center justify-between text-[11px]">
      <span className="text-[var(--tel-text-2)]">{label}</span>
      <span className="font-medium text-[var(--tel-text)]">{right ?? (value === null ? NA : `${value.toFixed(0)}%`)}</span>
    </div>
    <ProgressBar value={value} color={color} label={label} />
  </div>
);