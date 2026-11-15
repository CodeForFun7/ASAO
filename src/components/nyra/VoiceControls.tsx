import React from "react";
import { AudioLines, Ear, LoaderCircle, Mic, Square } from "lucide-react";
import { useVoiceStore } from "../../stores/voice-store";

/** Mic button for the composer: talk to Cal, stop listening, or stop Cal speaking. */
export const MicButton: React.FC<{ size: "sm" | "md"; busy: boolean }> = ({ size, busy }) => {
  const phase = useVoiceStore((s) => s.phase);
  const level = useVoiceStore((s) => s.level);
  const available = useVoiceStore((s) => s.available);
  const online = useVoiceStore((s) => s.serviceOnline);
  const reason = useVoiceStore((s) => s.reason);
  const toggleMic = useVoiceStore((s) => s.toggleMic);

  const box = size === "md" ? "w-8 h-8" : "w-7 h-7";
  const listening = phase === "listening" || phase === "preparing";
  const working = phase === "transcribing" || phase === "thinking";
  const speaking = phase === "speaking";
  const disabled = !online || !available || working || (busy && !speaking && !listening);

  const title = !online
    ? "Voice needs the Cal agent service"
    : !available
      ? reason ?? "Voice is not available"
      : speaking
        ? "Stop speaking"
        : listening
          ? "Stop listening"
          : working
            ? "Cal is working"
            : busy
              ? "Cal is working"
              : "Talk to Cal";

  return (
    <button
      type="button"
      onClick={() => void toggleMic()}
      disabled={disabled}
      title={title}
      aria-label={title}
      aria-pressed={listening}
      className={`${box} shrink-0 rounded-lg flex items-center justify-center transition-colors disabled:opacity-40 disabled:cursor-not-allowed ${
        listening || speaking
          ? "bg-lunar-accent text-lunar-bg"
          : "text-lunar-text-sec hover:bg-lunar-hover hover:text-lunar-text"
      }`}
      style={
        listening
          ? { boxShadow: `0 0 0 ${Math.round(2 + level * 7)}px color-mix(in srgb, var(--color-lunar-accent) 28%, transparent)` }
          : undefined
      }
    >
      {working ? (
        <LoaderCircle className="w-4 h-4 animate-spin" />
      ) : speaking ? (
        <Square className="w-3.5 h-3.5 fill-current" />
      ) : (
        <Mic className="w-4 h-4" />
      )}
    </button>
  );
};

const PHASE_TEXT: Record<string, string> = {
  preparing: "Getting the microphone ready…",
  listening: "Listening… say what you need",
  transcribing: "Got it, writing it down…",
  thinking: "Working on it…",
  speaking: "Speaking",
};

/** One line above the composer while a spoken request is in progress. */
export const VoiceStatusBar: React.FC = () => {
  const phase = useVoiceStore((s) => s.phase);
  const heard = useVoiceStore((s) => s.heard);
  const spoken = useVoiceStore((s) => s.spoken);
  const error = useVoiceStore((s) => s.error);
  const toggleMic = useVoiceStore((s) => s.toggleMic);
  const stopSpeaking = useVoiceStore((s) => s.stopSpeaking);

  if (phase === "idle" && !error) return null;
  if (phase === "idle") {
    return <p className="mb-2 px-1 text-[11px] text-lunar-text-sec">{error}</p>;
  }

  const detail = phase === "speaking" ? spoken : phase === "thinking" ? heard : "";
  return (
    <div className="mb-2 flex items-center gap-2 rounded-xl border border-lunar-border bg-lunar-surface px-3 py-2 text-[11px] text-lunar-text-sec">
      {phase === "speaking" ? (
        <AudioLines className="w-3.5 h-3.5 text-lunar-accent shrink-0 animate-pulse" />
      ) : (
        <Mic className={`w-3.5 h-3.5 text-lunar-accent shrink-0 ${phase === "listening" ? "animate-pulse" : ""}`} />
      )}
      <span className="font-medium text-lunar-text shrink-0">{PHASE_TEXT[phase]}</span>
      {detail && <span className="truncate min-w-0">“{detail.trim()}”</span>}
      <span className="flex-1" />
      {(phase === "listening" || phase === "preparing") && (
        <button type="button" onClick={() => void toggleMic()} className="text-lunar-text-sec hover:text-lunar-white shrink-0">
          Cancel
        </button>
      )}
      {phase === "speaking" && (
        <button type="button" onClick={stopSpeaking} className="text-lunar-text-sec hover:text-lunar-white shrink-0">
          Stop
        </button>
      )}
    </div>
  );
};

/** Header badge while the "Hey Cal" listener is running. */
export const HeyCalBadge: React.FC = () => {
  const wakeActive = useVoiceStore((s) => s.wakeActive);
  if (!wakeActive) return null;
  return (
    <span
      className="flex items-center gap-1 text-[11px] text-lunar-text-sec"
      title="Say “Hey Cal” to talk. The wake word is detected on this PC."
    >
      <Ear className="w-3 h-3 text-lunar-accent" />
      Hey Cal
    </span>
  );
};
