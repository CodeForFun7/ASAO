"""Voice for Cal: the "Hey Cal" wake word, speech capture, transcription and spoken replies.

The microphone is read here, in the agent service, so the webview needs no microphone
permission and the wake word works on every page of the app.

  * Wake word and end-of-speech detection run on this PC with Vosk (small English model,
    about 40 MB, downloaded on first use). Nothing leaves the PC until "Hey Cal" is heard
    or the mic button is pressed.
  * A finished request is transcribed with OpenAI `gpt-transcribe`. The offline Vosk text
    is the fallback when the provider has no transcription endpoint.
  * Spoken replies: a Realtime voice model reads Cal's written answer and says a short
    spoken version of it, streamed as 24 kHz PCM. If Realtime is not available, the chat
    model writes the spoken version and the app reads it with the Windows voice.

The microphone thread publishes events to every `/voice/events` subscriber. The stream is
opened only while it is needed: during a capture, or while the wake word is on and the app
window is connected.
"""

from __future__ import annotations

import array
import asyncio
import io
import json
import logging
import math
import re
import threading
import time
import wave
from collections import deque
from dataclasses import dataclass
from typing import Any, AsyncIterator

import openai

log = logging.getLogger("cal.voice")

try:
    import vosk

    vosk.SetLogLevel(-1)
except ImportError:  # optional dependency
    vosk = None

try:
    import sounddevice as sd
except (ImportError, OSError):  # missing package or PortAudio
    sd = None

# ---------------------------------------------------------------------------
# Settings
# ---------------------------------------------------------------------------

SAMPLE_RATE = 16_000
CHUNK_SAMPLES = 1_600  # 100 ms per read
CHUNK_SECONDS = CHUNK_SAMPLES / SAMPLE_RATE

VOSK_MODEL = "vosk-model-small-en-us-0.15"

# The grammar holds the wake phrases plus near misses, so ordinary speech is not forced
# onto "hey cal". Only WAKE_PHRASES trigger.
WAKE_GRAMMAR = ["hey cal", "hey call", "hey kal", "okay cal", "hey carl", "hey cow", "hey", "cal", "[unk]"]
WAKE_PHRASES = ("hey cal", "hey call", "hey kal", "okay cal")
WAKE_COOLDOWN_SECONDS = 1.5
# Audio kept from just before the wake word was recognised, so a request spoken in the same
# breath ("Hey Cal, free up space") keeps its first word.
PRE_ROLL_CHUNKS = 4

NO_SPEECH_SECONDS = {"wake": 6.0, "button": 8.0}
END_SILENCE_SECONDS = 0.9
MAX_REQUEST_SECONDS = 20.0
MIN_SPEECH_RMS = 60.0
# Keep the wake listener running briefly after the window disconnects (page reload).
SUBSCRIBER_GRACE_SECONDS = 10.0

TRANSCRIBE_MODELS = ("gpt-transcribe", "gpt-4o-mini-transcribe")
TRANSCRIBE_PROMPT = (
    "A short spoken request to Cal, the assistant in the ASAO app for Windows. Topics: processes, "
    "startup apps, storage, temporary files, duplicates, leftovers, installed and unused apps."
)
TRANSCRIBE_KEYWORDS = ["Cal", "ASAO", "startup apps", "temp files", "leftovers", "duplicates", "C drive", "D drive"]

REALTIME_MODEL = "gpt-realtime-2.1-mini"
REALTIME_URL = f"wss://api.openai.com/v1/realtime?model={REALTIME_MODEL}"
REALTIME_SAMPLE_RATE = 24_000
REALTIME_VOICES = ("marin", "cedar", "coral", "sage", "ash", "verse", "ballad", "alloy", "echo", "shimmer")
SYSTEM_VOICE = "system"
DEFAULT_VOICE = "marin"
WARM_SESSION_SECONDS = 15 * 60
MAX_ANSWER_CHARS = 8_000

_WAKE_PREFIX = re.compile(r"^\W*(?:(?:hey|hi|hello|ok|okay|a)\W+)?(?:cal|call|kal|carl|cale)\b\W*", re.IGNORECASE)


def unavailable_reason() -> str | None:
    if vosk is None:
        return "Voice needs the vosk package: pip install -r src-python/requirements.txt"
    if sd is None:
        return "Voice needs the sounddevice package: pip install -r src-python/requirements.txt"
    return None


def clean_voice(voice: str | None) -> str:
    voice = (voice or "").strip().lower()
    return voice if voice in REALTIME_VOICES or voice == SYSTEM_VOICE else DEFAULT_VOICE


def is_openai_endpoint(base_url: str | None) -> bool:
    return not base_url or "api.openai.com" in base_url


def strip_wake_phrase(text: str) -> str:
    return _WAKE_PREFIX.sub("", text, count=1).strip()


@dataclass(frozen=True)
class Credentials:
    api_key: str
    base_url: str | None


def _client(creds: Credentials, timeout: float = 30) -> openai.AsyncOpenAI:
    return openai.AsyncOpenAI(api_key=creds.api_key, base_url=creds.base_url, timeout=timeout, max_retries=1)


def friendly_voice_error(exc: BaseException) -> str:
    if isinstance(exc, openai.AuthenticationError):
        return "The API key was rejected. Check it in Cal settings."
    if isinstance(exc, openai.RateLimitError):
        return "The model provider is rate limiting requests. Try again in a moment."
    if isinstance(exc, openai.APIConnectionError):
        return "Could not reach the model provider. Check the internet connection."
    if isinstance(exc, openai.APIError):
        return f"The model provider returned an error: {exc.message}"
    return f"Voice error: {exc}"


# ---------------------------------------------------------------------------
# Audio helpers
# ---------------------------------------------------------------------------


def rms(chunk: bytes) -> float:
    samples = array.array("h", chunk)
    if not samples:
        return 0.0
    return math.sqrt(sum(s * s for s in samples) / len(samples))


def to_wav(chunks: list[bytes]) -> bytes:
    buffer = io.BytesIO()
    with wave.open(buffer, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(SAMPLE_RATE)
        out.writeframes(b"".join(chunks))
    return buffer.getvalue()


class WakeSpotter:
    """Recognises the wake phrase with a grammar-restricted Vosk recogniser."""

    def __init__(self, model: Any) -> None:
        self._rec = vosk.KaldiRecognizer(model, SAMPLE_RATE, json.dumps(WAKE_GRAMMAR))

    def feed(self, chunk: bytes) -> bool:
        if self._rec.AcceptWaveform(chunk):
            text = json.loads(self._rec.Result()).get("text", "")
        else:
            text = json.loads(self._rec.PartialResult()).get("partial", "")
        if any(phrase in text for phrase in WAKE_PHRASES):
            self._rec.Reset()
            return True
        return False

    def reset(self) -> None:
        self._rec.Reset()


class Capture:
    """Collects one spoken request and decides when it has ended.

    Speech is detected from loudness (relative to the room's noise floor) and from new words
    in the offline recogniser, so a quiet microphone still works. The request ends after
    END_SILENCE_SECONDS without either.
    """

    def __init__(self, source: str, model: Any, pre_roll: list[bytes], noise_floor: float) -> None:
        self.source = source
        self.chunks: list[bytes] = list(pre_roll)
        self._rec = vosk.KaldiRecognizer(model, SAMPLE_RATE) if model is not None else None
        self.threshold = max(noise_floor * 3.0, MIN_SPEECH_RMS)
        self._baseline = ""
        self._last_partial = ""
        self._final_words: list[str] = []
        for chunk in pre_roll:  # words already in the pre-roll do not count as new speech
            self._recognise(chunk)
        self._baseline = self._current_text()
        self._count = 0
        self._loud_run = 0
        self.heard = False
        self._last_activity = 0
        self._no_speech_chunks = int(NO_SPEECH_SECONDS.get(source, 8.0) / CHUNK_SECONDS)
        self._end_chunks = int(END_SILENCE_SECONDS / CHUNK_SECONDS)
        self._max_chunks = int(MAX_REQUEST_SECONDS / CHUNK_SECONDS)

    def _recognise(self, chunk: bytes) -> bool:
        """Feeds the offline recogniser; True when its text changed."""
        if self._rec is None:
            return False
        before = self._current_text()
        if self._rec.AcceptWaveform(chunk):
            text = json.loads(self._rec.Result()).get("text", "")
            if text:
                self._final_words.append(text)
            self._last_partial = ""
        else:
            self._last_partial = json.loads(self._rec.PartialResult()).get("partial", "")
        return self._current_text() != before

    def _current_text(self) -> str:
        return " ".join([*self._final_words, self._last_partial]).strip()

    def feed(self, chunk: bytes) -> str | None:
        """Returns None to keep listening, "done" when the request ended, "no_speech" on timeout."""
        self.chunks.append(chunk)
        self._count += 1
        words_changed = self._recognise(chunk) and self._current_text() != self._baseline
        loud = rms(chunk) > self.threshold
        self._loud_run = self._loud_run + 1 if loud else 0
        if words_changed or self._loud_run >= 2:
            self.heard = True
        if self.heard and (loud or words_changed):
            self._last_activity = self._count
        if self._count >= self._max_chunks:
            return "done" if self.heard else "no_speech"
        if not self.heard:
            return "no_speech" if self._count >= self._no_speech_chunks else None
        return "done" if self._count - self._last_activity >= self._end_chunks else None

    def offline_text(self) -> str:
        if self._rec is not None:
            text = json.loads(self._rec.FinalResult()).get("text", "")
            if text:
                self._final_words.append(text)
            self._last_partial = ""
        text = self._current_text()
        if self._baseline and text.startswith(self._baseline):
            text = text[len(self._baseline):].strip()
        return text

    def wav(self) -> bytes:
        return to_wav(self.chunks)


# ---------------------------------------------------------------------------
# Transcription
# ---------------------------------------------------------------------------


async def transcribe(creds: Credentials, wav: bytes) -> str:
    client = _client(creds, timeout=25)
    last_error: Exception | None = None
    for model in TRANSCRIBE_MODELS:
        extra = {"keywords": TRANSCRIBE_KEYWORDS} if model == "gpt-transcribe" else None
        try:
            result = await client.audio.transcriptions.create(
                model=model,
                file=("request.wav", wav, "audio/wav"),
                prompt=TRANSCRIBE_PROMPT,
                extra_body=extra,
            )
            return (getattr(result, "text", "") or "").strip()
        except (openai.NotFoundError, openai.BadRequestError) as exc:  # model not offered: try the next one
            last_error = exc
            continue
    assert last_error is not None
    raise last_error


# ---------------------------------------------------------------------------
# Microphone engine
# ---------------------------------------------------------------------------


class VoiceEngine:
    def __init__(self) -> None:
        self._loop: asyncio.AbstractEventLoop | None = None
        self._loop_thread: int | None = None
        self._lock = threading.Lock()
        self._signal = threading.Event()
        self._stop = threading.Event()
        self._cancel = threading.Event()
        self._thread: threading.Thread | None = None
        self._subscribers: set[asyncio.Queue[dict[str, Any]]] = set()
        self._subscriber_count = 0
        self._last_left = 0.0

        self._wake_enabled = False
        self._wake_backoff_until = 0.0
        self._capture_request: str | None = None
        self._capturing = False
        self._transcribing = 0
        self._mic_open = False
        self._model: Any = None
        self._model_failed_until = 0.0

        self.credentials: Credentials | None = None
        self.voice = DEFAULT_VOICE
        self.speak_replies = True
        self.speaker = RealtimeSpeaker()

    # -- lifecycle ---------------------------------------------------------

    def start(self, loop: asyncio.AbstractEventLoop) -> None:
        self._loop = loop
        self._loop_thread = threading.get_ident()
        if unavailable_reason() is None and self._thread is None:
            self._thread = threading.Thread(target=self._run, name="cal-voice", daemon=True)
            self._thread.start()

    async def shutdown(self) -> None:
        self._stop.set()
        self._signal.set()
        if self._thread is not None:
            await asyncio.to_thread(self._thread.join, 2.0)
            self._thread = None
        await self.speaker.close()

    # -- public API (event loop thread) -------------------------------------

    def configure(self, wake_enabled: bool, credentials: Credentials | None, voice: str, speak_replies: bool) -> None:
        with self._lock:
            self._wake_enabled = wake_enabled
            self._wake_backoff_until = 0.0
        self.credentials = credentials
        self.voice = clean_voice(voice)
        self.speak_replies = speak_replies
        self._signal.set()
        self._publish_status()

    def listen(self, credentials: Credentials | None) -> None:
        if credentials is not None:
            self.credentials = credentials
        with self._lock:
            if not self._capturing:
                self._capture_request = "button"
        self._cancel.clear()
        self._signal.set()

    def cancel(self) -> None:
        with self._lock:
            self._capture_request = None
        self._cancel.set()
        self._signal.set()

    def status(self) -> dict[str, Any]:
        reason = unavailable_reason()
        return {
            "type": "status",
            "available": reason is None,
            "reason": reason,
            "wake": self._mic_open and self._wake_wanted(),
            "wakeEnabled": self._wake_enabled,
        }

    async def events(self) -> AsyncIterator[dict[str, Any] | None]:
        """Events for one subscriber; None every 15 s without events (keep-alive)."""
        queue: asyncio.Queue[dict[str, Any]] = asyncio.Queue(maxsize=512)
        self._subscribers.add(queue)
        self._subscriber_count = len(self._subscribers)
        self._signal.set()
        try:
            yield self.status()
            while True:
                try:
                    yield await asyncio.wait_for(queue.get(), 15)
                except asyncio.TimeoutError:
                    yield None
        finally:
            self._subscribers.discard(queue)
            self._subscriber_count = len(self._subscribers)
            self._last_left = time.monotonic()
            self._signal.set()

    # -- events -------------------------------------------------------------

    def _broadcast(self, event: dict[str, Any]) -> None:
        for queue in list(self._subscribers):
            if queue.full():
                if event.get("type") == "level":
                    continue
                try:
                    queue.get_nowait()
                except asyncio.QueueEmpty:
                    pass
            queue.put_nowait(event)

    def _publish(self, event: dict[str, Any]) -> None:
        """Thread-safe publish."""
        loop = self._loop
        if loop is None or loop.is_closed():
            return
        try:
            if threading.get_ident() == self._loop_thread:
                self._broadcast(event)
            else:
                loop.call_soon_threadsafe(self._broadcast, event)
        except RuntimeError:  # loop shutting down
            pass

    def _publish_status(self) -> None:
        self._publish(self.status())

    # -- microphone thread ----------------------------------------------------

    def _wake_wanted(self) -> bool:
        if not self._wake_enabled or time.monotonic() < self._wake_backoff_until:
            return False
        return self._subscriber_count > 0 or time.monotonic() - self._last_left < SUBSCRIBER_GRACE_SECONDS

    def _ensure_model(self) -> Any:
        if self._model is not None:
            return self._model
        if time.monotonic() < self._model_failed_until:
            raise RuntimeError("The offline speech model is not available yet.")
        self._publish({"type": "preparing"})
        try:
            self._model = vosk.Model(model_name=VOSK_MODEL)  # downloads about 40 MB on first use
        except Exception as exc:
            self._model_failed_until = time.monotonic() + 30
            raise RuntimeError(f"Could not load the offline speech model ({exc}). Check the internet connection for the first download.") from exc
        return self._model

    def _set_mic(self, open_: bool) -> None:
        if self._mic_open != open_:
            self._mic_open = open_
            self._publish_status()

    def _run(self) -> None:
        stream = None
        spotter: WakeSpotter | None = None
        capture: Capture | None = None
        ring: deque[bytes] = deque(maxlen=PRE_ROLL_CHUNKS)
        levels: deque[float] = deque(maxlen=50)
        cooldown_until = 0.0
        tick = 0

        def close_stream() -> None:
            nonlocal stream
            if stream is not None:
                try:
                    stream.stop()
                    stream.close()
                except Exception:
                    pass
                stream = None
            ring.clear()
            self._set_mic(False)

        while not self._stop.is_set():
            with self._lock:
                pending = self._capture_request
            if capture is None and pending is None and not self._wake_wanted():
                close_stream()
                self._signal.wait(1.0)
                self._signal.clear()
                continue

            try:
                model = self._ensure_model()
                if stream is None:
                    stream = sd.RawInputStream(
                        samplerate=SAMPLE_RATE, channels=1, dtype="int16", blocksize=CHUNK_SAMPLES
                    )
                    stream.start()
                    self._set_mic(True)
                if spotter is None:
                    spotter = WakeSpotter(model)
            except Exception as exc:
                close_stream()
                with self._lock:
                    self._capture_request = None
                    self._wake_backoff_until = time.monotonic() + 30
                capture = None
                self._publish({"type": "error", "message": _mic_error(exc)})
                self._publish_status()
                self._stop.wait(1.0)
                continue

            try:
                data, _overflowed = stream.read(CHUNK_SAMPLES)
                chunk = bytes(data)
            except Exception as exc:
                close_stream()
                capture = None
                self._capturing = False
                with self._lock:
                    self._wake_backoff_until = time.monotonic() + 30
                self._publish({"type": "error", "message": _mic_error(exc)})
                self._publish_status()
                self._stop.wait(1.0)
                continue

            if self._cancel.is_set():
                self._cancel.clear()
                if capture is not None:
                    capture = None
                    self._capturing = False
                    spotter.reset()
                    cooldown_until = time.monotonic() + WAKE_COOLDOWN_SECONDS
                    self._publish({"type": "cancelled"})

            if capture is None:
                levels.append(rms(chunk))
                with self._lock:
                    request, self._capture_request = self._capture_request, None
                if request is not None:
                    capture = Capture(request, model, [], _noise_floor(levels))
                    self._capturing = True
                    spotter.reset()
                    self._publish({"type": "listening", "source": request})
                    ring.append(chunk)
                    continue

            if capture is not None:
                result = capture.feed(chunk)
                tick += 1
                if tick % 2 == 0:
                    level = min(1.0, rms(chunk) / max(capture.threshold * 4, 1.0))
                    self._publish({"type": "level", "value": round(level, 3)})
                if result is not None:
                    self._finish(capture, result)
                    capture = None
                    self._capturing = False
                    spotter.reset()
                    cooldown_until = time.monotonic() + WAKE_COOLDOWN_SECONDS
            elif self._wake_wanted() and time.monotonic() >= cooldown_until:
                if spotter.feed(chunk):
                    self._publish({"type": "wake"})
                    capture = Capture("wake", model, list(ring), _noise_floor(levels))
                    self._capturing = True
                    self._publish({"type": "listening", "source": "wake"})
            ring.append(chunk)

        close_stream()

    def _finish(self, capture: Capture, result: str) -> None:
        if result == "no_speech":
            self._publish({"type": "no_speech", "source": capture.source})
            return
        offline = capture.offline_text()
        wav = capture.wav()
        self._publish({"type": "transcribing", "source": capture.source})
        if self._loop is not None:
            asyncio.run_coroutine_threadsafe(self._transcribe(capture.source, wav, offline), self._loop)

    async def _transcribe(self, source: str, wav: bytes, offline_text: str) -> None:
        self._transcribing += 1
        creds = self.credentials
        has_key = creds is not None and bool(creds.api_key)
        text, offline, error = "", False, None
        try:
            if has_key:
                try:
                    text = await transcribe(creds, wav)
                except Exception as exc:
                    log.warning("Transcription failed: %s", exc)
                    error = friendly_voice_error(exc)
            if not text and offline_text and (error or not has_key):
                text, offline = offline_text, True
            if source == "wake":
                text = strip_wake_phrase(text)
            if text:
                self._publish({"type": "transcript", "text": text, "source": source, "offline": offline})
                if self.speak_replies and creds and self.voice != SYSTEM_VOICE and is_openai_endpoint(creds.base_url):
                    self.speaker.prewarm(creds.api_key, self.voice)
            elif error:
                self._publish({"type": "error", "message": error})
            else:
                self._publish({"type": "no_speech", "source": source})
        finally:
            self._transcribing -= 1


def _noise_floor(levels: deque[float]) -> float:
    if len(levels) < 5:
        return MIN_SPEECH_RMS / 3
    ordered = sorted(levels)
    return ordered[len(ordered) // 2]


def _mic_error(exc: BaseException) -> str:
    text = str(exc)
    if "model" in text.lower():
        return text
    return (
        "Could not use the microphone. Check that one is connected and that Windows allows desktop apps "
        f"to use it (Settings > Privacy & security > Microphone). Details: {text}"
    )


# ---------------------------------------------------------------------------
# Spoken replies
# ---------------------------------------------------------------------------

SPEECH_RULES = """\
# Role
You are the voice of a PC assistant inside the ASAO app. You do not solve the request yourself.
You get the user's request and the finished written answer, and you say that answer out loud in
a natural, spoken way.

# What to say
- Use only facts from the written answer. Never add, guess or change numbers, names or results.
- Lead with the outcome. Use one to four short sentences, about 60 words at most. For a long
  report, give the two or three most important points and say the details are on screen.
- Say numbers the way people speak them: round sizes and counts ("about 4.2 gigabytes", "around
  thirty files"). Never read paths, file lists, IDs, tables, code or markdown symbols.
- If the answer needs the user to approve or decide something, say so clearly and point them to
  the card on screen.
- If the answer ends with a question for the user, end with that question.
- If the written answer is an error, say briefly what went wrong and what to try.
- Do not greet, do not say your own name, and do not mention "the written answer".

# Language
Reply in the language of the user's request.
"""

REALTIME_INSTRUCTIONS = SPEECH_RULES + """
# Voice
Warm, calm and confident, like a helpful colleague. Natural conversational pace, clear diction.
"""

TEXT_INSTRUCTIONS = SPEECH_RULES + """
# Output
Plain text only, ready to be read by a text-to-speech voice. No lists, no markdown, no emoji.
"""


def speech_input(question: str, answer: str) -> str:
    answer = answer.strip()
    if len(answer) > MAX_ANSWER_CHARS:
        answer = answer[:MAX_ANSWER_CHARS] + "\n[answer shortened]"
    asked = question.strip() or "(no request text)"
    return f"User's request:\n{asked}\n\nWritten answer:\n{answer}\n\nSay the spoken version now."


def plain_speech(answer: str, limit: int = 420) -> str:
    """Last-resort spoken text: the answer without markdown, cut to a few sentences."""
    text = re.sub(r"```.*?```", " ", answer, flags=re.DOTALL)
    lines = []
    for line in text.splitlines():
        line = line.strip()
        # Headings, tables and rules are layout, not something to say.
        if not line or line.startswith(("|", "#")) or set(line) <= set("-=*_ "):
            continue
        line = re.sub(r"^[-*+]\s+|^\d+[.)]\s+", "", line)
        line = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", line)
        line = re.sub(r"`([^`]*)`", r"\1", line)
        line = re.sub(r"[A-Za-z]:\\\S*", "a folder", line)
        line = re.sub(r"[*_~>]", "", line).strip()
        if line:
            lines.append(line if re.search(r"[.!?:;]$", line) else line + ".")
    text = re.sub(r"\s+", " ", " ".join(lines)).strip()
    if len(text) <= limit:
        return text
    cut = text[:limit]
    end = max(cut.rfind(". "), cut.rfind("? "), cut.rfind("! "))
    return (cut[: end + 1] if end > 80 else cut.rsplit(" ", 1)[0] + "…") + " The details are on screen."


class RealtimeError(Exception):
    pass


async def _recv_until(ws: Any, wanted: str, timeout: float) -> dict[str, Any]:
    async def inner() -> dict[str, Any]:
        while True:
            event = json.loads(await ws.recv())
            if event.get("type") == wanted:
                return event
            if event.get("type") == "error":
                raise RealtimeError(event.get("error", {}).get("message", "Realtime error"))

    return await asyncio.wait_for(inner(), timeout)


async def _open_realtime(api_key: str, voice: str) -> Any:
    from websockets.asyncio.client import connect

    ws = await connect(
        REALTIME_URL,
        additional_headers={"Authorization": f"Bearer {api_key}"},
        max_size=None,
        open_timeout=10,
    )
    try:
        await _recv_until(ws, "session.created", 10)
        session: dict[str, Any] = {
            "type": "realtime",
            "model": REALTIME_MODEL,
            "output_modalities": ["audio"],
            "instructions": REALTIME_INSTRUCTIONS,
            "audio": {"output": {"format": {"type": "audio/pcm", "rate": REALTIME_SAMPLE_RATE}, "voice": voice}},
            "reasoning": {"effort": "minimal"},
        }
        await ws.send(json.dumps({"type": "session.update", "session": session}))
        try:
            await _recv_until(ws, "session.updated", 10)
        except RealtimeError:
            # An older snapshot may not accept the reasoning setting; keep the rest.
            session.pop("reasoning", None)
            await ws.send(json.dumps({"type": "session.update", "session": session}))
            await _recv_until(ws, "session.updated", 10)
        return ws
    except BaseException:
        await ws.close()
        raise


class RealtimeSpeaker:
    """Speaks replies with a Realtime voice model. Keeps one session warm after a voice request."""

    def __init__(self) -> None:
        self._warm: tuple[str, str, float, asyncio.Task[Any]] | None = None

    def prewarm(self, api_key: str, voice: str) -> None:
        warm = self._warm
        if warm and warm[0] == api_key and warm[1] == voice and time.monotonic() - warm[2] < WARM_SESSION_SECONDS:
            task = warm[3]
            if not task.done() or (not task.cancelled() and task.exception() is None):
                return
        self._drop()
        task = asyncio.create_task(_open_realtime(api_key, voice))
        # Mark failures as retrieved; speak() opens a new session instead.
        task.add_done_callback(lambda t: t.cancelled() or t.exception())
        self._warm = (api_key, voice, time.monotonic(), task)

    def _drop(self) -> None:
        warm, self._warm = self._warm, None
        if warm is None:
            return
        task = warm[3]

        async def close() -> None:
            try:
                ws = await task
                await ws.close()
            except BaseException:
                pass

        if task.done() or not task.cancel():
            asyncio.create_task(close())

    async def _take(self, api_key: str, voice: str) -> Any:
        warm, self._warm = self._warm, None
        if warm and warm[0] == api_key and warm[1] == voice and time.monotonic() - warm[2] < WARM_SESSION_SECONDS:
            try:
                return await warm[3]
            except Exception:
                pass
        elif warm:
            self._warm = warm
            self._drop()
        return await _open_realtime(api_key, voice)

    async def speak(self, api_key: str, voice: str, question: str, answer: str) -> AsyncIterator[dict[str, Any]]:
        from websockets.exceptions import ConnectionClosed

        item = {
            "type": "conversation.item.create",
            "item": {
                "type": "message",
                "role": "user",
                "content": [{"type": "input_text", "text": speech_input(question, answer)}],
            },
        }
        ws = await self._take(api_key, voice)
        try:
            try:
                await ws.send(json.dumps(item))
            except ConnectionClosed:  # the warm session timed out
                ws = await _open_realtime(api_key, voice)
                await ws.send(json.dumps(item))
            await ws.send(json.dumps({"type": "response.create"}))
            while True:
                event = json.loads(await asyncio.wait_for(ws.recv(), 30))
                kind = event.get("type")
                if kind in ("response.output_audio.delta", "response.audio.delta"):
                    yield {"type": "audio", "data": event["delta"]}
                elif kind in ("response.output_audio_transcript.delta", "response.audio_transcript.delta"):
                    yield {"type": "text", "delta": event["delta"]}
                elif kind == "response.done":
                    response = event.get("response", {})
                    if response.get("status") == "failed":
                        detail = (response.get("status_details") or {}).get("error") or {}
                        raise RealtimeError(detail.get("message", "The voice model could not answer."))
                    return
                elif kind == "error":
                    raise RealtimeError(event.get("error", {}).get("message", "Realtime error"))
        finally:
            await ws.close()

    async def close(self) -> None:
        self._drop()


async def speak_text(creds: Credentials, model: str, question: str, answer: str) -> AsyncIterator[str]:
    """The spoken version written by the chat model, for the Windows voice."""
    client = _client(creds, timeout=30)
    stream = await client.chat.completions.create(
        model=model,
        messages=[
            {"role": "system", "content": TEXT_INSTRUCTIONS},
            {"role": "user", "content": speech_input(question, answer)},
        ],
        stream=True,
        max_tokens=300,
        temperature=0.4,
    )
    async for part in stream:
        if part.choices and part.choices[0].delta and part.choices[0].delta.content:
            yield part.choices[0].delta.content


async def spoken_reply(
    engine: VoiceEngine, creds: Credentials, model: str, voice: str, question: str, answer: str
) -> AsyncIterator[dict[str, Any]]:
    """Events for one spoken reply: mode, then audio or text deltas, then end."""
    voice = clean_voice(voice)
    if voice != SYSTEM_VOICE and creds.api_key and is_openai_endpoint(creds.base_url):
        started = False
        try:
            async for event in engine.speaker.speak(creds.api_key, voice, question, answer):
                if not started:
                    started = True
                    yield {"type": "mode", "mode": "audio", "sampleRate": REALTIME_SAMPLE_RATE}
                yield event
            if started:
                yield {"type": "end"}
                return
        except Exception as exc:
            log.warning("Realtime voice failed: %s", exc)
            if started:
                yield {"type": "error", "message": f"The voice stopped: {exc}"}
                yield {"type": "end"}
                return

    yield {"type": "mode", "mode": "text"}
    wrote = False
    if creds.api_key:
        try:
            async for delta in speak_text(creds, model, question, answer):
                wrote = True
                yield {"type": "text", "delta": delta}
        except Exception as exc:
            log.warning("Spoken text failed: %s", exc)
    if not wrote:
        yield {"type": "text", "delta": plain_speech(answer)}
    yield {"type": "end"}


engine = VoiceEngine()
