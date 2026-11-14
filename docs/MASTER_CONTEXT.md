# ASAO and Cal: Master Project Context

This is the single reference for the ASAO project. You can hand it to any AI model, coding agent or new developer as complete project context. It was written from the current source code (branch `UI`, commit `71b5563`, November 2026). When this file and an older document disagree, trust this file, then the code.

**The central idea:** ASAO is a Windows PC manager, and **Cal**, its AI agent, is the main product. ASAO's pages, scanners and safety rules are the instruments Cal plays. The app opens on Cal's chat by default, and Cal is the first item in the sidebar.

> **Naming note.** Cal used to be called **Nyra**. The UI says "Cal", but most code identifiers, files and storage keys still say `nyra` (`NyraChat.tsx`, `nyra-store.ts`, `nyra_tool`, `nyra.db`, `nyra-bridge.json`, `X-Nyra-Client`). Treat "Nyra" and "Cal" as the same thing. Do not rename identifiers unless asked.

---

## Contents

1. [Product summary](#1-product-summary)
2. [Cal's objective and operating principles](#2-cals-objective-and-operating-principles)
3. [System architecture](#3-system-architecture)
4. [Cal in depth](#4-cal-in-depth)
5. [Cal tool reference](#5-cal-tool-reference)
6. [Cal safety model](#6-cal-safety-model)
7. [What users can ask Cal (use cases)](#7-what-users-can-ask-cal-use-cases)
8. [Cal's limits and known gaps](#8-cals-limits-and-known-gaps)
9. [How to extend Cal](#9-how-to-extend-cal)
10. [The rest of the application](#10-the-rest-of-the-application)
11. [Backend reference (Rust)](#11-backend-reference-rust)
12. [Frontend reference (React)](#12-frontend-reference-react)
13. [Data and file locations](#13-data-and-file-locations)
14. [Development setup, run and build](#14-development-setup-run-and-build)
15. [Codebase map](#15-codebase-map)
16. [Known issues and unfinished work](#16-known-issues-and-unfinished-work)
17. [Glossary](#17-glossary)
18. [Other documents and how much to trust them](#18-other-documents-and-how-much-to-trust-them)

---

## 1. Product summary

**ASAO** stands for *Autonomous System Administrator and Optimizer*. It is a Windows 10/11 desktop app that:

- monitors CPU, RAM, GPU, disk, network, battery and temperatures live;
- explains which processes, startup programs, files and apps slow the PC down or waste space;
- cleans and optimises the PC: disables startup items, removes leftovers of uninstalled apps, uninstalls unused apps, removes bloatware and applies Windows tweaks, empties temp folders and the Recycle Bin;
- records its changes in an audit log, with undo where possible;
- lets the user do all of this by talking to **Cal**, an AI system administrator that uses the same scanners and actions as the app, and asks the user to approve every change.

| Item | Value |
| --- | --- |
| Platform | Windows only (most collectors are `#[cfg(target_os = "windows")]`) |
| Shell | Tauri v2 (Rust backend + WebView2 frontend) |
| Frontend | React 19, TypeScript, Tailwind v4, Zustand, Vite, lucide-react icons |
| Backend | Rust 2021, `windows` crate 0.58, `rusqlite` (bundled), `tiny_http`, `blake3`, `rayon` |
| Agent service | Python 3.12, FastAPI, Uvicorn, LangGraph 1.x, LangChain OpenAI, aiosqlite, httpx |
| LLM | Any OpenAI-compatible endpoint, user's own API key, default model `gpt-4o-mini` |
| App identifier | `com.asao.app` (data in `%APPDATA%\com.asao.app`) |
| Version | 0.1.0 |
| Privileges | Release builds always run as administrator (`requireAdministrator` manifest) |

---

## 2. Cal's objective and operating principles

### 2.1 Objective

Cal lets an everyday Windows user look after their PC by asking in plain language. The user should not need to know what a Run key, a service, a process ID or AppData is. Cal's job is to:

1. **Inspect**: find out what is actually happening on this PC using real tools, never guesses.
2. **Analyse and explain**: say what the findings mean for the user ("this uses a lot of memory, which can make your PC feel slow"), whether something is safe, and what would change if they act.
3. **Optimise and clean**: when the user asks, end background processes, disable startup items, delete files, clean temp files and caches, remove leftovers, and start app uninstalls.
4. **Keep the user in control**: every change is shown on a confirmation card listing every item, and nothing happens until the user approves it.

Cal's system prompt opens with: *"You are Cal, the AI system administrator built into ASAO, a Windows system manager. You inspect, analyse, optimise and clean the user's PC on their behalf through real tools."* The chat's empty state says: *"Cal inspects, cleans and optimises this PC. You approve every change."*

### 2.2 Operating principles (enforced by prompts and code)

| Principle | How it is enforced |
| --- | --- |
| Real data only | Every fact comes from a tool that calls the Rust backend. The prompt forbids inventing paths, sizes, processes or outcomes. |
| Act only when asked | The prompt allows changes only when the user asked for them, explicitly or with words like "clean", "delete", "remove", "kill", "disable", "free up". "Check", "analyse" and "find" mean report only. |
| Investigate first, act once | Cal gathers facts, then calls the destructive tool once with the final list. It does not also ask "shall I proceed?" in chat, because the confirmation card already does that. |
| Ask when unclear | If the intent is ambiguous (which folder? does "old" mean a year?), Cal asks one short clarifying question. |
| User approves every change | Every `change` or `destructive` tool shows a confirmation card and waits up to 15 minutes. A decline or timeout counts as "no". The model is told not to retry. |
| Reversible by default | Deletions go to the Recycle Bin unless the user asks for permanent deletion. Startup changes are reversible toggles. |
| Hard limits in code | Python and Rust both refuse Windows-critical processes. Rust refuses protected paths whatever the model asks for. |
| Honesty | Report failures and partial results plainly. Never claim an action the tools did not confirm. Say when tools can't do something (for example, they match file names, not file contents). |
| Plain language | Answers are written for non-technical users: short sentences, terms explained once, no tool names or PIDs unless needed, warm and calm tone. |
| Audited | Cal's changes are written to ASAO's audit log by the Rust side (see section 6, item 8). Launching an app's own uninstaller is the exception: it is not logged. |

### 2.3 Answer format Cal is told to use

- Open with a one or two sentence summary.
- Then short sections, when they apply: **What I found**, **What I did**, **What needs your decision**, **What I suggest next**.
- Short bullets, tables for lists (at most 15 rows plus a total), bold only key numbers and names, units on every size and count.
- End with one clear next step or a simple question.
- Small questions get short, conversational answers.

---

## 3. System architecture

### 3.1 The three processes

```
┌───────────────────────────── ASAO desktop app (Tauri, Rust) ─────────────────────────────┐
│                                                                                          │
│  WebView: main window (React)          WebView: widget window (React, ?window=widget)    │
│   ├─ Cal chat page (default route) ──────────── HTTP + SSE ───────────────┐              │
│   ├─ Dashboard, Processes, Startup, Storage, Debloat, Audit log, Settings  │              │
│   └─ talks to Rust via Tauri invoke/listen                                 │              │
│                                                                            │              │
│  Rust core: collectors, analyzers, scanners, commands, SQLite, tray        │              │
│   └─ Cal tool bridge: tiny_http on 127.0.0.1:8766+ (token-protected) ◄─┐   │              │
└────────────────────────────────────────────────────────────────────────┼───┼──────────────┘
                                                                         │   │
                                     POST /tool/<op> + X-Asao-Token      │   ▼
┌──────────────────────── Cal agent service (Python, dev only today) ────┴──────────────────┐
│  FastAPI on 127.0.0.1:18743  ──  LangGraph orchestrator + 4 specialists  ──  34 tools     │
│  nyra.db: conversations + LangGraph checkpoints                                           │
└──────────────────────────────────────────────┬────────────────────────────────────────────┘
                                               │ HTTPS (user's API key)
                                               ▼
                                OpenAI or any OpenAI-compatible endpoint
```

1. **Rust app (`src-tauri`)** does all system inspection, scoring and changes. It serves the two webview windows and starts the **Cal tool bridge**.
2. **React frontend (`src`)** renders the main window and the companion widget from one Vite bundle.
3. **Python agent service (`src-python/chatbot`)** runs Cal. It never touches the system directly. Every system operation is an HTTP call to the Rust bridge.

### 3.2 How one Cal turn flows

```
User types in NyraChat.tsx
  → nyra-store.send() → POST http://127.0.0.1:18743/chat/stream  {api_key, model, base_url, conversation_id, message}
     (header X-Nyra-Client: asao)
  → main.py saves the user message, creates a RunContext, starts execute() as a background task,
    and returns a Server-Sent Events stream
  → graph.run_turn(): orchestrator LLM (streaming) decides which tools / specialists to call
  → each tool: nyra_tool wrapper adds an activity node → tool calls Call.bridge("<op>")
     → POST http://127.0.0.1:<port>/tool/<op>  (X-Asao-Token, X-Asao-Operation=<activity id>)
     → Rust bridge.rs dispatch() → command module → Win32 / PowerShell / scanners
     → long Rust ops emit AGENT_TOOL_PROGRESS Tauri events, which the chat attaches to the activity
  → destructive tool: Call.confirm() → activity status "waiting" + confirmation card
     → user clicks → POST /chat/{run_id}/confirm → tool continues or returns "declined"
  → final answer streams as `token` events; `done` carries the saved assistant message
  → message + activity trace saved to nyra.db; model state checkpointed per conversation
```

### 3.3 Rust backend layers

| Layer | Where | Role |
| --- | --- | --- |
| Collectors | `src-tauri/src/collector/` | Raw Win32 data: CPU, memory, GPU, network, battery, thermal, processes, foreground window, drives |
| Analyzers | `analyzer/`, `startup/`, `bloat/`, `residual/`, `apps/` | Scoring, classification, safety rules, recommendations |
| Commands | `commands/` | `#[tauri::command]` handlers, one file per domain; `agent.rs` holds agent-only operations |
| Bridge | `bridge.rs` | Local HTTP server that exposes 28 operations to Cal |
| Shared state | `commands/mod.rs` (`AppMonitoringState`) | Process engine, storage engine, cached recommendations, scan results, busy/cancel flags, each behind a `Mutex` or atomic |
| Persistence | `db/` (`asao.db`) and JSON files | Audit log, scan cache, settings, histories, ignore lists, logs |
| Audit | `audit.rs`, `db/audit_log.rs` | Records every change with undo data |

Long operations run on `spawn_blocking` threads, guard themselves with an atomic busy flag, and stream progress as Tauri events.

---

## 4. Cal in depth

All paths in this section are under `src-python/chatbot/` unless stated.

### 4.1 Files

| File | Role |
| --- | --- |
| `main.py` | FastAPI app: chat streaming, confirmations, stop, conversation CRUD, health, error messages |
| `graph.py` | LangGraph orchestrator and specialist graphs, delegation tools, `update_plan`, history trimming |
| `prompts.py` | System prompts: orchestrator, shared rules, four specialists |
| `run_context.py` | Live state of one turn: event queue, activity tree, plan, confirmation futures, cancellation |
| `history.py` | `ConversationStore` (titles, messages, activity traces) in `nyra.db` |
| `bridge.py` | HTTP client for the Rust bridge, reads `nyra-bridge.json` |
| `config.py` | Paths, defaults, limits |
| `formatting.py` | `human_bytes`, dates, `compact_json` (trims results to fit the model) |
| `state.py` | `ChatState` (LangGraph messages state) |
| `tools/base.py` | `nyra_tool` decorator, `Call`, `Result`, `declined`, single-flight cache, `gather_limited` |
| `tools/processes.py` | 5 process and system tools |
| `tools/startup.py` | 5 startup tools |
| `tools/storage.py` | 18 storage, file, temp and deletion tools |
| `tools/apps.py` | 3 unused-app tools |
| `tools/leftovers.py` | 3 leftover tools |
| `tools/__init__.py` | Tool groups: `PROCESS_TOOLS`, `STARTUP_TOOLS`, `STORAGE_TOOLS`, `APP_TOOLS`, `LEFTOVER_TOOLS`, `ALL_TOOLS` |

### 4.2 Agent architecture

**Orchestrator ("Cal").** A LangGraph `StateGraph` with two nodes: `agent` (the LLM) and `tools` (a `ToolNode`). The orchestrator is bound to:
- all 34 system tools,
- 4 delegation tools, one per specialist,
- `update_plan` (hidden from the activity feed; it drives the plan panel).

It is checkpointed per conversation (`thread_id = conversation_id`) with `AsyncSqliteSaver`, and it streams its answer token by token.

**Routing rule from the prompt.**
- Simple requests in one area (a few tool calls): the orchestrator calls the tools itself.
- Broad or multi-area requests ("full system check", "speed up my PC and free space"): call `update_plan`, delegate to several specialists **in one response** so they run in parallel, update the plan as steps finish, then merge the reports.

**Specialists.** Each is a separate, non-checkpointed graph built inside its `delegate_to_*` tool call, so its activities nest under that call in the UI. A specialist gets a focused prompt, a tool subset, the orchestrator's task text, and the user's original request "for intent only". It returns a concise factual report (numbers, exact paths, PIDs, ids, actions and results, open decisions) with no greetings.

| Specialist | Delegation tool | Tools it gets |
| --- | --- | --- |
| Process & Startup agent | `delegate_to_process_startup_agent` | 5 process tools + 5 startup tools |
| Storage Management agent | `delegate_to_storage_agent` | All 18 storage tools |
| Application Management agent | `delegate_to_app_agent` | 3 app tools + `get_file_details`, `get_folder_details` |
| Cleanup agent | `delegate_to_cleanup_agent` | 3 leftover tools + `get_temporary_files`, `clean_temporary_files`, `empty_recycle_bin`, `get_file_details`, `remove_folder`, `remove_file` |

Specialist prompt notes:
- **Process & Startup**: judge necessity from category, publisher, impact, usage and ASAO's recommendation; flag unknown publishers running from Temp or Downloads as worth checking, without calling them malware.
- **Storage**: start drive-wide questions with `get_storage_overview`; for a folder use `get_folder_details` and `search_files`.
- **Applications**: mention that last-use data improves the longer ASAO runs.
- **Cleanup**: prefer high-confidence leftovers and "safe" temp locations; describe "review" items before cleaning them.

**Parallelism.** The model is bound with `parallel_tool_calls=True`, and `ToolNode` runs every tool call in one response concurrently, including several specialists at once. The Rust bridge serves each request on its own thread. Context variables (`current_run`, `current_parent`) are copied into every asyncio task, so parallel and nested calls all report to the right place in the live feed.

**Step limits.** Orchestrator: 20 tool rounds per turn. Specialist: 14. When the limit is reached, the model is called without tools and told to report what it found, what it completed and what is left. LangGraph recursion limits are `2 × rounds + 10` (orchestrator) and `2 × rounds + 8` (specialist).

**History handling (`prepare_messages`).**
- `_repair_tool_calls` adds `{"error": "Stopped before this tool finished."}` results for tool calls that never finished (the user pressed Stop), and drops orphaned tool results, so the next turn is valid model input.
- If the history exceeds **90,000 characters**, the last two user turns are kept in full and older turns are reduced to plain user and assistant text. If it is still too big, the oldest turns are dropped.

**Interim text.** Text the orchestrator streams before calling tools is narration, not the answer. `commit_interim_text` moves it into a "note" activity and emits `text_reset`. For specialists, such text becomes a progress line under the delegation activity.

**Model.** `ChatOpenAI(model, api_key, base_url, max_retries=2, timeout=180)`. Any OpenAI-compatible endpoint works through `base_url`.

### 4.3 Shared rules every agent gets (`prompts._SHARED`)

- Tools act on this PC through ASAO; results are real; never invent anything.
- Batch independent calls in one response; wait only when one call needs another's result.
- Sizes and dates in results are already human readable; reuse paths verbatim.
- On a tool error, say so and try one sensible alternative (different folder, rescan). Do not loop.
- Use `get_user_folders` to resolve "Downloads", "Desktop", "my pictures". Never guess a user name in a path.
- Change rules from section 2.2 (act only when asked, investigate then act once, ask when unclear, prefer Recycle Bin, accept declines, never touch critical processes or system folders).
- **"Anything related to X" requests**: expand X into variants, people, titles, abbreviations and filename forms (the prompt's example expands "Coldplay" into band members, album and song titles); search with `include_folders` and `match_full_path`; drop generic false positives and tell the user what was excluded and why; say that tools match names and paths, not file or image contents.

### 4.4 How a tool is built (`tools/base.py`)

A tool is `async def fn(args: PydanticModel, call: Call) -> Result`, wrapped by:

```python
@nyra_tool(name=..., description=..., args=ArgsModel, label=lambda a: "...",
           risk="read" | "change" | "destructive", kind="tool" | "agent", hidden=False)
```

The wrapper:
- starts an **activity node** with a readable label and the arguments (unless `hidden`);
- gives the function a `Call` with `progress(msg)`, `confirm(...)` and `bridge(op, args)`;
- turns exceptions into `{"error": "..."}` for the model, and marks the activity as error;
- re-raises cancellation so Stop works (`RunCancelled` is a `BaseException`);
- records status, summary and duration on the activity;
- returns `compact_json(result.data)`: `None` values dropped, long arrays trimmed (80, 40, 20, 10, 5, 2 items with "… N more not shown") until the result fits **14,000 characters**.

`Result(data, summary, status)` where `status` is `done`, `denied` or `error`. `declined(what)` returns a standard "The user declined… Do not retry unless the user asks again." result.

`Call.confirm(title, message, items, total_items, confirm_label, danger="medium"|"high")` shows a card and returns `True` only on approval. It returns `False` on decline, timeout (15 min), Stop, or when there is no live chat.

**Caching.** `cached(key, ttl, factory)` is a single-flight cache: parallel callers with the same key share one computation, so sibling tools in one turn do not repeat slow scans. `invalidate(prefix)` clears entries after changes.

| Cache key | TTL | Content |
| --- | --- | --- |
| `startup:items` | 45 s | Startup list |
| `fs:known` | 300 s | User folders |
| `fs:temp` | 60 s | Temp locations |
| `storage:snapshot:<drive>` | 600 s | Drive scan result |
| `apps:result` | 300 s | Unused apps scan |
| `leftovers:result` | 120 s | Leftover scan |

Scans that are already running in the app (for example the user has the Unused apps view open) are waited for by polling the `*.last` operation every 2 s.

### 4.5 HTTP API of the agent service (`main.py`, port 18743)

All endpoints except `/health` require header `X-Nyra-Client: asao`. A custom header forces a CORS preflight, and CORS allows only `http://localhost:1420`, `http://tauri.localhost` and `https://tauri.localhost`.

| Method | Path | Purpose |
| --- | --- | --- |
| GET | `/health` | `{ok, bridge}`: service up, and whether the Rust bridge answers |
| POST | `/chat/stream` | Run one turn; returns an SSE stream. Body: `api_key` (1–300 chars), `model` (default `gpt-4o-mini`), `base_url` (must start with http/https), `conversation_id` (optional, `[A-Za-z0-9_-]{1,64}`), `message` (1–12,000 chars). 409 if that conversation already has a running turn. |
| POST | `/chat/{run_id}/confirm` | Body `{confirmation_id, approved}` |
| POST | `/chat/{run_id}/stop` | Cancel the turn |
| GET | `/conversations` | Saved conversations (max 500), with `running` flag |
| GET | `/conversations/{id}` | One conversation with all messages and traces |
| PATCH | `/conversations/{id}` | Rename (1–120 chars) |
| DELETE | `/conversations/{id}` | Delete transcript and LangGraph state; cancels a running turn |

**SSE events** (`data: {json}` lines, keep-alive comment every 15 s):

| Event | Payload |
| --- | --- |
| `run` | `runId`, `conversationId`, `title`, `userMessage`, `assistantMessageId`, `startedAt` |
| `token` | `text` (answer delta) |
| `text_reset` | Interim text was moved into a note |
| `activity` | `node`: new activity (`id`, `parentId`, `kind` agent/tool/note, `name`, `label`, `status`, `args`, `progress[]`, `startedAt`) |
| `activity_update` | `id`, `patch` (status, summary, error, confirmation card, endedAt, durationMs) |
| `activity_progress` | `id`, `message` (max 40 lines kept per node) |
| `plan` | `items[]`: `{id, title, status: pending/in_progress/done/failed/skipped, owner}` |
| `done` | `message`: the saved assistant message with its `run` transcript |

Activity statuses: `running`, `waiting` (confirmation pending), `done`, `error`, `denied`, `cancelled`.

A turn keeps running and saves its result even if the window stops listening. On error the user sees a friendly message: rejected API key, no quota, rate limit, model not found, no internet, bridge unreachable ("ASAO is not running…"), or "The request needed too many steps".

### 4.6 Conversations and memory (`history.py`)

Both layers live in `%APPDATA%\com.asao.app\nyra.db` (WAL mode):
- **LangGraph checkpoints** (`AsyncSqliteSaver`): the full model state per conversation, including tool calls and results. This is why follow-ups like "delete those" or "the second one" work.
- **Chat store**: tables `nyra_conversations (id, title, created_at, updated_at)` and `nyra_messages (id, conversation_id, seq, role, created_at, payload)`. Each assistant message payload holds the answer, error and the full activity trace and plan, so old chats reopen exactly as they looked. Payloads over 3,000,000 characters have tool args and most progress lines stripped.

The title is the first line of the first message, cut to 60 characters. Chats stay on this PC. Account sign-in and cloud chat sync were removed in commit `71b5563`.

### 4.7 The Rust bridge (`src-tauri/src/bridge.rs`)

- `tiny_http` server bound to **loopback only**, first free port from **8766** (tries 10 ports).
- A new token (64 hex characters, built from hashed time and PID) on every launch. Port, token and PID are written to `%APPDATA%\com.asao.app\nyra-bridge.json`. `bridge.py` re-reads that file when its modification time changes, so restarting ASAO does not require restarting the agent.
- Every request needs `X-Asao-Token` (constant-time comparison). Requests carrying an `Origin` header are refused (403), so browsers and web pages cannot reach it. Bodies are capped at 2 MB. One thread per request.
- `GET /health` and `POST /tool/<op>`. Responses are `{ok: true, data}` or `{ok: false, error}`.
- `X-Asao-Operation: <activity id>` tags progress. `relay()` re-emits `STORAGE_SCAN_PROGRESS` and `RESIDUAL_SCAN_PROGRESS` as `AGENT_TOOL_PROGRESS` (throttled to one per 400 ms); `commands/agent.rs` operations emit `AGENT_TOOL_PROGRESS` directly.
- The Python client uses a 900 s read timeout.

**Bridge operations (28):**

| Area | Operation | Rust implementation |
| --- | --- | --- |
| System | `processes.list` | `process::get_processes` |
| | `system.metrics` | `system::get_system_metrics` + `get_battery_status` |
| | `system.recommendations` | `system::get_categorized_recommendations` |
| | `process.terminate` | `agent::agent_terminate_process(pid, expectedName)` |
| Startup | `startup.list` | `startup::get_startup_items` |
| | `startup.boot` | `startup::get_boot_performance_summary` |
| | `startup.disable` / `startup.enable` | `startup::disable_startup_item` / `enable_startup_item` |
| Storage index | `storage.drives` | `storage::get_storage_drives` |
| | `storage.snapshot` | `storage::get_storage_snapshot(drive)` |
| | `storage.scan` | Full drive scan (MFT or parallel walk), progress relayed |
| | `storage.list_dir` | `storage::read_storage_directory` |
| | `storage.open` | `storage::open_storage_location` (Explorer) |
| Files | `fs.known_folders` | `agent::agent_known_folders` |
| | `fs.details` | `agent::agent_path_details` |
| | `fs.summary` | `agent::agent_folder_summary(path, top)` |
| | `fs.search` | `agent::agent_search_files` |
| | `fs.duplicates` | `agent::agent_find_duplicates` |
| | `fs.temp` | `agent::agent_temp_locations` |
| | `fs.clean_temp` | `agent::agent_clean_temp(locationIds, minAgeHours)` |
| | `fs.empty_recycle_bin` | `agent::agent_empty_recycle_bin` |
| | `fs.delete` | `agent::agent_delete_paths(paths, permanent)` |
| Unused apps | `apps.last` / `apps.scan` / `apps.remove` | `commands/apps.rs` |
| Leftovers | `leftovers.last` / `leftovers.scan` / `leftovers.clean` | `commands/residual.rs` |

### 4.8 Cal in the frontend

| File | Role |
| --- | --- |
| `src/pages/NyraChat.tsx` | Chat page: conversation list, header with connection status and settings, empty state with 4 suggestions, message list, composer (Enter sends, Shift+Enter new line, Stop button while busy), footer "Cal can make mistakes. Check each confirmation before you approve it." |
| `src/stores/nyra-store.ts` | Zustand store: settings, service health (`online`/`offline`/`unknown`) and bridge status, conversations, active conversation, live run, applying stream events, confirm, stop, pending prompts from Ask Cal |
| `src/services/nyra.ts` | HTTP/SSE client for port 18743, settings in `localStorage`, `AGENT_TOOL_PROGRESS` subscription |
| `src/components/nyra/ActivityFeed.tsx` | Live tree of agents, tools and notes, progress lines, plan panel, confirmation cards with a **Cancel** button and the card's confirm label (red when danger is high); afterwards the card shows "You approved this" or "You declined this" |
| `src/components/nyra/Markdown.tsx` | Renders answers (headings, lists, tables, bold, code) |
| `src/components/nyra/ConversationList.tsx` | Saved chats: open, new, rename, delete |
| `src/components/nyra/NyraSettingsDialog.tsx` | API key, model, optional OpenAI-compatible endpoint |
| `src/types/nyra.ts` | TypeScript mirror of the stream and message types |
| `src/components/common/AskNyraButton.tsx` + `src/services/ask-nyra.ts` | "Ask Cal" buttons |
| `src/components/dashboard/NyraCtaCard.tsx` | Dashboard card that opens Cal |

**Empty-state suggestions:** "Run a full system check", "What is slowing my PC down?", "Free up space on C:", "Find duplicate photos in my Pictures folder".

**Header status:** "Connected", "Connecting…", "Agent offline" (service not running, with instructions to start it), or "ASAO bridge unavailable".

**Settings storage:** `localStorage` keys `nyra_openai_api_key`, `nyra_model`, `nyra_base_url`. The key is sent with every chat request to the local service only. This storage is not suitable for shared-device or production builds.

**Ask Cal buttons** appear in the detail panels for processes, startup items, Debloat items, files and folders, unused apps and leftover folders. Each builds a prompt with a plain-language request plus every known field of the item ("Details from ASAO: …"), starts a new conversation and opens the chat. Every such prompt includes: *"Only explain it. Do not change, disable, delete or clean anything on my PC."* If no API key is set, the prompt is placed in the composer and the settings dialog opens. If Cal is busy, it is placed in the composer.

### 4.9 Configuration (`config.py` and environment)

| Setting | Value |
| --- | --- |
| `DEFAULT_MODEL` | `gpt-4o-mini` |
| `ORCHESTRATOR_MAX_ROUNDS` | 20 |
| `SPECIALIST_MAX_ROUNDS` | 14 |
| `MAX_TOOL_RESULT_CHARS` | 14,000 |
| `CONFIRMATION_TIMEOUT_SECONDS` | 900 (15 min) |
| `HISTORY_CHAR_BUDGET` (`graph.py`) | 90,000 |
| `ASAO_APP_DATA_DIR` | Override app data folder |
| `ASAO_BRIDGE_FILE` | Override path of `nyra-bridge.json` |
| `NYRA_DB_FILE` | Override path of `nyra.db` |

### 4.10 Availability

The Python service is started only in development, by `scripts/dev.mjs` (run via `pnpm tauri dev`). Nothing bundles or launches it in a release build, so a release build shows "Agent offline". Shipping Cal in release builds (sidecar, embedded Python or a rewrite) is open work.

---

## 5. Cal tool reference

34 system tools, plus 4 delegation tools and `update_plan`. Risk: **R** = read, **C** = change (confirmed), **D** = destructive (confirmed).

### 5.1 Processes and system (`tools/processes.py`)

| Tool | Risk | Arguments | Returns / behaviour |
| --- | --- | --- | --- |
| `get_processes_list` | R | `sort_by` impact/cpu/memory/disk/network/name (default impact), `limit` (25, max 150), `name_contains`, `category` (windows-core, drivers, gaming, development, productivity, communication, browser, unknown), `background_only`, `group_by_name` | Totals (process count, CPU %, memory %, used/total, system status, attention and high-resource counts) plus rows: pid, name, product, publisher, CPU %, memory, disk/s, network/s, category, status, activity, impact, startsWithWindows, systemCritical. Grouping sums instances of multi-process apps. "impact" sort = `10 × backgroundImpactScore + 2 × CPU% + MB/64`. |
| `get_process` | R | `pid` or `name` | Up to 8 instances: exe path, description, threads, sustained CPU, sustained load seconds, impact score, running minutes, restricted flag, parent, children (20), `canEnd`, `cannotEndReason`; totals across instances |
| `end_background_task` | D | `pids[]`, `name` (all instances), `reason` (required, shown on card) | Refuses critical processes; confirmation lists each process with CPU and memory; danger high if more than 5; ends in parallel; returns ended, failed, refused and approximate memory freed. Unsaved work is lost. |
| `get_system_metrics` | R | none | Status, CPU %, memory % and amount, GPU %, disk/s, network/s, system strain %, background load %, foreground app, process counts, battery (percent, state, health, minutes left, saver) |
| `get_recommendations` | R | `areas[]` process/startup/storage (empty = all) | Up to 10 of ASAO's rule-based recommendations per area, each with pid, startup item id or storage path for follow-up actions |

### 5.2 Startup (`tools/startup.py`)

| Tool | Risk | Arguments | Returns / behaviour |
| --- | --- | --- | --- |
| `get_startup_list` | R | `status` all/enabled/disabled, `recommendation` keep/investigate/disable, `impact` low/medium/high, `name_contains`, `include_services` (false), `refresh`, `limit` (60, max 200) | Totals (total, enabled, high-impact enabled, recommended to disable, services) and rows: id, name, enabled, running, impact, recommendation, classification, usage, publisher, group, source, boot delay, memory, command |
| `get_startup` | R | `id` or `name` | Adds exe path, command line, description, PID, boot CPU ms, boot disk, disable method, consequences, restore method, registry key, service name, task path, `canChange` |
| `disable_Autostart` | C | `id`, `reason` | Confirmation includes consequences and how to undo. Danger high for essential items and services. Refuses locked sources. |
| `enable_Autostart` | C | `id`, `reason` | Re-enables at next sign-in |
| `get_boot_performance` | R | none | Last boot time, uptime hours, startup item count, high-impact count, estimated boot delay, RAM used by startup apps, boot phases, trace status |

Locked startup sources (never changed): `winlogon-shell`, `winlogon-userinit`, `winlogon-notify`, `boot-execute`, `app-init`. One id per call, so disabling 8 items shows 8 cards.

### 5.3 Storage, files and cleanup (`tools/storage.py`)

**Reading (14)**

| Tool | Arguments | Returns / behaviour |
| --- | --- | --- |
| `get_user_folders` | none | Real paths for Desktop, Documents, Downloads, Pictures, Music, Videos, AppData, Temp, OneDrive, Program Files |
| `get_drives_list` | none | Each drive: name, file system, type, total, used, free, used % |
| `get_storage_overview` | `drive` (default system drive), `refresh` | Uses ASAO's drive scan (scans first if none): space by category, insights with reclaimable size and target path, top 12 folders and files |
| `get_folder_contents` | `path`, `sort_by` size/name/modified, `limit` (60, max 300) | Direct children with size, type, category, importance |
| `get_folder_details` | `path` | Recursive: total size, file and folder counts, breakdown by kind and extension, largest files and children, oldest and newest change, files untouched for a year, access-denied count, incomplete flag. Bounded at 2,000,000 entries or 90 s. |
| `get_file_details` | `path` | Size (folders measured), counts, kind, type, category, importance, ASAO's explanation, dates, attributes, `deletable` and `protectedReason` |
| `search_files` | `root`, `name_terms[]` (any match, case-insensitive, ignores spaces `-` `_` `.`), `match_full_path`, `extensions[]`, `kinds[]`, `min_size_mb`, `max_size_mb`, `modified_older_than_days`, `modified_within_days`, `not_accessed_for_days`, `include_folders`, `max_depth`, `sort_by` size/newest/oldest/name/least-accessed, `limit` (200, max 1000) | Matches with totals, items checked, access-denied, incomplete note. Bounded at 3,000,000 entries or 120 s. Matching folders are sized (up to 200,000 entries or 10 s each). Names and paths only, never contents. |
| `get_large_files` | `path` or `drive`, `min_size_mb` (100), `limit` (25) | With a path: a size-sorted search. Without: the drive scan's largest files. |
| `get_large_folders` | `path` or `drive`, `limit` (20) | Largest subfolders of a folder, or the drive scan's largest folders |
| `get_duplicate_files` | `root`, `min_size_kb` (1024), `extensions[]`, `kinds[]`, `max_groups` (30), `confirm_large` | Groups with identical contents: same size and BLAKE3 hash. Files over 64 MB are matched by size plus 64 KB samples of start, middle and end and marked `verified=false` unless `confirm_large=true`. First file in each group is the oldest ("keep"). 240 s deadline. |
| `get_temporary_files` | none | Temp locations with id, size, file count, safety (`safe`/`review`), needsAdmin, description; total and safe-to-clean totals |
| `get_file_categories` | `path` or `drive` | By file kind for a folder, or by storage category for a drive |
| `get_unused_files` | `root`, `not_used_for_days` (365), `min_size_mb` (1), `limit` (50) | Files not opened or changed for N days, oldest first (newer of last-access and last-modified) |
| `open_in_explorer` | `path` | Opens the folder or selects the file in Explorer |

File kinds: `image`, `video`, `audio`, `document`, `archive`, `disk-image`, `executable`, `code`, `temporary`, `font`, `system`, `other`.

**Deleting (4, all destructive and confirmed)**

| Tool | Arguments | Behaviour |
| --- | --- | --- |
| `remove_file` / `remove_folder` | `paths[]` (max 5,000), `permanent` (false), `reason` | Python pre-checks the first 400 paths (16 at a time) with `fs.details`: missing, protected and wrong-type paths are rejected and listed. Card shows up to 60 items with sizes. Danger high if permanent, folders, over 10 GB or over 100 items. Rust re-checks protection for every path. Recycle Bin by default. |
| `clean_temporary_files` | `location_ids[]`, `min_age_hours` (24) | Permanently deletes contents of chosen locations; files in use or changed recently are kept. `recycle-bin` id empties the bin. |
| `empty_recycle_bin` | none | Permanently empties the Recycle Bin (danger high) |

**Temp location ids** (`agent.rs::temp_defs`):

| Id | Location | Safety | Admin |
| --- | --- | --- | --- |
| `user-temp` | `%TEMP%` | safe | no |
| `windows-temp` | `C:\Windows\Temp` | safe | yes |
| `windows-update-cache` | `C:\Windows\SoftwareDistribution\Download` | review | yes |
| `crash-dumps` | `%LOCALAPPDATA%\CrashDumps`, `…\Microsoft\Windows\WER` | safe | no |
| `internet-cache` | `%LOCALAPPDATA%\Microsoft\Windows\INetCache` | safe | no |
| `chrome-cache-<profile>`, `edge-cache-<profile>`, `brave-cache-<profile>` | Each profile's `Cache`, `Code Cache`, `GPUCache` | safe | no |
| `firefox-cache-<profile>` | Each profile's `cache2` | safe | no |
| `developer-caches` | `npm-cache`, `pip\Cache`, `Yarn\Cache` | review | no |
| `recycle-bin` | Recycle Bin | (listed separately) | no |

### 5.4 Unused apps (`tools/apps.py`)

| Tool | Risk | Arguments | Returns / behaviour |
| --- | --- | --- | --- |
| `get_unused_app_list` | R | `rescan`, `name_contains`, `min_days_unused`, `limit` (40, max 200) | Desktop, Store, Steam, Epic and unregistered apps, oldest use first then largest: id, name, publisher, kind, last used (or "no record of use"), days since use, install date, size, removal method, needsAdmin; plus tracking start date, whether Prefetch is readable, apps considered |
| `get_unused_apps_detail` | R | `id` or `name` | Install folder, size (measured if unknown), last-use source, note, what removal does, alternative method |
| `uninstall_app` | D | `id`, `use_alternative` | Danger high. Methods: app's own uninstaller, Windows Installer, Windows Settings (manual), Store removal, program folder to Recycle Bin (unregistered apps), Steam uninstall, Epic launcher. Returns `done`, `launched` (uninstaller window opened; ASAO watches for removal), `declined` (UAC) or `failed`. |

### 5.5 Leftovers of uninstalled apps (`tools/leftovers.py`)

| Tool | Risk | Arguments | Returns / behaviour |
| --- | --- | --- | --- |
| `get_leftovers_list` | R | `rescan`, `min_confidence` high/medium/low (default medium), `app_name`, `limit` (40, max 200) | Groups by app (or unknown kind): app, confidence, removed date, size, folders (path, category, confidence, size or "measuring", needsAdmin, inOneDrive, last change, main reason); totals, empty hidden folders, folders checked, recently-changed folders skipped. Uses ASAO's last scan unless `rescan`. |
| `get_leftover_detail` | R | `path` or `app_name` | All reasons, matched app, score, and what removing it does per category (install-remnant, cache, logs, app-data) |
| `remove_leftovers` | D | `paths[]` (must be in the latest scan), `permanent` | Each folder re-checked before removal; folders in use skipped; UAC for admin folders; Recycle Bin by default. Returns removed count, freed size, items not removed with reasons, admin declined. |

### 5.6 Orchestrator-only tools

| Tool | Purpose |
| --- | --- |
| `delegate_to_process_startup_agent`, `delegate_to_storage_agent`, `delegate_to_app_agent`, `delegate_to_cleanup_agent` | Argument `task`: complete, self-contained instructions (what to do, exact paths and ids, limits, whether the user asked for changes). Returns `{agent, report}`. |
| `update_plan` | Argument `steps[]` `{id, title, status, owner}`; always the full list; drives the plan panel |

---

## 6. Cal safety model

Safety is layered so a wrong model decision cannot cause serious harm.

1. **Prompt rules.** Act only on request, investigate first, ask when unclear, prefer the Recycle Bin, accept declines (section 2.2).
2. **Tool risk levels.** Every `change` and `destructive` tool calls `Call.confirm()` before acting. Read tools never change anything.
3. **Confirmation cards.** Title with count and size, explanation (consequences, how to undo, whether permanent), up to 40–60 listed items plus a total, confirm label ("Move to Recycle Bin", "Delete permanently", "End processes", "Disable", "Remove app"…), danger level. Wait up to 15 minutes; timeout, Stop or no live chat all mean "no". A declined tool returns a message telling the model not to retry.
4. **Danger raised to "high"** for: permanent deletion, deleting folders, more than 10 GB or 100 items, ending more than 5 processes, disabling an essential item or service, emptying the Recycle Bin, uninstalling an app.
5. **Python-side refusals.**
   - Processes: PID ≤ 4, `isSystemCritical`, or names in `NEVER_END`: System, Registry, Secure System, Memory Compression, smss, csrss, wininit, winlogon, services, lsass, lsaiso, svchost, dwm, fontdrvhost, MsMpEng, audiodg, asao.exe.
   - Startup: locked sources (section 5.2).
   - Files: paths with `protectedReason`, missing paths, file/folder type mismatch.
   - Leftovers and temp cleaning: only ids and paths from ASAO's own latest scan.
   - Apps: only apps in ASAO's unused-apps list.
6. **Rust-side refusals (cannot be bypassed by the agent).**
   - `agent_terminate_process`: refuses PID ≤ 4, ASAO's own PID, system-critical processes and the `NEVER_TERMINATE` list; checks `expectedName` so a reused PID is never ended.
   - `protected_reason()` in `commands/agent.rs` refuses: drive roots; anything inside `$Recycle.Bin` or `System Volume Information`; everything under the Windows folder, Program Files (all variants), `ProgramData\Microsoft`, and `Recovery`, `Boot`, `EFI`, `MSOCache` on the system drive; the folders themselves (not their contents) of ProgramData, the user profile, AppData, LocalAppData, LocalLow, Public, OneDrive, TEMP, all known folders and `C:\Users`; user profile folders; root system files (`pagefile.sys`, `hiberfil.sys`, `swapfile.sys`, `bootmgr`…); ASAO's own data folder and the folder ASAO runs from.
   - Leftover cleaning re-runs the full ownership check and an in-use check (Restart Manager) right before deletion.
7. **Bridge security.** Loopback only, random per-launch token, browser requests refused, 2 MB body limit.
8. **Audit trail.** The Rust side records process terminations, file and folder deletions, temp cleaning, Recycle Bin emptying, startup toggles, leftover removals, Store app removals and removal of unregistered app folders in the audit log. Each entry carries undo data where possible (for example, restoring a recycled file) or a note saying it cannot be undone. Launching an app's own uninstaller, Windows Installer, Steam or Epic removal is not logged.
9. **Ask Cal prompts** always say "Only explain it. Do not change… anything."

---

## 7. What users can ask Cal (use cases)

`A ∥ B` means A and B run in parallel.

### 7.1 Single-area requests

| Area | Example request | Typical tool chain |
| --- | --- | --- |
| Performance | "Why is my PC slow right now?" | `get_system_metrics ∥ get_processes_list(sort=impact)` → `get_process` on top offenders → explain, offer to end |
| | "What's eating my CPU / RAM / disk / internet?" | `get_processes_list(sort=…)` |
| | "How much RAM is Chrome using in total?" | `get_process(name=chrome.exe)` or `get_processes_list(group_by_name)` |
| | "Free up RAM before I play" | metrics ∥ background processes by memory → `end_background_task` → metrics again for before/after |
| Security triage | "What is xyz.exe? Is it safe?" | `get_process` → `get_file_details(exe)` ∥ `get_startup_list(name_contains)` |
| | "Is anything suspicious running?" | `get_processes_list(category=unknown)` → `get_process` each → flag unknown publishers in Temp/Downloads (not called malware) → check startup persistence |
| Startup | "Why does my PC boot slowly?" | `get_boot_performance ∥ get_startup_list(enabled, high)` → `get_startup` → recommend or disable |
| | "Disable everything ASAO recommends disabling" | `get_startup_list(recommendation=disable)` → parallel `disable_Autostart` (one card each) |
| | "What happens if I turn off X, and how do I undo it?" | `get_startup` |
| | "Turn Spotify back on at startup" | `get_startup_list(disabled, name)` → `enable_Autostart` |
| Storage analysis | "Why is my C: drive full?" | `get_drives_list ∥ get_storage_overview` → `get_large_folders` → `get_folder_details` |
| | "Find my biggest videos / all ISOs / installers" | `search_files(kinds or extensions, sort=size)` |
| | "What was added this week?" | `search_files(modified_within_days=7, sort=size)` |
| | "Find everything related to Project X" | expand terms → `search_files(name_terms, include_folders, match_full_path)` → explain exclusions |
| | "Do I have duplicate photos?" | `get_user_folders` → `get_duplicate_files(Pictures, kinds=[image])` |
| | "Is it safe to delete this folder?" | `get_file_details` |
| Storage cleanup | "Clean temp files and caches" | `get_temporary_files` → `clean_temporary_files(safe ids)` |
| | "Delete installers in Downloads older than 3 months" | `get_user_folders` → `search_files(exe/msi/zip, older_than=90)` → `remove_file` |
| | "Remove duplicates but keep the originals" | `get_duplicate_files` (re-run with `confirm_large` if unverified) → `remove_file(duplicates)` |
| | Follow-up: "delete the second one" | uses checkpointed history → `remove_file` |
| Apps | "Which apps haven't I used in 6 months?" | `get_unused_app_list(min_days_unused=180)` |
| | "Uninstall the games I don't play" | filter Steam/Epic → `uninstall_app` each |
| | "The uninstaller failed" | `uninstall_app(use_alternative=true)` |
| Leftovers | "Clean up what uninstalled apps left behind" | `get_leftovers_list(min_confidence=high)` → `remove_leftovers` |
| | "Why do you think this folder is a leftover?" | `get_leftover_detail(path)` |

### 7.2 Cross-area requests

| Scenario | How Cal combines tools |
| --- | --- |
| Full system health check | `update_plan` → all 4 specialists in parallel → one combined report |
| "Speed up my PC and free up space" | Plan → Process & Startup ∥ Storage ∥ Cleanup ∥ Apps → act on what the user confirms |
| "Free 20 GB on C:" | Gather sources in parallel (temp, Recycle Bin, leftovers, duplicates, large old files, unused apps) → rank by size and safety → clean safe ones until the target is met → report progress against the target |
| Complete app removal | `uninstall_app` → `get_leftovers_list(rescan=true, app_name)` → `remove_leftovers` ∥ disable leftover autostart ∥ end the process if still running |
| Unused apps that still cost you | unused apps ∥ startup ∥ processes → cross-reference ("you never open X, but it starts at boot and uses 300 MB") |
| "Battery drains fast" | battery health and state ∥ background processes by impact ∥ high-impact startup |
| "Disk is always at 100%" | processes by disk ∥ files changed in the last day by size |
| Gaming or presentation prep | metrics → background processes minus gaming → end → metrics again |
| Developer disk cleanup | `search_files(node_modules, target, .gradle, __pycache__, venv; include_folders; not accessed 90 days)` ∥ developer caches → remove |
| Broken startup entries | `get_startup_list` → `get_file_details` on each exe in parallel → disable entries whose file is missing |
| Before/after report | drives or metrics before → actions → same tools after ("freed 14.2 GB, RAM went from 87% to 61%") |
| Recommendation-driven fixes | `get_recommendations` → each item's pid, startup id or path → matching action tool |

---

## 8. Cal's limits and known gaps

**Cannot do today**
- Read file contents or look inside images (names and paths only).
- Move, copy, rename, compress or organise files; it can only delete.
- List or restore Recycle Bin items (it can only empty it). The Recycle Bin page and the audit log can restore.
- Uninstall an app that is not in the unused list (`find_app` only searches `unused_apps()`; "uninstall Chrome" fails if Chrome was used recently).
- Suspend, restart, launch processes, or change priority or affinity.
- See per-process GPU, temperatures, network connections or ports, or power plans.
- Use Debloat (bloatware and tweaks), the temperature panel, the WPR boot trace, the audit log or undo. These have no bridge operation.
- Run on its own: no monitoring, alerts or scheduled cleanups. It acts only when asked.
- Batch startup changes: one id per call, one card per item.
- Run in a release build (section 4.10).

**Gaps found in the code**
1. `get_user_folders` is missing from the Process & Startup, Applications and Cleanup specialists, though the shared prompt tells every agent to use it.
2. The Cleanup agent can delete but has no `search_files`, so it only deletes paths from temp or leftover tools or from its task text.
3. The Applications agent has no process or startup tools; cross-referencing (use case "unused apps that still cost you") only works when the orchestrator does it.
4. `get_leftovers_list` defaults to ASAO's last scan, so leftovers of an app removed moments ago are missed unless the model passes `rescan=true`. No prompt says to.
5. The API key is stored in `localStorage`.

---

## 9. How to extend Cal

### 9.1 Add a new tool

1. **Rust operation.** Implement the logic in the matching `src-tauri/src/commands/*.rs` file (agent-only logic goes in `commands/agent.rs`). Run blocking work in `spawn_blocking`. For long work, emit `AGENT_TOOL_PROGRESS` with the operation id (see the `Progress` helper in `agent.rs`). Record changes with `crate::audit::record(...)` and include undo data if the change can be reversed. Put any safety guard in Rust, not only in Python.
2. **Bridge route.** Add a `"area.op" => { … }` arm in `dispatch()` in `src-tauri/src/bridge.rs`, with a `#[derive(Deserialize)] #[serde(rename_all = "camelCase")]` args struct.
3. **Python tool.** In the matching `src-python/chatbot/tools/*.py`, declare a Pydantic args model (with `Field` descriptions the model will read) and an `@nyra_tool(...)` function. Set `risk`. For `change`/`destructive`, call `await call.confirm(...)` and return `declined(...)` on False. Call Rust with `await call.bridge("area.op", {...})` (camelCase keys). Return a `Result` with compact, human-readable data (use `human_bytes`, `iso_date`) and a one-line summary. Invalidate caches you affect.
4. **Register.** Add the tool to that module's `TOOLS` list. It is then in `ALL_TOOLS` for the orchestrator. Add it to a specialist's tool list in `graph.py::SPECIALISTS` if that specialist should have it.
5. **Prompts.** Update `prompts.py` only if the tool needs new behavioural rules.
6. **Frontend.** Nothing needed; the activity feed and cards are generic.

### 9.2 Add a specialist

Add a `Specialist(id, name, tool_name, description, prompt, tools)` to `SPECIALISTS` in `graph.py`, a prompt in `prompts.py` ending with `_SPECIALIST_TAIL`, and mention the new `delegate_to_*` tool in `ORCHESTRATOR_PROMPT`.

### 9.3 Conventions

- Tool results are for the model: small, human-readable, `None` fields omitted, exact paths kept verbatim.
- Every system change needs user confirmation in Python and a hard guard in Rust.
- Prefer reversible actions (Recycle Bin, toggles) and say clearly when something cannot be undone.
- Bridge JSON is camelCase; Python args are snake_case.
- Keep the user-facing wording plain, matching the existing card texts.

---

## 10. The rest of the application

These pages are both standalone features and the engines behind Cal's tools. More detail: `FEATURES.md`.

### 10.1 Shell, navigation, theme, tray, settings

- **Navigation.** No router. The active page is `currentRoute` in `process-store.ts`; default `"assistant"` (Cal). Routes: `assistant`, `dashboard`, `processes`, `startup`, `storage`, `debloat`, `audit`, `settings`. The sidebar is icon-only: Cal, Dashboard, Processes, Startup, Storage, Debloat, Audit log, then Settings.
- **Window.** Frameless (`decorations: false`), 1320×840, minimum 1024×680. `Topbar.tsx` draws its own title bar.
- **Cross-window navigation.** Events `asao:navigate` and `asao:navigate-inspect` (route plus optional PID) let the widget and Rust open a page or select a process; `leftovers` opens Storage → Leftovers.
- **Theme.** Dark, Light, System (`services/theme.ts`), saved in `localStorage` and in Rust settings.
- **Tray.** Right-click menu: Show widget, Hide widget, Open Asao, Settings, Quit.
- **Settings page** (`components/widget/WidgetSettings.tsx`): theme, start with Windows (saved but not wired), widget enable, launch widget on startup, opacity 60–100, position (corners or custom), always on top, show recommendations, notifications, leftover minimum age (`residualMinAgeDays`), ignore lists for leftovers and unused apps. Stored in `asao_settings.json`.
- **Companion widget** (`components/widget/`): a 380×480 transparent, always-on-top window showing a GOOD / ELEVATED / ATTENTION condition with a reason, CPU and RAM sparklines, and a rotating recommendation card that deep-links into the main window. Closing it only hides it.

### 10.2 Dashboard

Read-only overview fed by the 1 Hz snapshot stream.
- **CPU, RAM, GPU cards** with difference from the rolling average. CPU from `GetSystemTimes`, RAM from `GlobalMemoryStatusEx`, GPU from the PDH "GPU Engine" 3D counter. Clicking opens Processes sorted or filtered.
- **System health chart**: last 30 one-second samples.
- **Temperatures** (every 4 s): CPU from the "Thermal Zone Information" PDH counter, GPU from `nvidia-smi`; RAM always "unavailable". Nothing is estimated.
- **Storage composition** linked to the Storage page.
- **Battery** (every 5 s): charge, state, real watts from the battery driver (or a `~` estimate from load), time left or to full, health (full-charge vs design capacity).
- **Recommendation carousel** (rotates every 6 s, refreshes every 10 s).
- **Cal card** to open the assistant.

### 10.3 Processes

- ToolHelp32 enumeration with CPU times, working set, I/O counters, publisher and product from PE version info (cached per exe path).
- **Foreground detection**: the focused window's process, its children, same-named siblings (multi-process browsers), or recently focused (15 s). Others are Background or Inactive.
- **Classifier** (`classifier.rs`): 8 categories from name, path and publisher; system-critical processes are protected.
- **Impact score** (0–100): `(1.8 × sustainedCPU + 42 × MB/1200 + 3.5 × diskMB/s) × durationFactor × activityFactor`; duration factor 0.45 / 0.85 / 1.10 / 1.25 as sustained load grows; activity factor 1.0 background, 0.20 foreground, 0.15 inactive; 45+ is High.
- **System strain**: `0.40 × CPU + 0.35 × RAM + 0.10 × GPU + 0.15 × BackgroundLoad`, clamped 1–100; background load = `0.65 × Σ sustained background CPU + 0.35 × background RAM share`.
- Search, category tabs, status, resource and criticality filters, sort by CPU/memory/disk/status, details drawer with a 30-sample chart and Ask Cal.
- **There is no "end task" button in the UI.** Ending processes exists only through Cal.

### 10.4 Startup

- `StartupScanner::scan` (`startup/scanner.rs`) reads, via PowerShell and the registry: Run/RunOnce (HKCU, HKLM, WOW6432Node), Startup folders, automatic services, boot/logon scheduled tasks, Winlogon values, AppInit_DLLs, BootExecute. Entries are matched to live processes.
- Keyword classification: Essential / Optional / User-dependent → Keep / Disable / Investigate, impact Low / Medium / High.
- Boot CPU, disk and delay are **fixed estimates per source type**, refined by live memory. `etw_traced: true` is set on every entry and is not a measurement.
- **Toggling** writes the `StartupApproved` value Task Manager uses (`02` enabled, `03` disabled); services via `Set-Service` (exact previous start type saved for undo); tasks via `Enable/Disable-ScheduledTask`. HKLM, services and tasks may trigger a UAC PowerShell. Winlogon and BootExecute cannot be disabled. Every toggle is audited with a reverse action.
- **WPR boot trace** (`WprController`): status, arm (`wpr -addboot GeneralProfile -filemode`), cancel. The trace file is never parsed.

### 10.5 Recommendations (`analyzer/recommendation_engine.rs`)

Suggestions only; nothing is changed automatically.

| Domain | Rule | Max |
| --- | --- | --- |
| Process | Non-critical, non-core, background/inactive, and ≥ 80 MB RAM or ≥ 2.5% sustained CPU or impact ≥ 18; ranked by `MB + 25 × CPU + 5 × score`; up to 2 fallback heavy processes if fewer than 2 qualify. "Idle N minutes" is really uptime (min 30). | 6 (+2) |
| Startup | Enabled, non-essential, and flagged Disable/Investigate, or Medium/High impact, or ≥ 400 ms delay, or ≥ 50 MB; ranked by impact then delay + memory | 7 |
| Storage | Leftover summary card, up to 3 dormant user files (≥ 10 MB, untouched ≥ 30 days), cache/temp folders ≥ 35 MB | 7 |

`get_categorized_recommendations` returns the three lists and an interleaved list (widget, carousel). Startup and storage lists refresh every 30 s in the background. The **REC button and modal** (`RecommendationsModal.tsx`) appears on Processes, Startup and Storage, with per-card actions (Inspect, Disable startup, Open folder, Review leftovers).

### 10.6 Storage (four views)

**Overview and scan.** Drives via Win32 volume APIs. `perform_drive_scan` first reads the **NTFS Master File Table directly** (`analyzer/mft_scanner.rs`: raw volume, `$MFT` extents in 8 MB chunks, tree rebuilt from parent references); this needs admin and NTFS and takes seconds. Fallback: `analyzer/parallel_walker.rs` with 4–16 worker threads. Files are classified into System, Application, User, Cache, Temporary, Unknown with importance and a plain explanation. Unattributed space on C: is split 68% System / rest Unknown in the chart. Largest folders and files, a live explorer with breadcrumbs and filters, search (current folder, then an index of up to 8,000 notable files, max 250 results), file details with "open in Explorer" and Ask Cal, and up to five insight cards. Results live in memory for the session.

**Leftovers of uninstalled apps** (`src-tauri/src/residual/`). Core rule: flag a folder only if nothing installed owns it; when in doubt, do not flag.
- Scope: depth 1–2 folders in Program Files (both), Roaming, Local, LocalLow, ProgramData; 2–8 worker threads; reparse points skipped. `Engine::evaluate` is used for both the scan and the pre-delete re-check.
- Knowledge of installed software: registry uninstall keys (64-bit, 32-bit, per-user), Store packages, executables referenced by services, tasks, Run keys and Startup shortcuts, ASAO's own app history, Windows Installer event 1034, and UserAssist (ROT13).
- Ownership: name matches an installed app or publisher (exact or edit distance 2), install/uninstaller/icon path relations, Store package match, running or auto-started executable inside.
- Exclusions: Microsoft/Windows, drivers, runtimes, game launchers, ASAO's data, drive roots, ignored items, developer caches whose tool is on PATH, folders with any file changed within the minimum age (default 30 days), folders with over 250,000 entries, folders containing a Microsoft-signed binary.
- Scoring: removed-app match +8 (ASAO history or installer log) or +6 (UserAssist), former install folder +8, exact name +6, fuzzy +3, inside publisher folder +3, directly in a root +2, empty or logs only +2, unchanged for a year +3, generic or short name −6; Program Files starts at 7. ≥ 12 High, ≥ 7 Medium, else Low. High is capped at Medium if no uninstalled app matches.
- Cleaning: only paths from the latest scan; ownership and in-use (Restart Manager) re-checked; `SHFileOperationW` to Recycle Bin unless permanent; dry run is the page default; admin items use an elevated helper (`--asao-residual-clean`) that re-verifies everything itself. "Clean empty folders" for hidden empty AppData folders. Ignore folders or apps (audited, reversible). A quiet background scan runs about 48 s after launch; it never deletes.

**Unused apps** (`src-tauri/src/apps/`, `commands/apps.rs`).
- Usage tracking thread: records running programs every 30 s, saves every 5 min to `app_usage.json` (max 20,000 entries). Last use = newest of UserAssist, ASAO's monitor, and Prefetch (admin only).
- Lists registered, Store, unregistered (from run records), Steam and Epic apps; hides runtimes, drivers, SDKs, updates, most Microsoft components, hardware vendor packages, running apps, PATH tools and ignored apps. Threshold presets (default 90 days).
- Removal methods: own uninstaller (via shell, UAC visible), `msiexec /x`, Windows Settings, `Remove-AppxPackage`, unregistered folder to Recycle Bin (after checks) plus shortcuts, `steam://uninstall/<id>`, Epic library. `watch_for_removal` polls the registry for up to 20 min and records the uninstall so its leftovers score as "uninstalled".

**Recycle Bin.** Totals via `SHQueryRecycleBinW`, items via a Shell.Application script; search, sort, multi-select; permanent delete only of exact `X:\$Recycle.Bin\S-1-…\$R…` paths (also removes the `$I` file). Restore opens Explorer's Recycle Bin.

### 10.7 Debloat (`pages/DebloatPage.tsx`, `src-tauri/src/bloat/`)

Reviews preinstalled and unwanted software, services and Windows settings, then applies the ticked changes with undo. Rule: recommend only what the data positively knows; unknown or needed items cannot be selected.
- **Data**: Win11Debloat (MIT, pinned, in `resources/win11debloat/`: 162 apps, 104 tweaks, 90 `.reg` files) plus ASAO's `resources/bloatware-db.json` (301 entries: services, OEM utilities, updaters, trialware). Compiled into the binary; a user override folder in app data can replace them. Never downloaded.
- **Scan**: installed apps, services, non-Microsoft scheduled tasks, startup entries, device context (manufacturer, antivirus, managed PC, build, games), Windows `StartupInfo` measurements (admin), 30 s background CPU/memory sample. Tabs: Recommended, All apps, Services, Windows tweaks, Recent changes.
- **Impact score** 0–100: startup ≤ 30, background CPU ≤ 25, memory ≤ 20, disk ≤ 15, auto services + frequent tasks ≤ 10; 60+ High, 30+ Medium (`thresholds.rs`).
- **Safety** (`safety.rs`): database rating (Safe, Usually safe, Caution, Not recommended, Protected, Not rated) only tightened by: always-kept list (Store, VC++, .NET, WebView2, drivers, firmware), non-removable packages, services others depend on, active antivirus, running now, used in the last 30 days, OEM tools on managed PCs. Only Safe and Usually safe are selectable.
- **Actions** (`executor.rs`): disable startup (`StartupApproved`), disable tasks, set services to Manual/Disabled and stop (never delete), `Remove-AppxPackage` (optionally provisioned), desktop uninstallers (quiet when possible, registry-verified), tweaks via Win11Debloat `.reg` import with read-back. Windows Update, System and Optional Features tweak categories are not offered.
- **Flow**: plan (`planner.rs`, ordered, flags irreversible items) → confirm dialog → System Restore point (`Checkpoint-Computer`; stops if it fails unless the user opts out) → apply (elevated helper `--asao-bloat-apply` that rescans and re-plans itself) → report (logs, "Restart File Explorer", "Find their leftovers"). Dev builds default to preview (dry run).
- **Undo** (`history.rs`, last 50 batches): startup bytes, tasks, services (start type, delayed start, running state), tweaks (registry values). Store apps: opens the Store page. Desktop apps: point to the restore point.

### 10.8 Audit log (`pages/AuditLogPage.tsx`, `audit.rs`, `db/audit_log.rs`)

Changes made by ASAO or Cal go into the `audit_log` table of `asao.db`: category, title, detail, time, and an `AuditUndo` JSON payload or a note saying why it cannot be reversed. Undo variants: restore a startup item (including exact service start type), undo a Debloat change, restore a file or folder from the Recycle Bin (Shell `undelete` verb, verified), add or remove an ignore-list entry. A Restore button is enabled only for reversible, not-yet-restored entries; restores run on a blocking thread (may show UAC) and write their own entry. Recording is best effort and never blocks the change.

---

## 11. Backend reference (Rust)

### 11.1 Startup sequence (`lib.rs`)

`main.rs` first checks for the elevated helper flags (`--asao-residual-clean`, `--asao-bloat-apply`); if present it runs that job and exits without a window. Otherwise `run()`:
1. starts the Cal bridge;
2. opens `asao.db` (audit log and scan cache; the app still works without it);
3. loads settings;
4. builds the tray;
5. positions the widget and shows it if enabled;
6. starts the 1 Hz telemetry loop;
7. starts leftover background work (app history, one quiet scan after about 48 s);
8. starts the app usage tracker.

### 11.2 Background threads

| Thread | Interval | Job |
| --- | --- | --- |
| Telemetry loop | 1 s | Collect and analyse processes, emit `PROCESS_SNAPSHOT`, `SYSTEM_METRICS`, `system:update`, keep widget topmost |
| Recommendation refresh | 30 s | Startup scan and startup/storage recommendations |
| Leftover background scan | once, ~48 s after launch | Fill the Storage suggestion |
| App usage tracker | 30 s sample, 5 min save | Last-used data |
| Cal bridge | per request | One thread per HTTP request |

Snapshot commands reuse a cached result under 750 ms old.

### 11.3 Tauri events

| Event | Payload / use |
| --- | --- |
| `PROCESS_SNAPSHOT`, `SYSTEM_METRICS` | Process list and system metrics (`process-store.ts`) |
| `system:update` | Widget condition and combined recommendations |
| `STORAGE_SCAN_PROGRESS`, `STORAGE_SCAN_COMPLETE` | Drive scan |
| `RESIDUAL_SCAN_PROGRESS` | Leftover scan |
| `AGENT_TOOL_PROGRESS` | `{operationId, message, processed}` for Cal activities |
| `widget:visibility`, `settings:updated`, `asao:navigate`, `asao:navigate-inspect` | Window and tray coordination |

### 11.4 Tauri commands (registered in `lib.rs`)

- **System and windows**: `get_processes`, `get_system_metrics`, `get_battery_status`, `get_system_temperatures`, `get_full_snapshot`, `get_categorized_recommendations`, `get_widget_update`, `get_widget_visibility`, `get_settings`, `update_settings`, `show_widget`, `hide_widget`, `toggle_widget`, `open_main_window`, `start_monitoring`, `stop_monitoring`, `window_minimize`, `window_toggle_maximize`, `window_close`
- **Startup**: `get_startup_items`, `disable_startup_item`, `enable_startup_item`, `get_boot_performance_summary`, `wpr_get_status`, `wpr_start_boot_trace`, `wpr_cancel_boot_trace`
- **Storage**: `get_storage_drives`, `get_storage_snapshot`, `start_storage_scan`, `cancel_storage_scan`, `read_storage_directory`, `search_storage_items`, `open_storage_location`
- **Leftovers**: `residual_scan`, `residual_cancel_scan`, `residual_get_last_result`, `residual_clean`, `residual_clean_empty`, `residual_get_ignore_list`, `residual_ignore_folder`, `residual_ignore_app`, `residual_unignore_folder`, `residual_unignore_app`, `residual_open_recycle_bin`, `residual_get_info`
- **Unused apps**: `apps_scan`, `apps_get_last`, `apps_remove`, `apps_ignore`, `apps_unignore`
- **Debloat**: `bloat_scan`, `bloat_cancel_scan`, `bloat_get_last_result`, `bloat_get_info`, `bloat_plan`, `bloat_apply`, `bloat_history`, `bloat_undo`, `bloat_restart_explorer`
- **Recycle Bin**: `recycle_bin_list`, `recycle_bin_delete`
- **Scan cache**: `cache_get_latest`, `cache_get_run`, `cache_list_runs`, `cache_clear`
- **Audit**: `audit_list`, `audit_restore`

The agent-only functions in `commands/agent.rs` are reached through the bridge, not through `invoke`.

### 11.5 Database (`asao.db`, `db/migrations.rs`)

Migrations tracked with `PRAGMA user_version`; never edit a shipped migration, append a new one.
- `scan_runs (id, kind, scope, started_at, duration_ms, item_count, payload)`: written after storage, startup, leftover and unused-app scans; currently never read back.
- `audit_log (id, created_at, category, title, detail, undo, undo_note, ref_key, restored_at)`.

---

## 12. Frontend reference (React)

- **Entry**: `main.tsx` → `App.tsx` picks `AsaoWidget` (URL `?window=widget` or window label `widget`) or `AppShell` with the current page.
- **Pages** (`src/pages`): `NyraChat` (Cal), `Dashboard`, `Processes`, `Startup`, `StoragePage`, `DebloatPage`, `AuditLogPage`; Settings is `components/widget/WidgetSettings.tsx`.
- **Stores** (Zustand, `src/stores`): `nyra`, `process` (also navigation), `startup`, `storage`, `residual`, `apps`, `recycle-bin`, `bloat`, `widget`.
- **Services** (`src/services`): one per domain wrapping `invoke`/`listen` (`tauri.ts`, `startup.ts`, `storage.ts`, `residual.ts`, `apps.ts`, `bloat.ts`, `recycle-bin.ts`, `audit.ts`, `recommendation.ts`, `widget.ts`, `theme.ts`), plus `nyra.ts` (HTTP to the agent) and `ask-nyra.ts`.
- **Types** (`src/types`): mirror Rust payloads (camelCase).
- **Styling**: Tailwind v4 with custom `lunar-*` colour tokens in `styles/globals.css`.

---

## 13. Data and file locations

All under `%APPDATA%\com.asao.app\` unless noted.

| File | Owner | Content |
| --- | --- | --- |
| `asao.db` | Rust | Audit log, scan cache |
| `asao_settings.json` | Rust | App and widget settings |
| `nyra-bridge.json` | Rust (written), Python (read) | Bridge port, token, PID |
| `nyra.db` | Python | Cal conversations, messages, LangGraph checkpoints |
| Residual data folder | Rust | `app_history.json`, `ignore_list.json`, `app_usage.json`, `logs/deletions.jsonl`, `logs/dry-run.jsonl`, elevated job files |
| Bloat data folder | Rust | `history.json`, `logs/actions.jsonl`, `logs/dry-run.jsonl`, optional `bloatware-db.json` and `win11debloat/` overrides, job files |
| Browser `localStorage` | Frontend | Theme, Cal API key, model, endpoint |

---

## 14. Development setup, run and build

**Prerequisites:** Windows 10/11, Rust stable, Node.js with pnpm, Python 3.12 (for Cal).

```powershell
pnpm install

# Cal agent dependencies
python -m venv .venv
.venv\Scripts\Activate.ps1
pip install -r src-python\requirements.txt

# Run everything (Tauri runs scripts/dev.mjs: Vite on :1420 + Uvicorn on :18743)
pnpm tauri dev

# Run only the agent service (from src-python)
python -m uvicorn chatbot.main:app --host 127.0.0.1 --port 18743

# Release build (tsc && vite build, then cargo release build)
pnpm tauri build
```

- `scripts/dev.mjs` uses `.venv\Scripts\python.exe` if it exists, otherwise `python`, and sets `PYTHONPATH` to `src-python`.
- ASAO must be running for Cal's tools to work (the bridge lives in the Rust app).
- Add an API key in Cal's settings dialog before chatting.
- Debug builds are not elevated (`cargo` cannot launch a `requireAdministrator` exe, error 740), so MFT scanning, Prefetch and some actions fall back or ask for UAC. Run the terminal as administrator to test elevated paths.
- Rust tests: `cargo test` in `src-tauri` (large suites in `bloat/tests.rs` and `residual/tests.rs`).
- Manual test guides: `docs/bloatware-testing.md`, `docs/residual-cleanup-testing.md`, `docs/unused-apps-testing.md`.

---

## 15. Codebase map

```
Asao/
├── MASTER_CONTEXT.md        This file
├── FEATURES.md              Detailed per-feature reference (current)
├── README.md                Older overview (partly stale, see section 18)
├── docs/
│   ├── cal capabilities.md  Cal tool inventory, use cases and gaps
│   └── *-testing.md         Manual test guides
├── scripts/dev.mjs          Dev launcher: Vite + Cal service
├── src/                     React frontend
│   ├── App.tsx, main.tsx
│   ├── pages/               NyraChat (Cal), Dashboard, Processes, Startup, StoragePage, DebloatPage, AuditLogPage
│   ├── components/
│   │   ├── nyra/            ActivityFeed, ConversationList, Markdown, NyraSettingsDialog
│   │   ├── common/          AskNyraButton, RecommendationsModal
│   │   ├── dashboard/ processes/ startup/ storage/ (leftovers/, unused/, recycle/) bloat/ widget/ layout/
│   ├── stores/  services/  types/  styles/
├── src-python/
│   ├── requirements.txt
│   └── chatbot/             Cal: main, graph, prompts, run_context, history, bridge, config, formatting, state, tools/
└── src-tauri/
    ├── Cargo.toml, tauri.conf.json, build.rs (admin manifest, embeds .reg files)
    ├── resources/           bloatware-db.json, win11debloat/
    └── src/
        ├── main.rs, lib.rs, bridge.rs (Cal bridge), audit.rs
        ├── collector/       cpu, memory, gpu, network, battery, thermal, activity, processes, storage
        ├── analyzer/        classifier, resource_analyzer, process_analyzer, storage_analyzer, mft_scanner, parallel_walker, recommendation_engine
        ├── startup/         scanner (startup sources, toggles, WPR)
        ├── residual/        leftover engine (roots, inventory, evidence, history, ownership, exclusions, scoring, cleaner, elevated, sizer…)
        ├── apps/            unused apps (scan, usage, actions)
        ├── bloat/           Debloat (database, w11d, inventory, scan, impact, safety, planner, executor, regfile, history, elevated)
        ├── commands/        Tauri commands per domain + agent.rs (Cal-only operations)
        ├── db/              connection, migrations, audit_log, scan_cache, telemetry (unused)
        ├── settings/  tray/
        └── ssi/             Unfinished System Strain Index (not compiled)
```

---

## 16. Known issues and unfinished work

| Issue | Detail |
| --- | --- |
| Cal is dev-only | The Python service is not bundled or started in release builds. |
| API key in `localStorage` | Not suitable for shared devices or production. |
| Cal tool gaps | See section 8 (missing `get_user_folders` and `search_files` in some specialists, stale leftover scan after uninstall, uninstall limited to unused apps, no Debloat/undo tools). |
| `ssi/` not built | Nine-factor System Strain Index has four files but no `mod.rs` and is not in `lib.rs`. The app uses the older strain formula. |
| Scan cache write-only | `scan_runs` is written, never read; results do not survive a restart. |
| Start with Windows | Saved but no autostart entry is created. Other inert settings were reported in README (show recommendations, notifications, always-on-top reset); verify before relying on them. |
| Startup figures | Boot delay and CPU are estimates; `etw_traced` is always true; the WPR trace is never parsed. |
| Wording | Process recommendations call uptime "idle time". The Storage fallback "Dormant User File" card claims a year of inactivity without checking. |
| Network | Collected (`collector/network.rs`) and given to Cal, but not shown on the Dashboard. No per-process network counter. |
| Startup scans | Can run twice on page load; REC modals poll every 10 s even while closed. |
| Startup item id cleanup | README reports `clean_item_name` may map generated ids to the wrong `StartupApproved` value name. Not re-verified here. |
| Dead code | `AIInsight.tsx`, `ProcessAttention.tsx`, `SystemStrainPanel.tsx`, `services/process-analysis.ts`, empty `dashboard/chart` and `dashboard/strain` folders, `db/telemetry.rs`. |

---

## 17. Glossary

| Term | Meaning |
| --- | --- |
| **ASAO** | Autonomous System Administrator and Optimizer, this app |
| **Cal** | ASAO's AI agent, formerly called **Nyra** (the old name is still used in code) |
| **Orchestrator** | Cal's top-level LangGraph agent that talks to the user |
| **Specialist** | A sub-agent (Process & Startup, Storage, Applications, Cleanup) started by a `delegate_to_*` tool |
| **Tool** | A `nyra_tool` function the model can call; it reaches the system through the bridge |
| **Bridge** | The Rust loopback HTTP server (`bridge.rs`) that runs Cal's operations |
| **Activity** | A node in the live feed: agent, tool or note |
| **Confirmation card** | The approval prompt a change or destructive tool shows in the chat |
| **Run** | One user turn being processed (`RunContext`) |
| **Leftovers / residual** | Folders left behind by uninstalled apps |
| **Unused apps** | Installed apps not used for a long time |
| **Debloat** | Removal of preinstalled or unwanted software and Windows tweaks |
| **Audit log** | Record of every change with undo data |
| **StartupApproved** | Registry value Windows and Task Manager use to enable/disable startup entries |
| **MFT** | NTFS Master File Table, read directly for fast drive scans |
| **System strain** | ASAO's 1–100 load score combining CPU, RAM, GPU and background load |
| **Impact score** | 0–100 background cost of a process (or of a Debloat item, with a different formula) |
| **REC** | The recommendations button and modal on Processes, Startup and Storage |
| **Widget** | The always-on-top companion window |
| **Win11Debloat** | MIT-licensed third-party dataset ASAO embeds for Debloat |

---

## 18. Other documents and how much to trust them

| Document | Status |
| --- | --- |
| `FEATURES.md` | Current and detailed. Small drift: it places Cal at the bottom of the sidebar; Cal is now the first item and the default page. |
| `docs/cal capabilities.md` | Current description of Cal's tools, use cases and gaps. |
| `docs/*-testing.md` | Current manual test guides for Debloat, Leftovers and Unused apps. |
| `README.md` | Partly stale: describes five dashboard cards, a single-threaded storage walk, an unused SQLite schema, a crashing Settings page (fixed: `Check` is now imported), SHA-256 duplicates (now BLAKE3), and omits Debloat, Audit log, Leftovers, Unused apps, Recycle Bin and thermal sensors. Its setup steps are still correct. |
| `ARCHITECTURE_AND_ENGINE.md`, `ASAO_BTech_Project_Report_NSUT.md` | Design history, not a spec. They describe features and constants (Vertex AI chat, different scoring) that are not in the code. They are not in this working tree. |
