// Client for the voice endpoints of the Cal agent service (src-python/chatbot/voice.py).

import { NYRA_BASE, NYRA_HEADERS, SERVICE_OFFLINE_MESSAGE, readEventStream } from "./nyra";
import type { SpeechEvent, VoiceEvent } from "../types/voice";

export interface VoiceCredentials {
  apiKey: string;
  baseUrl: string;
}

export interface VoiceConfig extends VoiceCredentials {
  wakeEnabled: boolean;
  voice: string;
  speakReplies: boolean;
}

export interface SpokenReplyRequest extends VoiceCredentials {
  model: string;
  voice: string;
  question: string;
  answer: string;
}

function credentialsBody(c: VoiceCredentials) {
  return { api_key: c.apiKey.trim(), base_url: c.baseUrl.trim() || null };
}

async function post(path: string, body: unknown, signal?: AbortSignal): Promise<Response> {
  let response: Response;
  try {
    response = await fetch(`${NYRA_BASE}${path}`, {
      method: "POST",
      headers: NYRA_HEADERS,
      body: JSON.stringify(body),
      signal,
    });
  } catch (err) {
    if (signal?.aborted) throw err;
    throw new Error(SERVICE_OFFLINE_MESSAGE);
  }
  if (!response.ok) {
    const payload = await response.json().catch(() => ({}));
    const detail = (payload as { detail?: unknown }).detail;
    throw new Error(typeof detail === "string" ? detail : `Voice request failed (${response.status}).`);
  }
  return response;
}

export async function configureVoice(config: VoiceConfig): Promise<void> {
  await post("/voice/config", {
    ...credentialsBody(config),
    wake_enabled: config.wakeEnabled,
    voice: config.voice,
    speak_replies: config.speakReplies,
  });
}

/** Starts listening for one spoken request. The transcript arrives as a voice event. */
export async function startListening(credentials: VoiceCredentials): Promise<void> {
  await post("/voice/listen", credentialsBody(credentials));
}

export async function cancelListening(): Promise<void> {
  await post("/voice/cancel", {}).catch(() => undefined);
}

/** Streams voice events until the service stops or `signal` aborts. */
export async function listenToVoiceEvents(onEvent: (event: VoiceEvent) => void, signal: AbortSignal): Promise<void> {
  const response = await fetch(`${NYRA_BASE}/voice/events`, { headers: NYRA_HEADERS, signal });
  if (!response.ok || !response.body) throw new Error(`Voice events failed (${response.status}).`);
  await readEventStream<VoiceEvent>(response.body, onEvent);
}

/** Streams the spoken version of an answer: PCM audio, or text for the Windows voice. */
export async function streamSpokenReply(
  request: SpokenReplyRequest,
  onEvent: (event: SpeechEvent) => void,
  signal: AbortSignal
): Promise<void> {
  const response = await post(
    "/voice/reply",
    {
      ...credentialsBody(request),
      model: request.model,
      voice: request.voice,
      question: request.question.slice(0, 12_000),
      answer: request.answer.slice(0, 60_000),
    },
    signal
  );
  if (!response.body) return;
  await readEventStream<SpeechEvent>(response.body, onEvent);
}
