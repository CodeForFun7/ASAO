import { create } from "zustand";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getSettings } from "../services/widget";
import { cancelListening, configureVoice, listenToVoiceEvents, startListening, streamSpokenReply } from "../services/voice";
import { PcmStreamPlayer, SystemSpeaker, playChime } from "../services/voice-audio";
import { DEFAULT_MODEL, loadNyraSettings } from "../services/nyra";
import { useNyraStore } from "./nyra-store";
import { useProcessStore } from "./process-store";
import { DEFAULT_CAL_VOICE, type VoiceEvent, type VoicePhase, type VoiceSource } from "../types/voice";
import type { AsaoSettings } from "../types/widget";
import type { NyraMessage } from "../types/nyra";

const RECONNECT_MS = 3000;
const STOP_PHRASE = /^\W*(stop|cancel|never ?mind|abort)\b/i;
const SAMPLE_ANSWER = "Hi, this is how I sound. Say Hey Cal any time ASAO is open, and I'll take care of your PC.";

interface VoicePrefs {
  heyCal: boolean;
  speakReplies: boolean;
  voice: string;
}

interface VoiceState {
  /** The Cal service is reachable and has the voice packages. */
  available: boolean;
  serviceOnline: boolean;
  reason: string | null;
  /** The wake word listener is running right now. */
  wakeActive: boolean;
  phase: VoicePhase;
  source: VoiceSource | null;
  /** Microphone level while listening, 0..1. */
  level: number;
  /** What Cal heard. */
  heard: string;
  /** What Cal is saying. */
  spoken: string;
  error: string;
  prefs: VoicePrefs;

  /**
   * Connects to the service; call once per window. The main window also handles "Hey Cal";
   * the widget window (`widget: true`) only handles requests started with its own mic button.
   * Returns a cleanup function.
   */
  start(options?: { widget?: boolean }): () => void;
  /** Mic button: start listening, stop listening, or stop speaking. */
  toggleMic(): Promise<void>;
  stopSpeaking(): void;
  /** Plays a short sample with `voice`. */
  preview(voice: string): Promise<void>;
  clearError(): void;
}

let started = false;
/** This window is the desktop widget: no wake word, no page navigation, no config pushes. */
let widgetMode = false;
/** The mic button of this window started the request that is in progress. */
let ownRequest = false;
let speechAbort: AbortController | null = null;
let stopPlayback: (() => void) | null = null;
const notifiedConfirmations = new Set<string>();
let errorTimer: ReturnType<typeof setTimeout> | undefined;

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

async function bringToFront(): Promise<void> {
  try {
    const win = getCurrentWindow();
    if (await win.isMinimized()) await win.unminimize();
    await win.show();
    await win.setFocus();
  } catch {
    // not running in Tauri
  }
}

function nyraSettings() {
  // The widget may have started before the key was added in the main window.
  return widgetMode ? loadNyraSettings() : useNyraStore.getState().settings;
}

/** Whether a voice event belongs to a request this window started. */
function isMine(source: VoiceSource): boolean {
  return source === "wake" ? !widgetMode : ownRequest;
}

function credentials() {
  const s = nyraSettings();
  return { apiKey: s.apiKey, baseUrl: s.baseUrl };
}

export const useVoiceStore = create<VoiceState>((set, get) => {
  const showError = (message: string) => {
    set({ error: message });
    clearTimeout(errorTimer);
    errorTimer = setTimeout(() => set({ error: "" }), 6000);
  };

  /** Back to idle unless Cal is thinking or speaking. */
  const settle = () => {
    const { phase } = get();
    if (phase !== "thinking" && phase !== "speaking") set({ phase: "idle", source: null, level: 0 });
  };

  const pushConfig = async () => {
    if (widgetMode) return; // the main window owns the service configuration
    const { prefs } = get();
    await configureVoice({
      ...credentials(),
      wakeEnabled: prefs.heyCal,
      voice: prefs.voice,
      speakReplies: prefs.speakReplies,
    });
  };

  const applySettings = (settings: AsaoSettings) => {
    const prefs: VoicePrefs = {
      heyCal: settings.heyCalEnabled ?? false,
      speakReplies: settings.voiceReplies ?? true,
      voice: settings.calVoice || DEFAULT_CAL_VOICE,
    };
    const old = get().prefs;
    if (old.heyCal === prefs.heyCal && old.speakReplies === prefs.speakReplies && old.voice === prefs.voice) return;
    set({ prefs });
    void pushConfig().catch(() => undefined);
  };

  const stopSpeech = () => {
    speechAbort?.abort();
    speechAbort = null;
    stopPlayback?.();
    stopPlayback = null;
  };

  const speak = async (question: string, answer: string, voice: string) => {
    stopSpeech();
    const controller = new AbortController();
    speechAbort = controller;
    set({ phase: "speaking", spoken: "" });
    let pcm: PcmStreamPlayer | null = null;
    let system: SystemSpeaker | null = null;
    stopPlayback = () => {
      pcm?.stop();
      system?.stop();
    };
    try {
      const nyra = nyraSettings();
      await streamSpokenReply(
        { ...credentials(), model: nyra.model || DEFAULT_MODEL, voice, question, answer },
        (event) => {
          if (controller.signal.aborted) return;
          switch (event.type) {
            case "mode":
              if (event.mode === "audio") pcm = new PcmStreamPlayer(event.sampleRate);
              else system = new SystemSpeaker();
              break;
            case "audio":
              pcm?.push(event.data);
              break;
            case "text":
              set((s) => ({ spoken: s.spoken + event.delta }));
              system?.push(event.delta);
              break;
            case "error":
              showError(event.message);
              break;
          }
        },
        controller.signal
      );
      const player = pcm as PcmStreamPlayer | null;
      const speaker = system as SystemSpeaker | null;
      if (!controller.signal.aborted) await (player?.finish() ?? speaker?.finish());
    } catch (err) {
      if (!controller.signal.aborted) showError(errorText(err));
    } finally {
      if (speechAbort === controller) {
        speechAbort = null;
        stopPlayback = null;
        set({ phase: "idle", source: null });
      }
    }
  };

  const answerToSpeak = (reply: NyraMessage | null): string => {
    if (!reply || reply.run?.status === "cancelled") return "";
    return reply.content.trim() || (reply.error ?? "").trim();
  };

  const handleTranscript = async (text: string, source: VoiceSource) => {
    if (!isMine(source)) return;
    ownRequest = false;
    set({ heard: text });
    const nyra = useNyraStore.getState();
    if (nyra.live) {
      if (STOP_PHRASE.test(text)) void nyra.stop();
      else showError("Cal is still working on the last request. Say \"Hey Cal, stop\" to cancel it.");
      settle();
      return;
    }
    if (!nyraSettings().apiKey) {
      showError("Add an API key in Cal settings first.");
      set({ phase: "idle", source: null });
      return;
    }
    if (!widgetMode) {
      useProcessStore.getState().setRoute("assistant");
      if (source === "wake") void bringToFront();
    }
    set({ phase: "thinking", level: 0 });
    notifiedConfirmations.clear();
    const reply = await nyra.send(text);
    if (get().phase !== "thinking") return; // stopped or replaced meanwhile
    const answer = answerToSpeak(reply);
    if (!answer || !get().prefs.speakReplies) {
      set({ phase: "idle", source: null });
      return;
    }
    await speak(text, answer, get().prefs.voice);
  };

  const handleEvent = (event: VoiceEvent) => {
    switch (event.type) {
      case "status":
        set({ serviceOnline: true, available: event.available, reason: event.reason, wakeActive: event.wake });
        break;
      case "preparing":
        // Only shown for the mic button; the wake listener loads its model in the background.
        if (get().phase === "listening" && get().source === "button") set({ phase: "preparing" });
        break;
      case "wake":
        if (widgetMode) break;
        stopSpeech(); // barge-in: talking over Cal stops its answer
        if (get().phase === "speaking") set({ phase: "idle" });
        playChime("wake");
        break;
      case "listening":
        if (!isMine(event.source)) break;
        if (get().phase !== "thinking") set({ phase: "listening", source: event.source, level: 0, heard: "" });
        break;
      case "level":
        if (get().phase === "listening") set({ level: event.value });
        break;
      case "transcribing":
        if (!isMine(event.source)) break;
        if (get().phase !== "thinking") set({ phase: "transcribing", level: 0 });
        break;
      case "transcript":
        void handleTranscript(event.text, event.source);
        break;
      case "no_speech":
        if (!isMine(event.source)) break;
        ownRequest = false;
        if (event.source === "wake") playChime("miss");
        showError("I didn't catch that.");
        settle();
        break;
      case "cancelled":
        ownRequest = false;
        settle();
        break;
      case "error":
        if (widgetMode && !ownRequest) break;
        ownRequest = false;
        showError(event.message);
        settle();
        break;
    }
  };

  /** Plays the attention chime once for each approval Cal asks for during a spoken request. */
  const watchConfirmations = (live: NyraMessage | null) => {
    if (get().phase !== "thinking" || !live?.run) return;
    for (const node of live.run.activities) {
      const card = node.confirmation;
      if (card?.status === "pending" && !notifiedConfirmations.has(card.id)) {
        notifiedConfirmations.add(card.id);
        playChime("attention");
        void bringToFront();
      }
    }
  };

  return {
    available: false,
    serviceOnline: false,
    reason: null,
    wakeActive: false,
    phase: "idle",
    source: null,
    level: 0,
    heard: "",
    spoken: "",
    error: "",
    prefs: { heyCal: false, speakReplies: true, voice: DEFAULT_CAL_VOICE },

    start(options) {
      if (started) return () => {};
      started = true;
      widgetMode = options?.widget ?? false;
      const abort = new AbortController();

      void getSettings().then(applySettings).catch(() => undefined);
      const unlistenSettings = listen<AsaoSettings>("settings:updated", (e) => applySettings(e.payload)).catch(
        () => () => {}
      );
      const unsubscribeNyra = useNyraStore.subscribe((s, prev) => {
        if (s.settings !== prev.settings && !widgetMode) void pushConfig().catch(() => undefined);
        if (s.liveMessage !== prev.liveMessage) watchConfirmations(s.liveMessage);
      });

      void (async () => {
        while (!abort.signal.aborted) {
          try {
            await pushConfig();
            await listenToVoiceEvents(handleEvent, abort.signal);
          } catch {
            // service offline; retry below
          }
          if (abort.signal.aborted) break;
          set({ serviceOnline: false, wakeActive: false });
          settle();
          await new Promise((r) => setTimeout(r, RECONNECT_MS));
        }
      })();

      return () => {
        abort.abort();
        started = false;
        ownRequest = false;
        stopSpeech();
        unsubscribeNyra();
        void unlistenSettings.then((fn) => fn());
      };
    },

    async toggleMic() {
      const { phase } = get();
      if (phase === "speaking") {
        get().stopSpeaking();
        return;
      }
      if (phase === "listening" || phase === "preparing") {
        ownRequest = false;
        set({ phase: "idle", source: null, level: 0 });
        await cancelListening();
        return;
      }
      if (phase !== "idle") return;
      if (!nyraSettings().apiKey) {
        showError("Add an API key in Cal settings first.");
        return;
      }
      ownRequest = true;
      set({ phase: "listening", source: "button", level: 0, heard: "", error: "" });
      try {
        await startListening(credentials());
      } catch (err) {
        ownRequest = false;
        showError(errorText(err));
        set({ phase: "idle", source: null });
      }
    },

    stopSpeaking() {
      stopSpeech();
      if (get().phase === "speaking") set({ phase: "idle", source: null });
    },

    async preview(voice) {
      if (!nyraSettings().apiKey && voice !== "system") {
        showError("Add an API key in Cal settings first.");
        return;
      }
      if (get().phase !== "idle" && get().phase !== "speaking") return;
      await speak("Introduce your voice.", SAMPLE_ANSWER, voice);
    },

    clearError() {
      clearTimeout(errorTimer);
      set({ error: "" });
    },
  };
});
