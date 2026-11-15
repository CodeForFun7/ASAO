import React, { useRef } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** Pointer travel (px) that turns a press into a drag instead of a click. */
const DRAG_THRESHOLD = 4;

/**
 * The widget collapsed to the app icon. Drag it anywhere on screen; click it to open the
 * widget again at that spot.
 */
export const CollapsedWidget: React.FC<{ onExpand: () => void }> = ({ onExpand }) => {
  const press = useRef<{ x: number; y: number } | null>(null);

  const onPointerDown = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    press.current = { x: e.screenX, y: e.screenY };
    e.currentTarget.setPointerCapture(e.pointerId);
  };

  const onPointerMove = (e: React.PointerEvent) => {
    const start = press.current;
    if (!start || !(e.buttons & 1)) return;
    if (Math.hypot(e.screenX - start.x, e.screenY - start.y) < DRAG_THRESHOLD) return;
    press.current = null;
    e.currentTarget.releasePointerCapture(e.pointerId);
    try {
      // Windows takes over the mouse until the button is released.
      void getCurrentWindow().startDragging();
    } catch {
      // browser preview
    }
  };

  const onPointerUp = () => {
    if (!press.current) return;
    press.current = null;
    onExpand();
  };

  return (
    <div className="h-screen w-screen flex items-center justify-center select-none">
      <button
        type="button"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={() => (press.current = null)}
        onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && onExpand()}
        title="Click to open ASAO, drag to move"
        aria-label="Open ASAO widget"
        // Always dark: the silver logo needs the contrast on any wallpaper.
        className="w-[52px] h-[52px] rounded-full flex items-center justify-center bg-[#1c1c1c]/90 border border-white/15 shadow-lg cursor-pointer transition-transform hover:scale-105 active:scale-95"
      >
        <img src="/logo.png" alt="" draggable={false} className="w-8 h-8 pointer-events-none" />
      </button>
    </div>
  );
};
