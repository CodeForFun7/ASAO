// Mirrors the voice part of the Cal agent service (src-python/chatbot/voice.py).

export type VoiceSource = "button" | "wake";

/** What the voice assistant is doing right now. */
export type VoicePhase = "idle" | "preparing" | "listening" | "transcribing" | "thinking" | "speaking";

export type VoiceEvent =
  | { type: "status"; available: boolean; reason: string | null; wake: boolean; wakeEnabled: boolean }
  | { type: "preparing" }
  | { type: "wake" }
  | { type: "listening"; source: VoiceSource }
  | { type: "level"; value: number }
  | { type: "transcribing"; source: VoiceSource }
  | { type: "transcript"; text: string; source: VoiceSource; offline: boolean }
  | { type: "no_speech"; source: VoiceSource }
  | { type: "cancelled" }
  | { type: "error"; message: string };

/** Events of one spoken reply (POST /voice/reply). */
export type SpeechEvent =
  | { type: "mode"; mode: "audio"; sampleRate: number }
  | { type: "mode"; mode: "text" }
  | { type: "audio"; data: string }
  | { type: "text"; delta: string }
  | { type: "end" }
  | { type: "error"; message: string };

export interface VoiceOption {
  id: string;
  label: string;
  detail: string;
}

/** Realtime voices, plus the offline Windows voice. Keep in sync with CAL_VOICES in settings/mod.rs. */
export const CAL_VOICES: VoiceOption[] = [
  { id: "marin", label: "Marin", detail: "Warm, natural (recommended)" },
  { id: "cedar", label: "Cedar", detail: "Calm, deeper (recommended)" },
  { id: "coral", label: "Coral", detail: "Bright, friendly" },
  { id: "sage", label: "Sage", detail: "Soft, steady" },
  { id: "ash", label: "Ash", detail: "Clear, direct" },
  { id: "verse", label: "Verse", detail: "Expressive" },
  { id: "system", label: "Windows voice", detail: "Offline, no audio cost" },
];

export const DEFAULT_CAL_VOICE = "marin";
