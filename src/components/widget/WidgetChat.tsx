import React, { useEffect, useMemo, useRef, useState } from "react";
import { ArrowUp, Maximize2, Plus, Settings2, Square } from "lucide-react";
import { ActivityFeed } from "../nyra/ActivityFeed";
import { Markdown } from "../nyra/Markdown";
import { NyraSettingsDialog } from "../nyra/NyraSettingsDialog";
import { CalMascot } from "../nyra/CalMascot";
import { MicButton, VoiceStatusBar } from "../nyra/VoiceControls";
import { useNyraStore } from "../../stores/nyra-store";
import { openMainWindow } from "../../services/widget";
import { loadNyraSettings } from "../../services/nyra";
import type { NyraMessage } from "../../types/nyra";

const suggestions = ["Which settings should I use here?", "Explain what is on my screen"];

/**
 * Compact Cal chat for the desktop widget. The widget window has its own copy of the chat
 * store; conversations live in the Cal service, so they also appear in the main app.
 */
export const WidgetChat: React.FC = () => {
  const s = useNyraStore();
  const [draft, setDraft] = useState("");
  const [showSettings, setShowSettings] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);
  const stickToBottom = useRef(true);

  useEffect(() => {
    void s.init();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const busy = s.live !== null;
  const liveHere = s.liveMessage && (s.live?.conversationId ?? null) === s.activeId ? s.liveMessage : null;
  const shown: NyraMessage[] = useMemo(() => (liveHere ? [...s.messages, liveHere] : s.messages), [s.messages, liveHere]);

  useEffect(() => {
    const el = scrollRef.current;
    if (el && stickToBottom.current) el.scrollTop = el.scrollHeight;
  }, [shown]);

  const send = (text = draft) => {
    const content = text.trim();
    if (!content || busy) return;
    // The key may have been added in the main window after the widget started.
    if (!loadNyraSettings().apiKey) {
      setDraft(content);
      setShowSettings(true);
      return;
    }
    setDraft("");
    stickToBottom.current = true;
    void s.send(content);
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send();
    }
  };

  const iconButton =
    "w-6 h-6 rounded flex items-center justify-center text-lunar-text-sec hover:text-lunar-white hover:bg-lunar-hover transition-colors cursor-pointer";

  return (
    <div className="flex-1 min-h-0 rounded-lg bg-lunar-surface/55 backdrop-blur-sm border border-lunar-border/80 flex flex-col overflow-hidden">
      <div className="flex items-center justify-between px-3 pt-2 pb-1.5 shrink-0 border-b border-lunar-border/60">
        <div className="flex items-center gap-1.5 min-w-0">
          <span className="text-[10px] uppercase tracking-[0.14em] text-lunar-muted font-medium">Ask Cal</span>
          <StatusDot service={s.service} bridge={s.bridge} onRetry={() => void s.checkHealth().then(s.refreshConversations)} />
        </div>
        <div className="flex items-center gap-0.5">
          <button type="button" onClick={() => s.newChat()} disabled={busy} className={`${iconButton} disabled:opacity-40`} title="New chat">
            <Plus className="w-3.5 h-3.5" />
          </button>
          <button type="button" onClick={() => setShowSettings(true)} className={iconButton} title="Cal settings">
            <Settings2 className="w-3.5 h-3.5" />
          </button>
          <button type="button" onClick={() => void openMainWindow("assistant")} className={iconButton} title="Open the full chat in ASAO">
            <Maximize2 className="w-3 h-3" />
          </button>
        </div>
      </div>

      {/* Chat text is selectable so answers and paths can be copied; buttons stay unselectable. */}
      <div
        ref={scrollRef}
        onScroll={(e) => {
          const el = e.currentTarget;
          stickToBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 60;
        }}
        className="flex-1 min-h-0 overflow-y-auto px-3 py-2.5 select-text [&_*]:select-text [&_button]:select-none [&_button_*]:select-none"
      >
        {shown.length === 0 && !s.loadingConversation ? (
          <div className="min-h-full flex flex-col items-center justify-center text-center gap-2 py-2">
            <CalMascot className="w-10" />
            <p className="text-xs text-lunar-text">How can I help with your PC?</p>
            {s.service === "offline" ? (
              <p className="text-[11px] text-lunar-warning">Cal's agent service is not running.</p>
            ) : !s.settings.apiKey ? (
              <button type="button" onClick={() => setShowSettings(true)} className="text-[11px] text-lunar-accent hover:underline cursor-pointer">
                Add an API key to start
              </button>
            ) : (
              <div className="flex flex-wrap justify-center gap-1.5 mt-1">
                {suggestions.map((text) => (
                  <button
                    key={text}
                    type="button"
                    onClick={() => send(text)}
                    className="rounded-full border border-lunar-border bg-lunar-bg/40 hover:bg-lunar-hover px-2.5 py-1 text-[11px] text-lunar-text-sec hover:text-lunar-white transition-colors cursor-pointer"
                  >
                    {text}
                  </button>
                ))}
              </div>
            )}
            {s.error && <p className="text-[11px] text-lunar-critical">{s.error}</p>}
          </div>
        ) : (
          <div className="space-y-3">
            {s.loadingConversation && <p className="text-[11px] text-lunar-muted">Loading conversation…</p>}
            {shown.map((m) => (
              <WidgetMessage key={m.id} message={m} live={m === liveHere} onConfirm={(a, c, ok) => void s.confirm(a, c, ok)} />
            ))}
            {s.error && <p className="text-[11px] text-lunar-critical">{s.error}</p>}
          </div>
        )}
      </div>

      <div className="p-2 pt-0 shrink-0">
        <VoiceStatusBar />
        <div className="flex items-end rounded-xl border border-lunar-border bg-lunar-bg/50 focus-within:border-lunar-accent transition-colors">
          <textarea
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={onKeyDown}
            placeholder={busy ? "Cal is working…" : "Ask Cal anything"}
            rows={1}
            aria-label="Message Cal"
            className="flex-1 min-w-0 resize-none field-sizing-content max-h-24 bg-transparent px-3 py-2 text-xs leading-5 text-lunar-text placeholder:text-lunar-muted outline-none select-text"
          />
          <div className="p-1.5 shrink-0 flex items-center gap-1">
            <MicButton size="sm" busy={busy} />
            {busy ? (
              <button
                type="button"
                onClick={() => void s.stop()}
                className="w-6 h-6 rounded-md flex items-center justify-center bg-lunar-hover text-lunar-white hover:bg-lunar-border cursor-pointer"
                aria-label="Stop"
                title="Stop"
              >
                <Square className="w-3 h-3 fill-current" />
              </button>
            ) : (
              <button
                type="button"
                onClick={() => send()}
                disabled={!draft.trim()}
                className="w-6 h-6 rounded-md flex items-center justify-center bg-lunar-white text-lunar-bg hover:opacity-85 disabled:bg-lunar-hover disabled:text-lunar-muted transition-colors cursor-pointer disabled:cursor-default"
                aria-label="Send message"
              >
                <ArrowUp className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </div>
      </div>

      {showSettings && (
        <NyraSettingsDialog settings={s.settings} onSave={s.updateSettings} onClose={() => setShowSettings(false)} />
      )}
    </div>
  );
};

const StatusDot: React.FC<{ service: string; bridge: boolean; onRetry: () => void }> = ({ service, bridge, onRetry }) => {
  const ok = service === "online" && bridge;
  const title =
    service === "offline"
      ? "Cal's agent service is offline. Click to check again."
      : service === "unknown"
        ? "Connecting…"
        : bridge
          ? "Cal is connected"
          : "ASAO bridge unavailable. Click to check again.";
  return (
    <button type="button" onClick={onRetry} title={title} aria-label={title} className="p-1 cursor-pointer">
      <span
        className={`block w-1.5 h-1.5 rounded-full ${ok ? "bg-lunar-healthy" : service === "unknown" ? "bg-lunar-muted" : "bg-lunar-warning"}`}
      />
    </button>
  );
};

const WidgetMessage: React.FC<{
  message: NyraMessage;
  live: boolean;
  onConfirm: (activityId: string, confirmationId: string, approved: boolean) => void;
}> = ({ message, live, onConfirm }) => {
  if (message.role === "user") {
    return (
      <div className="flex justify-end">
        <div className="max-w-[88%] rounded-xl rounded-br-sm bg-lunar-accent-subtle px-3 py-1.5 text-xs leading-5 text-lunar-text whitespace-pre-wrap break-words">
          {message.content}
        </div>
      </div>
    );
  }
  const status = message.run?.status;
  return (
    <div className="space-y-2 text-xs">
      {message.run && <ActivityFeed run={message.run} live={live} onConfirm={onConfirm} />}
      {message.content && <Markdown text={message.content} compact />}
      {live && message.content && <span className="inline-block w-1 h-3 bg-lunar-accent/70 animate-pulse align-middle" />}
      {status === "cancelled" && <p className="text-[11px] text-lunar-muted">Stopped.</p>}
      {message.error && <p className="text-[11px] text-lunar-critical">{message.error}</p>}
    </div>
  );
};
