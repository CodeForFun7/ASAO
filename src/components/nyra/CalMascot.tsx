import React, { useEffect, useRef } from "react";
import calLogo from "../../assets/cal-logo.png";

// The logo is a 590x533 pixel-art octopus. Each tentacle is cut into thin slices (rows for the legs,
// columns for the arms). Every slice is shifted by a travelling sine wave whose size grows from
// the root to the tip, so the tentacle bends and ripples instead of swinging as one block.
// The body and head are drawn once and never move. Slice shifts are zero at the root, so the
// tentacles stay attached.

const W = 590;
const H = 533;
const STEP = 3;

interface Slice {
  sx: number;
  sy: number;
  sw: number;
  sh: number;
  /** 0 at the root, 1 at the tip. */
  u: number;
}

interface Tentacle {
  slices: Slice[];
  /** Slices shift sideways (legs) or up and down (arms). */
  axis: "x" | "y";
  /** Peak shift at the tip, in image pixels. */
  amp: number;
  /** Waves per second. */
  speed: number;
  /** Wavelengths along the tentacle. */
  waves: number;
  phase: number;
}

/** Legs: horizontal slices. `range(y)` gives [x0, x1) of the tentacle on that row. */
function leg(y0: number, y1: number, range: (y: number) => [number, number]): Slice[] {
  const out: Slice[] = [];
  for (let y = y0; y < y1; y += STEP) {
    const [x0, x1] = range(y);
    out.push({ sx: x0, sy: y, sw: x1 - x0, sh: Math.min(STEP, y1 - y), u: (y - y0) / (y1 - y0) });
  }
  return out;
}

/** Arms: vertical slices. `range(x)` gives [y0, y1) of the tentacle on that column. */
function arm(x0: number, x1: number, range: (x: number) => [number, number]): Slice[] {
  const out: Slice[] = [];
  const dir = x1 > x0 ? 1 : -1;
  const len = Math.abs(x1 - x0);
  for (let i = 0; i < len; i += STEP) {
    const raw = dir > 0 ? x0 + i : x0 - i - STEP;
    const x = Math.max(0, Math.min(raw, W - STEP));
    const [y0, y1] = range(x);
    out.push({ sx: x, sy: y0, sw: STEP, sh: y1 - y0, u: i / len });
  }
  return out;
}

const tentacles: Tentacle[] = [
  // Left arm: root at x=190, tip at x=0.
  { slices: arm(190, 0, (x) => (x < 115 ? [228, 358] : [298, 358])), axis: "y", amp: 20, speed: 0.55, waves: 0.4, phase: 0 },
  // Right arm: root at x=410, tip at x=590.
  { slices: arm(410, 590, (x) => (x > 495 ? [228, 358] : [298, 358])), axis: "y", amp: 20, speed: 0.55, waves: 0.4, phase: 0.5 },
  // Outer left leg.
  { slices: leg(362, 484, (y) => (y < 450 ? [0, 225] : [0, 185])), axis: "x", amp: 22, speed: 0.7, waves: 1.1, phase: 0.1 },
  // Inner left leg.
  { slices: leg(420, 533, (y) => (y < 450 ? [225, 300] : [185, 300])), axis: "x", amp: 22, speed: 0.7, waves: 1.1, phase: 0.35 },
  // Inner right leg.
  { slices: leg(420, 533, (y) => (y < 450 ? [300, 365] : [300, 395])), axis: "x", amp: 22, speed: 0.7, waves: 1.1, phase: 0.6 },
  // Outer right leg.
  { slices: leg(362, 484, (y) => (y < 450 ? [365, 590] : [395, 590])), axis: "x", amp: 22, speed: 0.7, waves: 1.1, phase: 0.85 },
];

const TAU = Math.PI * 2;

export const CalMascot: React.FC<{ className?: string }> = ({ className = "" }) => {
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;

    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    let raf = 0;
    let cancelled = false;
    const img = new Image();

    img.onload = () => {
      if (cancelled) return;

      // Body: the logo with every tentacle slice erased.
      const body = document.createElement("canvas");
      body.width = W;
      body.height = H;
      const b = body.getContext("2d");
      if (!b) return;
      b.drawImage(img, 0, 0, W, H);
      for (const t of tentacles) for (const s of t.slices) b.clearRect(s.sx, s.sy, s.sw, s.sh);

      const draw = (now: number) => {
        const sec = now / 1000;
        ctx.clearRect(0, 0, W, H);
        ctx.drawImage(body, 0, 0);
        for (const t of tentacles) {
          for (const s of t.slices) {
            let shift = 0;
            if (!reduced) {
              const grow = Math.pow(s.u, 1.35);
              // A wave travelling to the tip, plus a slower lean that makes the tentacle flap.
              const wave = Math.sin(TAU * (t.speed * sec + t.phase - s.u * t.waves));
              const flap = 0.55 * Math.sin(TAU * (t.speed * 0.5 * sec + t.phase * 2)) * s.u;
              shift = t.amp * grow * (wave + flap);
            }
            const dx = t.axis === "x" ? shift : 0;
            const dy = t.axis === "y" ? shift : 0;
            ctx.drawImage(img, s.sx, s.sy, s.sw, s.sh, s.sx + dx, s.sy + dy, s.sw, s.sh);
          }
        }
        if (!reduced) raf = requestAnimationFrame(draw);
      };
      raf = requestAnimationFrame(draw);
    };
    img.src = calLogo;

    return () => {
      cancelled = true;
      cancelAnimationFrame(raf);
    };
  }, []);

  return (
    <canvas
      ref={canvasRef}
      width={W}
      height={H}
      role="img"
      aria-label="Cal"
      className={`block select-none ${className}`}
      style={{ aspectRatio: `${W} / ${H}` }}
    />
  );
};
