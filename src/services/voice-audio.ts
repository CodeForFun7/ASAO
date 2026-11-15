// Playback for Cal's voice: streamed PCM from the Realtime voice, the Windows voice, and short chimes.

function decodeBase64(data: string): Uint8Array {
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

/** Plays 16-bit mono PCM chunks back to back as they arrive. */
export class PcmStreamPlayer {
  private readonly ctx: AudioContext;
  private readonly sources = new Set<AudioBufferSourceNode>();
  private nextStart = 0;
  private carry: Uint8Array | null = null;
  private finished = false;
  private stopped = false;
  private resolveDone: (() => void) | null = null;

  constructor(private readonly sampleRate = 24_000) {
    this.ctx = new AudioContext({ sampleRate });
  }

  push(base64: string): void {
    if (this.stopped) return;
    let bytes = decodeBase64(base64);
    if (this.carry) {
      const joined = new Uint8Array(this.carry.length + bytes.length);
      joined.set(this.carry);
      joined.set(bytes, this.carry.length);
      bytes = joined;
      this.carry = null;
    }
    if (bytes.length % 2 === 1) {
      this.carry = bytes.slice(bytes.length - 1);
      bytes = bytes.slice(0, bytes.length - 1);
    }
    if (bytes.length === 0) return;

    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const samples = bytes.length / 2;
    const buffer = this.ctx.createBuffer(1, samples, this.sampleRate);
    const channel = buffer.getChannelData(0);
    for (let i = 0; i < samples; i++) channel[i] = view.getInt16(i * 2, true) / 32768;

    if (this.ctx.state === "suspended") void this.ctx.resume();
    const source = this.ctx.createBufferSource();
    source.buffer = buffer;
    source.connect(this.ctx.destination);
    // A short lead-in absorbs network jitter on the first chunk.
    const startAt = Math.max(this.nextStart, this.ctx.currentTime + 0.06);
    source.start(startAt);
    this.nextStart = startAt + buffer.duration;
    this.sources.add(source);
    source.onended = () => {
      this.sources.delete(source);
      this.checkDone();
    };
  }

  /** Resolves when everything pushed so far has played (or playback was stopped). */
  finish(): Promise<void> {
    this.finished = true;
    return new Promise((resolve) => {
      this.resolveDone = resolve;
      this.checkDone();
    });
  }

  stop(): void {
    this.stopped = true;
    for (const source of this.sources) {
      try {
        source.stop();
      } catch {
        // already stopped
      }
    }
    this.sources.clear();
    this.finished = true;
    this.checkDone();
  }

  private checkDone(): void {
    if (this.finished && this.sources.size === 0 && this.resolveDone) {
      const resolve = this.resolveDone;
      this.resolveDone = null;
      void this.ctx.close().catch(() => undefined);
      resolve();
    }
  }
}

function pickSystemVoice(): SpeechSynthesisVoice | null {
  const voices = window.speechSynthesis?.getVoices() ?? [];
  if (voices.length === 0) return null;
  const lang = navigator.language?.toLowerCase() ?? "en-us";
  const sameLang = voices.filter((v) => v.lang.toLowerCase().startsWith(lang.slice(0, 2)));
  const pool = sameLang.length > 0 ? sameLang : voices;
  return (
    pool.find((v) => /natural/i.test(v.name)) ??
    pool.find((v) => /aria|jenny|guy|ava|andrew|emma|brian/i.test(v.name)) ??
    pool.find((v) => v.default) ??
    pool[0]
  );
}

/** Speaks streamed text sentence by sentence with the Windows voice. */
export class SystemSpeaker {
  private buffer = "";
  private pending = 0;
  private finished = false;
  private stopped = false;
  private resolveDone: (() => void) | null = null;
  private readonly voice = pickSystemVoice();

  push(delta: string): void {
    if (this.stopped) return;
    this.buffer += delta;
    let match: RegExpMatchArray | null;
    while ((match = this.buffer.match(/^[\s\S]*?[.!?…](?=\s|$)\s*/)) && match[0].trim().length > 0) {
      // Wait for the next character so "4.2" is not split as a sentence end.
      if (match[0].length === this.buffer.length && !/\s$/.test(match[0])) break;
      this.say(match[0]);
      this.buffer = this.buffer.slice(match[0].length);
    }
  }

  finish(): Promise<void> {
    if (this.buffer.trim()) this.say(this.buffer);
    this.buffer = "";
    this.finished = true;
    return new Promise((resolve) => {
      this.resolveDone = resolve;
      this.checkDone();
    });
  }

  stop(): void {
    this.stopped = true;
    this.buffer = "";
    window.speechSynthesis?.cancel();
    this.pending = 0;
    this.finished = true;
    this.checkDone();
  }

  private say(text: string): void {
    const synth = window.speechSynthesis;
    if (!synth || !text.trim() || this.stopped) return;
    const utterance = new SpeechSynthesisUtterance(text.trim());
    if (this.voice) utterance.voice = this.voice;
    utterance.rate = 1.03;
    this.pending++;
    const done = () => {
      this.pending = Math.max(0, this.pending - 1);
      this.checkDone();
    };
    utterance.onend = done;
    utterance.onerror = done;
    synth.speak(utterance);
  }

  private checkDone(): void {
    if (this.finished && this.pending === 0 && this.resolveDone) {
      const resolve = this.resolveDone;
      this.resolveDone = null;
      resolve();
    }
  }
}

let chimeContext: AudioContext | null = null;

/** Short tones: "wake" when Cal starts listening, "attention" when Cal needs an approval. */
export function playChime(kind: "wake" | "attention" | "miss"): void {
  try {
    chimeContext ??= new AudioContext();
    const ctx = chimeContext;
    if (ctx.state === "suspended") void ctx.resume();
    const notes = kind === "wake" ? [660, 990] : kind === "attention" ? [880, 660, 880] : [520, 390];
    const t0 = ctx.currentTime + 0.01;
    notes.forEach((freq, i) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = "sine";
      osc.frequency.value = freq;
      const start = t0 + i * 0.11;
      gain.gain.setValueAtTime(0, start);
      gain.gain.linearRampToValueAtTime(0.12, start + 0.015);
      gain.gain.exponentialRampToValueAtTime(0.0001, start + 0.16);
      osc.connect(gain).connect(ctx.destination);
      osc.start(start);
      osc.stop(start + 0.18);
    });
  } catch {
    // audio unavailable
  }
}
