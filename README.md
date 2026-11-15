# ASAO — Autonomous System Administrator and Optimizer

ASAO is a Windows desktop app that watches CPU, RAM, GPU, startup programs, and
disk usage, then surfaces plain-language suggestions about what is slowing the
PC down. It is built as a Tauri v2 app: a native Rust backend does all the
system inspection and scoring, a React 19 frontend renders two windows (the
main dashboard and a small always-on-top companion widget), and an optional
local Python service powers an in-app chat assistant ("Cal").

This document is the map for anyone extending or modifying ASAO. It describes
the real, current behavior of the code — not the aspirational version in
`ARCHITECTURE_AND_ENGINE.md` or `ASAO_BTech_Project_Report_NSUT.md`, which
describe some features (a kill-process command, a parallel storage walk,
Vertex AI chat) that do not exist in this codebase.
Treat those two documents as design history, not a spec.

---

## 1. Project layout

```
ASAO/
├── src-tauri/              Rust backend (Tauri v2)
│   └── src/
│       ├── lib.rs           App bootstrap, window lifecycle, background threads
│       ├── main.rs          Binary entry point
│       ├── collector/       Layer 1 — raw Win32 data collection
│       │   ├── cpu.rs        GetSystemTimes delta CPU sampling
│       │   ├── memory.rs     GlobalMemoryStatusEx RAM sampling
│       │   ├── gpu.rs        PDH GPU engine counter + compositor fallback
│       │   ├── activity.rs   Foreground window + user idle (GetLastInputInfo)
│       │   ├── processes.rs  ToolHelp32 snapshot, per-process I/O, PE metadata
│       │   └── storage.rs    Logical drive enumeration
│       ├── analyzer/        Layer 2/3 — scoring and classification
│       │   ├── classifier.rs          Name/path/publisher → ProcessCategory
│       │   ├── resource_analyzer.rs   Background impact score, status rules
│       │   ├── process_analyzer.rs    Per-tick deltas, system strain formula
│       │   ├── storage_analyzer.rs    Drive walk, category classifier, insights
│       │   └── recommendation_engine.rs  Process/startup/storage suggestions
│       ├── startup/
│       │   └── scanner.rs    Registry/folder/service/task/Winlogon enumeration,
│       │                     StartupApproved toggling, WPR boot trace control
│       ├── commands/         #[tauri::command] IPC handlers (one file per domain)
│       ├── settings/         Persisted JSON settings + widget window geometry
│       ├── tray/             System tray menu
│       └── db/                Unused SQLite schema reference (no sqlite crate wired up)
│
├── src/                     React 19 + TypeScript + Tailwind frontend
│   ├── App.tsx               Picks main shell vs. widget by URL/window label
│   ├── pages/                 Dashboard, Processes, Startup, StoragePage, NyraChat
│   ├── components/            UI split by feature folder (dashboard/, processes/,
│   │                           startup/, storage/, widget/, layout/, common/)
│   ├── stores/                 Zustand stores: process, startup, storage, widget
│   ├── services/                Thin typed wrappers over Tauri invoke/listen
│   └── types/                   Shared TS types mirroring the Rust payloads
│
├── src-python/              Cal agent service (FastAPI + LangGraph)
│   └── chatbot/
│       ├── main.py            API: streamed chat (SSE), confirmations, stop, conversations
│       ├── graph.py           Orchestrator + 4 specialist agents (LangGraph)
│       ├── tools/              34 system tools, all calling the Rust bridge
│       ├── run_context.py      Live activity feed and confirmation cards for one turn
│       ├── history.py          Saved conversations (+ LangGraph SQLite checkpoints)
│       ├── bridge.py           Client for the authenticated Rust tool bridge
│       └── prompts.py          System prompts
│
└── scripts/dev.mjs          Dev-only launcher: starts Vite + the Python API together
```

---

## 2. How the system works end to end

### 2.1 Backend state and threads

All shared backend state lives in one `AppMonitoringState` struct
(`src-tauri/src/commands/mod.rs`), holding the process engine, storage engine,
cached startup/storage recommendations, and settings, each behind a `Mutex`.
Three background threads run for the lifetime of the app:

| Thread | Interval | Responsibility |
| --- | --- | --- |
| Telemetry loop | 1 s | Collect + analyze processes, emit events to both windows, keep the widget topmost |
| Recommendation refresh | 30 s | Re-run the PowerShell startup scan, recompute startup/storage suggestions |
| Cal tool bridge (`bridge.rs`) | on request | Authenticated `POST /tool/<name>` on 127.0.0.1 (port 8766+) for the Cal agent; one thread per request |

Any Tauri command that reads the snapshot (`get_full_snapshot`,
`get_processes`, etc.) reuses the cached result if it is under 750 ms old, so
UI polling never forces extra Win32 calls.

Events emitted from the backend:

| Event | Payload | Consumed by |
| --- | --- | --- |
| `PROCESS_SNAPSHOT`, `SYSTEM_METRICS` | Process list / system metrics | `process-store.ts` |
| `system:update` | Widget condition + combined recommendations | `widget-store.ts` |
| `STORAGE_SCAN_PROGRESS`, `STORAGE_SCAN_COMPLETE` | Scan progress / completion | `storage-store.ts` |
| `widget:visibility`, `settings:updated`, `asao:navigate`, `asao:navigate-inspect` | Window/tray coordination | both windows |

### 2.2 Frontend structure

One Vite bundle serves both the main window and the widget window; `App.tsx`
picks which to render by checking `?window=widget` / the Tauri window label.
There is no router — the active page is a plain string in
`useProcessStore().currentRoute`. State is split across four Zustand stores
(process, startup, storage, widget), each paired with a `services/*.ts` file
that wraps the matching `invoke`/`listen` calls.

---

## 3. Features

### Dashboard
Five metric cards (CPU, RAM, GPU, network, disk) each compared against a
rolling average, plus system health, system strain, and battery panels.
Clicking CPU/RAM cards deep-links into Processes with a matching sort/filter.
GPU usage comes from Windows' "GPU Engine" 3D counters (0% when idle, "N/A" if the
counters are missing). Network is real download plus upload over the physical adapters
(`collector/network.rs`); Windows has no simple per-process network counter, so the
Processes page shows CPU, memory and disk per process only. A process is marked
"Startup" only when it is in the real startup list (Run keys, Startup folders, automatic
services, sign-in tasks) from the startup scan. The battery panel reads Windows directly
(`collector/battery.rs`, `get_battery_status`, polled every 5 s): charge level,
state (charging, on battery, plugged in), the real charge or discharge rate in
watts from the battery driver, time left or time to full, and health
(full-charge vs. design capacity). When the driver reports no rate (usually
while plugged in) or there is no battery, the wattage is an estimate from
current load, shown with a `~`.

Core formulas (`resource_analyzer.rs`, `process_analyzer.rs`):

| Score | Formula |
| --- | --- |
| System strain | `0.40·CPU + 0.35·RAM + 0.10·GPU + 0.15·BackgroundLoad`, clamped 1–100 |
| Background load | `0.65·Σ sustained CPU(bg) + 0.35·(bg RAM share × 100)` |
| Background impact score | `(1.8·CPU + 42·MB/1200 + 3.5·diskMB/s) × durationFactor × activityFactor`, clamped 0–100 |
| Duration factor | 0.45 / 0.85 / 1.10 / 1.25 as sustained load time grows |
| Activity factor | 1.0 background · 0.20 foreground · 0.15 inactive |

### Processes
A filterable/sortable table (category, status, resource level, criticality,
free-text search) backed by an 8-category classifier (`classifier.rs`) that
checks process name, path, and publisher, with hard protection for
system-critical processes. A process counts as "foreground" if it is the
focused window, a child of it, a same-named sibling (covers multi-process
browsers), or was focused within the last 15 seconds. The detail drawer shows
a 30-second resource history built client-side. **There is no way to end a
process from the UI** — the REC modal's only process action is "Inspect".

### Startup
`StartupScanner::scan` shells out to PowerShell to read Registry Run/RunOnce
keys (HKCU/HKLM + WOW6432Node), startup folders, automatic services, boot/logon
scheduled tasks, Winlogon entries, and AppInit/BootExecute, then correlates
each entry with a live process. Classification is keyword-list based
(Essential / Optional / UserDependent → Keep / Disable / Investigate). Boot
CPU/disk/duration numbers are **fixed estimates per source type**, refined by
live memory usage when the item is running — every entry is marked
`etw_traced: true` regardless of whether any real ETW trace was captured.
Toggling writes the same `StartupApproved` binary flag Task Manager uses
(reversible, non-destructive); services use `Set-Service`, tasks use the
`*-ScheduledTask` cmdlets; Winlogon/BootExecute items are blocked from being
disabled. A WPR boot-trace panel can start/stop a real ETW boot trace, but the
resulting trace file is never parsed or read back into the app.

### Storage
Drives are enumerated via Win32 volume APIs. `perform_drive_scan` is a
**single-threaded**, breadth-first walk (not parallel, despite the
architecture doc) seeded from user folders, AppData, Program Files, and
Windows, capped at 95,000 entries and depth 7, skipping WinSxS. Each file is
classified into System / Application / User / Cache / Temporary / Unknown by
path and extension; sizes roll up through parent folders. **On `C:`, bytes the
walk never reached are synthetically split 68% System / 32% Unknown** to fill
out the distribution chart. Results feed the largest-files/folders lists, five
insight types, and an in-memory search index (~10k items). Everything is
read-only — the only action is "open in Explorer" — and results are lost on
restart (nothing is persisted to disk).

### Recommendations (REC buttons)
Each page has a REC button opening a modal scoped to that domain:

| Domain | Qualifying rule (simplified) | Max shown |
| --- | --- | --- |
| Process | Non-core background process ≥80 MB RAM or ≥2.5% CPU or impact score ≥18; falls back to top memory users if fewer than 2 match | 6 (+2 fallback) |
| Startup | Enabled, non-essential, and (flagged Disable/Investigate, or Medium/High impact, or ≥400 ms boot delay, or ≥50 MB) | 7 |
| Storage | User files ≥10 MB idle ≥30 days; AppData/installer items with no matching installed app; caches ≥35 MB | 7 |

The widget interleaves all three lists. Before any manual storage scan,
storage suggestions come from a quick probe of user folders and AppData
rather than a full index.

### Widget, tray, and settings
A frameless, transparent, always-on-top window shows a GOOD / ELEVATED /
ATTENTION condition (a **separate** scale from the dashboard's
healthy/warning/critical status — the two are not the same thresholds), CPU
and RAM sparklines, and a rotating recommendation card that deep-links back
into the main window. Position/opacity persist to a settings JSON file under
the app data directory; closing the widget only hides it. The tray menu can
show/hide the widget, open the main window, open Settings, or quit. The
Settings page covers theme, start-with-Windows, widget enable/opacity/position,
launch-on-startup, always-on-top, show-recommendations, and notifications.

### Cal agent
Cal is a LangGraph agent in `src-python/chatbot` that manages the PC through
natural language.

- **Agents.** An orchestrator handles simple requests with tools directly. For
  broad requests it publishes a plan (`update_plan`) and delegates to four
  specialists exposed as tools: Process & Startup, Storage, Application, and
  Cleanup. Each specialist is its own LangGraph loop with a focused prompt and
  tool subset.
- **Parallelism.** `ToolNode` runs every tool call from one model response
  concurrently (tools and specialists alike). The Rust bridge serves each
  request on its own thread.
- **Tools.** Processes (list, inspect, end), startup (list, inspect,
  `disable_Autostart` / `enable_Autostart`, boot performance), storage (drives,
  overview, folder contents and details, search by name terms / kind /
  extension / size / date, file details, large files and folders, duplicates
  by SHA-256, temporary files and cleaning, Recycle Bin, file categories,
  unused files, remove file or folder, open in Explorer), unused apps (list,
  detail, uninstall), and leftovers (list, detail, remove). Rust
  implementations are in `src-tauri/src/commands/agent.rs` and the existing
  command modules. Routing is in `src-tauri/src/bridge.rs`.
- **Safety.** Every destructive tool shows a confirmation card in the chat and
  waits for the user. Rust refuses protected targets regardless:
  - Windows, Program Files, drive roots, profile roots, and ASAO's own data
  - Windows-critical processes

  Deletion goes to the Recycle Bin unless the user asks for permanent deletion.
- **Live feed.** `POST /chat/stream` is a Server-Sent Events stream of tokens,
  activities (agents, tools, notes), progress lines, plan updates and
  confirmations. Long Rust operations also emit `AGENT_TOOL_PROGRESS` Tauri
  events, keyed by activity id.
- **History.** Model state, including tool calls, is checkpointed per
  conversation with `AsyncSqliteSaver`. The chat transcript, including each
  turn's activity trace, is saved alongside it. Both live in
  `%APPDATA%\com.asao.app\nyra.db`.

The Python service only runs in `pnpm tauri dev` (via `scripts/dev.mjs`). It is
not started in production builds.

---

## 4. Known issues to check before building on this code

1. **Settings page currently crashes.** `src/components/widget/WidgetSettings.tsx`
   references the `Check` icon without importing it, and a theme is always
   selected, so the component throws on render. This also fails `tsc` and
   therefore `pnpm build` (which runs `tsc && vite build`):
   ```
   WidgetSettings.tsx(138,22): error TS2304: Cannot find name 'Check'.
   ```
2. **Disabling a registry/startup-folder item can target the wrong entry.**
   The frontend sends the generated item ID (e.g. `reg-run-user-discord`); the
   backend's `clean_item_name` strips the first two hyphen-separated segments
   and lowercases the rest, so the value actually written to
   `StartupApproved` may not match the real registry value name. The UI flips
   the toggle optimistically, so this can look like it worked until the next
   refresh.
3. **"Idle 30+ minutes" process recommendations don't track real idle time.**
   The displayed idle minutes come from process uptime (floored at 30), not
   from when the process last had focus.
4. **Four settings are inert:** `startWithWindows` is saved but never wired to
   an actual autostart entry; `showRecommendations` is ignored by the widget;
   `notifications` never requests browser notification permission;
   `alwaysOnTop` is forced back to `true` on every settings load.
5. **Startup scans run twice on page load** (`getStartupItems` +
   `getBootPerformanceSummary` each trigger a full PowerShell scan), and every
   open REC modal polls `get_categorized_recommendations` every 10 seconds
   even while closed.
6. **The Cal agent service is dev-only.** Nothing starts the Python service
   in a release build yet.
7. **Dead code:** `AIInsight.tsx`, `ProcessAttention.tsx`,
   `services/process-analysis.ts`, and the SQLite schema in `db/mod.rs` are
   never imported/used (no `sqlite` crate is even in `Cargo.toml`).
8. **`ARCHITECTURE_AND_ENGINE.md` and `ASAO_BTech_Project_Report_NSUT.md` are
   aspirational**, not descriptive — several features and thresholds they
   describe (kill-process command, parallel storage walk,
   Vertex AI integration, different scoring constants) are not in this code.

---

## 5. Getting started

### Prerequisites
- Rust toolchain (stable) + `cargo`
- Node.js + `pnpm`
- Python 3.12 (only needed for the Cal chat feature)
- Windows 10/11 — ASAO is Windows-only; most collectors are gated on
  `#[cfg(target_os = "windows")]` and no-op elsewhere

### Install dependencies
```powershell
pnpm install
```

### Optional: enable the Cal chat backend (development only)
```powershell
python -m venv .venv
.venv\Scripts\Activate.ps1
pip install -r src-python\requirements.txt
```
`scripts/dev.mjs` uses `.venv\Scripts\python.exe` if that virtual environment
exists, otherwise it falls back to `python` on `PATH`. At launch the Rust app
starts the tool bridge on the first free port from `127.0.0.1:8766`. It writes
the port and a random per-launch token to `%APPDATA%\com.asao.app\nyra-bridge.json`.
The Python service reads that file, so ASAO must be running for Cal's tools
to work. Add an OpenAI API key (and optionally a model or an OpenAI-compatible
endpoint) from Cal's settings
button — it is stored in frontend `localStorage` and sent to the local Python
API with every chat request. **Do not reuse this storage approach on a
shared-device or production build.**

### Run in development
```powershell
pnpm tauri dev
```
This runs `node scripts/dev.mjs`, which starts Vite and (if the venv/deps are
present) the Cal FastAPI service side by side.

### Build a release binary
```powershell
pnpm tauri build
```
Note that `pnpm build` (and therefore `tauri build`, which runs
`beforeBuildCommand: pnpm build`) currently fails at the `tsc` step — see
Known Issue #1 above — until `WidgetSettings.tsx` is fixed.

---

## 6. Where to look for specific changes

- **New process heuristic or threshold** → `src-tauri/src/analyzer/resource_analyzer.rs` (scoring) and `classifier.rs` (categorization)
- **New recommendation rule** → `src-tauri/src/analyzer/recommendation_engine.rs`
- **New startup source or safer toggling** → `src-tauri/src/startup/scanner.rs` and `src-tauri/src/commands/startup.rs`
- **Storage classification or scan limits** → `src-tauri/src/analyzer/storage_analyzer.rs`
- **New Tauri command** → add to the relevant `src-tauri/src/commands/*.rs` file, then register it in the `tauri::generate_handler![]` list in `lib.rs`
- **New frontend page/section** → add under `src/pages/` or `src/components/<feature>/`, wire state through a `src/stores/*.ts` store and a `src/services/*.ts` wrapper
- **Widget behavior** → `src/components/widget/`, `src/stores/widget-store.ts`, and the geometry/topmost logic in `src-tauri/src/settings/mod.rs`
# ASAO — Autonomous System Administrator and Optimizer

[![Windows](https://img.shields.io/badge/Platform-Windows%2010%20%7C%2011-0078D6?logo=windows&logoColor=white)](https://microsoft.com/windows)
[![Tauri](https://img.shields.io/badge/Tauri-v2.0-FFC131?logo=tauri&logoColor=black)](https://tauri.app/)
[![Rust](https://img.shields.io/badge/Backend-Rust%201.80%2B-DEA584?logo=rust&logoColor=black)](https://www.rust-lang.org/)
[![React](https://img.shields.io/badge/Frontend-React%2019%20%7C%20TypeScript-61DAFB?logo=react&logoColor=black)](https://react.dev/)
[![Tailwind CSS](https://img.shields.io/badge/Styling-Tailwind%20CSS%20v4-38B2AC?logo=tailwind-css&logoColor=white)](https://tailwindcss.com/)
[![Zustand](https://img.shields.io/badge/State-Zustand%205-443E39)](https://zustand.docs.pmnd.rs/)
[![FastAPI](https://img.shields.io/badge/AI%20Agent-FastAPI%20%7C%20LangGraph-009688?logo=fastapi&logoColor=white)](https://fastapi.tiangolo.com/)
[![License](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

> **An Explainable, Agentic AI-Driven Operating System Diagnostic and Performance Optimization Framework for Windows**  
> *Developed as a B.Tech Capstone Project at Netaji Subhas University of Technology (NSUT), New Delhi.*

---

## Table of Contents

1. [Executive Summary & Motivation](#1-executive-summary--motivation)
2. [High-Level System Architecture](#2-high-level-system-architecture)
3. [Mathematical Formulations & Scoring Models](#3-mathematical-formulations--scoring-models)
4. [In-Depth Feature Breakdown](#4-in-depth-feature-breakdown)
   - [4.1 Real-Time Dashboard & Telemetry](#41-real-time-dashboard--telemetry)
   - [4.2 Process Inspection & Family Tracking](#42-process-inspection--family-tracking)
   - [4.3 Startup Applications & Boot Optimization](#43-startup-applications--boot-optimization)
   - [4.4 High-Performance Storage Engine](#44-high-performance-storage-engine)
   - [4.5 Residual Cleanup (Leftovers Detection)](#45-residual-cleanup-leftovers-detection)
   - [4.6 Unused Applications Manager](#46-unused-applications-manager)
   - [4.7 Cross-Domain Recommendation Engine (`REC`)](#47-cross-domain-recommendation-engine-rec)
   - [4.8 Desktop Companion Widget & System Tray](#48-desktop-companion-widget--system-tray)
   - [4.9 Nyra — In-App Agentic AI Assistant](#49-nyra--in-app-agentic-ai-assistant)
   - [4.10 Settings & Preference Management](#410-settings--preference-management)
5. [UI Architecture & Lunar Design System](#5-ui-architecture--lunar-design-system)
6. [Codebase Layout & Directory Structure](#6-codebase-layout--directory-structure)
7. [Tauri IPC Commands & Event Pipeline](#7-tauri-ipc-commands--event-pipeline)
8. [Getting Started & Development Guide](#8-getting-started--development-guide)
9. [Verification & Automated Test Suite](#9-verification--automated-test-suite)
10. [Academic & Engineering Credits](#10-academic--engineering-credits)

---

## 1. Executive Summary & Motivation

Modern PC operating systems frequently experience performance degradation ("system rot") caused by accumulated background services, uncoordinated autostart programs, unindexed disk bloat, and orphaned registry/file artifacts left behind after uninstalls. Existing system utilities typically suffer from major limitations:

1. **Opaque Black-Box "Boost" Buttons**: Proprietary cleaners often execute aggressive, non-transparent actions (e.g., terminating essential system runtimes or pruning valid registry entries) without explaining the underlying cause.
2. **Cognitive Overload**: Native tools like Windows Task Manager present thousands of raw metrics (PIDs, handles, private working sets, kernel thread counts) without contextual meaning or plain-language diagnosis.
3. **Orphaned Footprints**: When applications are uninstalled through default Windows uninstallation mechanisms, gigabytes of caches, configuration databases, and logging directories persist in `%APPDATA%`, `%LOCALAPPDATA%`, and `ProgramData` indefinitely.

**ASAO (Autonomous System Administrator and Optimizer)** solves these challenges through:
- **Native Efficiency**: A multi-threaded, low-overhead Rust engine (`src-tauri`) running kernel sampling at 1 Hz with sub-1% CPU consumption.
- **Explainable Optimization**: Plain-English rationale for every flagged item, showing exact impact calculations, sustained durations, and activity states.
- **Non-Destructive Safety**: Safe toggles via native Windows `StartupApproved` binary registry keys and Recycle Bin staging for file cleanup.
- **Continuous Ambient Awareness**: An ultra-lightweight, frameless, transparent desktop companion widget displaying live system conditions and auto-scrolling recommendations.
- **Local Agentic AI**: An integrated assistant ("Nyra") powered by LangGraph and local Win32 tool bridges, allowing users to query system state in natural language without data leakage.

---

## 2. High-Level System Architecture

ASAO is built as a **dual-window Tauri v2 desktop application** pairing a **native Rust backend** (`src-tauri`) with a **React 19 + TypeScript + Tailwind CSS v4 frontend** (`src`), alongside an optional **local Python FastAPI/LangGraph service** (`src-python`):

```mermaid
flowchart TD
    subgraph Win32["Windows OS Kernel & Subsystem APIs"]
        K1["Process & Thread Telemetry\n(GetSystemTimes, GetProcessTimes, ToolHelp32, GetProcessIoCounters)"]
        K2["User Activity & Foreground Tracking\n(GetForegroundWindow, GetWindowThreadProcessId, GetLastInputInfo)"]
        K3["Autostart Registry & SCM\n(HKCU/HKLM Run, Startup Folders, Services, Task Scheduler, WPR/ETW)"]
        K4["Low-Level Filesystem & Volumes\n(Raw NTFS Master File Table \\\\.\\X:, Volume Win32 APIs, Recycle Bin)"]
        K5["Application Lifecycle & Evidence\n(UserAssist, Windows Prefetch, MSI Database, Uninstall Registry)"]
        K6["Battery & Power Management\n(GetSystemPowerStatus, Win32 Power Device Driver IOCTLs)"]
    end

    subgraph RustBackend["Native Rust Backend (src-tauri)"]
        direction TB
        L1["Layer 1: Telemetry Collectors\n(cpu, memory, gpu, processes, activity, storage, battery)"]
        L2["Layer 2: Inference & Analysis Engines\n(process_analyzer, classifier, storage_analyzer, residual, apps)"]
        L3["Layer 3: Multi-Domain Recommendation Engine\n(recommendation_engine.rs)"]
        State["Shared AppMonitoringState\n(Arc<Mutex<...>> State Machine)"]
        HTTP["Local HTTP Tool Bridge\n(tiny_http server on 127.0.0.1:8766)"]
        Tray["Native Windows System Tray\n(System tray menu & background daemon)"]
    end

    subgraph Frontend["React 19 Frontend (src)"]
        direction TB
        MainWin["Main Dashboard Window (main)\n- Dashboard & Battery Monitor\n- Live Process Manager & Drawer\n- Startup Applications & Boot Tracing\n- Storage (Overview, Leftovers, Unused Apps)\n- Nyra AI Assistant\n- Settings & Preferences"]
        WidgetWin["Companion Overlay Widget (widget)\n- Frameless Transparent Window\n- Dynamic Condition (GOOD / ELEVATED / ATTENTION)\n- CPU & RAM Mini Sparklines\n- Auto-Scrolling Contextual REC Carousel"]
        Stores["Zustand State Stores\n(process, startup, storage, residual, apps, widget)"]
    end

    subgraph PythonAgent["AI Chatbot Backend (src-python)"]
        FastAPI["FastAPI Local Server (Port 8000)"]
        LangGraph["LangGraph State Machine (StateGraph)"]
        GPT["OpenAI gpt-4o-mini Agent"]
        Tool["get_info Tool Handler"]
    end

    K1 & K2 & K3 & K4 & K5 & K6 --> L1
    L1 --> L2
    L2 --> L3
    L3 --> State
    State -- "Tauri IPC Events (1 Hz Broadcast)\nPROCESS_SNAPSHOT, SYSTEM_METRICS, system:update" --> Stores
    Stores --> MainWin & WidgetWin
    State <--> HTTP
    HTTP <--> Tool
    Tool <--> LangGraph <--> GPT
    FastAPI <--> LangGraph
    MainWin -- "HTTP POST /chat" --> FastAPI
    Tray <--> State
```

### Background Threads & Concurrency Model

All shared state is centralized inside `AppMonitoringState` (`src-tauri/src/commands/mod.rs`), coordinating background execution without locking the user interface:

| Worker Thread | Polling Cadence | Primary Responsibilities |
| :--- | :---: | :--- |
| **Telemetry Worker Loop** | 1000 ms (1 Hz) | Samples Win32 CPU, memory, GPU, and process tables. Computes rolling deltas, updates foreground families, recalculates System Strain, and broadcasts `PROCESS_SNAPSHOT`, `SYSTEM_METRICS`, and `system:update` to all open windows. Re-enforces widget topmost Z-order. |
| **Recommendation Engine Refresh** | 30 s | Executes PowerShell autostart scans, maps live PIDs, computes boot impact rankings, refreshes storage leftovers metrics, and caches domain recommendations. |
| **Residual Inventory Background Worker** | On Startup & Idle | Silently snapshots installed applications from Windows Registry and Store packages into historical inventory (`inventory.json`), priming leftover detection without slowing application launch. |
| **Unused Apps Tracker** | Every 30 s | Correlates running processes against installed application manifests, updating the persistent execution frequency database (`app_usage.json`). |
| **Nyra Local Tool Bridge** | On-Demand HTTP | Serves real-time system metrics and process diagnostics to the local AI agent via `http://127.0.0.1:8766/get_info`. |

---

## 3. Mathematical Formulations & Scoring Models

ASAO eliminates guesswork by utilizing deterministic mathematical formulations across all resource domains.

### 3.1 Kernel CPU Sampling & Per-Process Utilization

System-wide CPU utilization is measured using 100-nanosecond kernel ticks from `GetSystemTimes`:

$$\text{CPU}_{\text{sys}} = \left(1.0 - \frac{\Delta \text{IdleTicks}}{\Delta \text{KernelTicks} + \Delta \text{UserTicks}}\right) \times 100$$

For individual processes, CPU load is computed by comparing the process's kernel and user tick deltas against the total system tick delta:

$$\text{CPU}_{\text{pid}} = \left(\frac{\Delta \text{ProcKernelTicks} + \Delta \text{ProcUserTicks}}{\Delta \text{SysTotalTicks}}\right) \times 100$$

A 6-sample rolling window filters out transient 1-second execution spikes, producing a stable metric: **`sustained_cpu_percent`**.

---

### 3.2 System Strain Formula

System Strain represents overall hardware pressure, balancing raw hardware utilization with the penalty created by non-foreground background tasks:

$$\text{Strain} = 0.40 \cdot \text{CPU}_{\text{sys}} + 0.35 \cdot \text{RAM}_{\text{sys}} + 0.10 \cdot \text{GPU}_{\text{est}} + 0.15 \cdot \text{BackgroundLoad}$$

*Clamped strictly to $[1.0, 100.0]$.*

Where **`BackgroundLoad`** measures the proportion of resources stolen from the active user context:

$$\text{BackgroundLoad} = 0.65 \cdot \sum_{p \in \text{Background}} \text{sustained\_cpu}_p + 0.35 \cdot \left(\frac{\text{RAM}_{\text{bg\_total}}}{\text{RAM}_{\text{sys\_total}}} \times 100\right)$$

---

### 3.3 Background Impact Score (BIS)

To determine whether a specific background process warrants user attention or diagnostic flagging, ASAO calculates a normalized Background Impact Score ($0 - 100$):

$$\text{BIS} = \left(1.8 \cdot \text{CPU}_{\text{sustained}} + 42 \cdot \frac{\text{RAM}_{\text{MB}}}{1200} + 3.5 \cdot \text{DiskMB/s}\right) \times D_{\text{factor}} \times A_{\text{factor}}$$

#### Multipliers:
- **Duration Factor ($D_{\text{factor}}$)**: Scales based on how long the process has continuously exerted resource strain:
  $$D_{\text{factor}} = \begin{cases} 
  0.45 & \text{if sustained duration } < 60\text{ s} \\
  0.85 & \text{if } 60\text{ s} \le \text{sustained duration } < 300\text{ s} \\
  1.10 & \text{if } 300\text{ s} \le \text{sustained duration } < 900\text{ s} \\
  1.25 & \text{if sustained duration } \ge 900\text{ s}
  \end{cases}$$
- **Activity Factor ($A_{\text{factor}}$)**:
  $$A_{\text{factor}} = \begin{cases}
  1.00 & \text{if Background} \\
  0.20 & \text{if Foreground (Active Focused App or Family Member)} \\
  0.15 & \text{if Inactive (Zero IO & Thread Sleep)}
  \end{cases}$$

---

### 3.4 Desktop Widget System Condition States

The companion widget continuously classifies overall machine state into three distinct operational conditions:

| Condition State | Color Token | Trigger Criteria |
| :---: | :---: | :--- |
| **`ATTENTION`** | Crimson (`#E5484D`) | $\text{Strain} \ge 78.0\%$ **OR** $\text{BackgroundLoad} \ge 35.0\%$ **OR** $\text{FlaggedAttentionProcesses} \ge 5$ |
| **`ELEVATED`** | Amber (`#EAB308`) | $\text{Strain} \ge 52.0\%$ **OR** $\text{BackgroundLoad} \ge 18.0\%$ **OR** $\text{FlaggedAttentionProcesses} \ge 2$ |
| **`GOOD`** | Emerald (`#2EB872`) | Resource consumption remains within nominal operational tolerances. |

---

## 4. In-Depth Feature Breakdown

```
+----------------------------------------------------------------------------------------------------+
|                                         ASAO APPLICATION SHELL                                     |
+-------------------+--------------------------------------------------------------------------------+
|  [DASHBOARD]      |  Metric Cards: CPU, RAM, GPU, Disk, Network | System Health Gauge & Strain     |
|  [PROCESSES]      |  Live 1Hz Process Table | Classification Tabs | Detail Drawer & Sparklines      |
|  [STARTUP]        |  Autostart Registry/Services/Tasks | Impact Score | Non-destructive Toggling     |
|  [STORAGE]        |  Overview (MFT/Walk) | Leftovers (Residual Files) | Unused Apps Catalog           |
|  [NYRA AI]        |  In-App Conversational Assistant | Local Win32 Tool Bridge                        |
|  [SETTINGS]       |  Lunar Theme (Dark/Light/System) | Widget Geometry & Opacity | Ignore Lists       |
+-------------------+--------------------------------------------------------------------------------+
```

### 4.1 Real-Time Dashboard & Telemetry

The Dashboard acts as the primary cockpit for real-time Windows diagnostics:
- **5 High-Frequency Metric Cards**:
  - **CPU**: System utilization compared dynamically against a 60-second rolling average baseline.
  - **Memory (RAM)**: Physical allocation (in GB and percentage) with page file pressure indicators.
  - **GPU**: Direct Windows Performance Data Helper (PDH) engine counters with automatic fallback to compositor and browser graphics load estimation.
  - **Disk I/O**: Live aggregate read/write throughput (MB/s).
  - **Network**: Aggregate outbound and inbound interface bandwidth.
- **Deep-Linking**: Clicking on CPU or Memory cards automatically transitions the view to the **Processes** page with relevant sorting and category filters pre-applied.
- **System Health & Strain Decomposition**: Visual radial gauge summarizing system stability and a breakdown bar separating foreground demands from background load.
- **Advanced Battery & Power Monitor**:
  - Direct Win32 Power API integration (`collector/battery.rs`).
  - Real-time charge and discharge rates in **Watts (W)** queried directly from the hardware battery driver.
  - Estimated time to full charge or remaining battery depletion duration.
  - Battery degradation index (Full Charge Capacity vs. Factory Design Capacity).

---

### 4.2 Process Inspection & Family Tracking

The Process Manager provides full visibility into Windows execution without Task Manager's ambiguity:
- **Continuous 1 Hz Sampling**: Tracks PIDs, threads, handles, resident working sets, and read/write I/O transfer rates.
- **8-Category Heuristic Classification Engine** (`classifier.rs`):
  Categorizes executables based on binary paths, process names, and PE digital signatures:
  1. `SYSTEM` (Windows Kernel, `svchost.exe`, `csrss.exe`, `lsass.exe`)
  2. `BROWSERS` (Chrome, Edge, Firefox, Brave, Arc)
  3. `DEVELOPMENT` (VS Code, Rust Analyzer, Git, Node, Python, Docker)
  4. `GAMING` (Steam, Discord, Epic Games, Riot Client, Game Executables)
  5. `COMMUNICATION` (Slack, Teams, Zoom, Telegram)
  6. `MEDIA` (Spotify, VLC, Premiere, OBS Studio)
  7. `OFFICE` (Word, Excel, PowerPoint, Acrobat Reader)
  8. `BACKGROUND_UTILITIES` (Cloud sync agents, updater daemons, hardware assistants)
- **Hardened System Protection**: Critical system processes are strictly whitelisted and visually flagged with an immutable badge to prevent inadvertent disruption.
- **Foreground Family Awareness**: Identifies the focused window PID via `GetForegroundWindow`. Automatically groups child worker threads and sibling processes sharing the same executable name (e.g., Chrome sandboxed renderers, multi-process IDE helpers) into an active **Foreground Family**, ensuring active workflows are never penalized as background hogs.
- **Interactive Process Drawer**: Slide-over panel displaying publisher details, file system path, command line arguments, and a client-side 30-sample historical memory and CPU chart.

---

### 4.3 Startup Applications & Boot Optimization

ASAO inspects the deep autostart mechanisms of Windows to eliminate boot lag:
- **Comprehensive 6-Source Discovery**:
  1. `HKCU` & `HKLM` Registry Run and RunOnce keys (including 32-bit `WOW6432Node` mappings).
  2. User and System Shell Startup folders (`%APPDATA%\...\Startup` and `%ProgramData%\...\Startup`).
  3. Non-Microsoft Windows Services set to `SERVICE_AUTO_START` or Delayed-Auto.
  4. Windows Task Scheduler triggers (`BootTrigger` and `LogonTrigger`).
  5. Winlogon policies (`Shell`, `Userinit`) and Explorer run policies.
  6. Active `AppInit_DLLs` and `BootExecute` subsystems.
- **Live Process Correlation**: Cross-references autostart entries with running processes to display live working set memory and active PIDs.
- **Boot Impact Classification**:
  - **`High`**: Boot delay $\ge 2000$ ms, CPU time $\ge 1000$ ms, or memory $\ge 300$ MB.
  - **`Medium`**: Boot delay $\ge 750$ ms or memory $\ge 100$ MB.
  - **`Low`**: Minimal runtime impact.
- **Reversible, Non-Destructive Toggling**:
  Unlike utilities that delete registry keys, ASAO writes the standard Windows `StartupApproved\Run` and `StartupApproved\StartupFolder` binary flags. Disabled items can be re-enabled at any time without data loss. Services and Scheduled Tasks are managed via native Windows cmdlets (`Set-Service` and `Disable-ScheduledTask`). Winlogon entries are locked against modification for system safety.
- **Windows Performance Recorder (WPR) Boot Tracing**: Dedicated UI modal allowing developers to initiate, track, and cancel official Windows Performance Recorder ETW boot traces.

---

### 4.4 High-Performance Storage Engine

ASAO provides sub-second disk analysis through an intelligent dual-engine architecture (`analyzer/storage_analyzer.rs`):

```mermaid
flowchart TD
    Start["Initiate Storage Scan"] --> CheckAdmin{"Administrator Rights & NTFS Volume?"}
    CheckAdmin -- Yes --> MFT["Direct MFT Scanner (analyzer/mft_scanner.rs)\n- Sequential 8MB chunk reads from \\\\.\\X:\n- Reads $MFT records directly\n- In-memory tree reconstruction in ~1.5s"]
    CheckAdmin -- No --> Walker["Parallel Directory Walker (analyzer/parallel_walker.rs)\n- Multi-threaded work-stealing pool\n- 4 to 16 worker threads\n- Automatic batch streaming via SyncSender"]
    MFT --> Batch["Aggregate Directory & File Batches"]
    Walker --> Batch
    Batch --> Rollup["Size Rollup, Categorization & Insight Engine"]
```

- **MFT Direct Scanner (`mft_scanner.rs`)**: When executed with administrator privileges on NTFS drives, ASAO bypasses normal Win32 filesystem traversal by directly reading the Master File Table from `\\.\X:`. Files and folders are parsed in 8 MB sequential streams, reconstructing entire multi-terabyte drives in memory in 1 to 3 seconds.
- **Parallel Directory Walker (`parallel_walker.rs`)**: Automatically falls back to a work-stealing thread pool (4 to 16 threads depending on available CPU cores) for non-elevated user contexts or non-NTFS storage (exFAT, FAT32).
- **Storage Overview View**:
  - Volume cards showing free space, total capacity, and percentage used.
  - Category breakdown (System, Applications, User Files, Caches, Temporary Files, Unknown).
  - Largest Folders expandable tree view.
  - Largest Files list with single-click location opening in Windows File Explorer.
  - Integrated Breadcrumb Filesystem Explorer with real-time text search and directory sorting.

---

### 4.5 Residual Cleanup (Leftovers Detection)

When software is uninstalled via Windows, orphaned directories remain behind. ASAO includes a dedicated forensics engine (`residual/`) designed specifically to identify and clean these leftovers:

- **Evidence-Based Discovery**:
  - Cross-references folder names across `AppData\Local`, `AppData\Roaming`, `AppData\LocalLow`, `ProgramData`, `C:\Program Files`, and `C:\Program Files (x86)` against:
    1. Active Windows Registry Uninstall keys (`HKLM` and `HKCU`).
    2. Microsoft Windows Installer (MSI) component database.
    3. Windows Event Log uninstallation events.
    4. Historical ASAO application inventory snapshots (`inventory.json`).
- **Developer Cache & Tool Protection**:
  Hardcoded exclusion logic automatically preserves developer runtimes and caches whenever corresponding binaries exist on `PATH` (e.g., `npm`, `pnpm`, `yarn`, `pip`, `poetry`, `uv`, `go`, `cargo`, `flutter`, `dart`, `deno`, `nuget`, `playwright`).
- **Confidence Scoring Model**:
  - **`High`**: Folder corresponds directly to an application verified as uninstalled via Event Log or inventory diffs, with no remaining running processes or registered services. Pre-ticked for removal.
  - **`Medium`**: Program directory exists without any corresponding registry registration or active service. Unticked by default for user review.
  - **`Uncertain`**: Sub-folders with indeterminate ownership. Filtered below a 1 MB threshold to eliminate clutter.
- **Safe Staging & Dry Run Execution**:
  - **Dry Run Mode**: Enabled by default. Runs the entire pipeline, verifies file permissions, and generates a detailed audit log (`dry-run.jsonl`) without modifying files.
  - **Recycle Bin Staging**: Non-dry-run deletions move files to the Windows Recycle Bin rather than permanently unlinking them, allowing instantaneous rollback.
  - **Age Threshold Filter**: Skips any folder modified within the last 7, 14, 30, 60, or 90 days.

---

### 4.6 Unused Applications Manager

Located under **Storage → Unused apps**, this module identifies neglected software occupying valuable disk space:
- **Multi-Source Last-Used Tracking**:
  1. **UserAssist**: Decodes Windows Shell UserAssist registry keys to identify when applications were last launched via Start Menu or Explorer (available without elevation).
  2. **Windows Prefetch**: Reads kernel execution prefetch records (`.pf`) when running as administrator.
  3. **ASAO Active Monitor**: Tracks running processes every 30 seconds, maintaining a rolling history in `%APPDATA%\com.asao.app\residual\app_usage.json`.
- **Intelligent Filtering**: Automatically excludes system runtime libraries (Visual C++ Redistributables, DirectX), hardware vendor utilities (NVIDIA, Realtek, AMD, Intel), command-line tools on `PATH`, and non-removable Windows components.
- **Appropriate Uninstallation Routing**:
  - Standard Apps: Launches the verified uninstaller executable and monitors Windows until uninstallation completes.
  - Windows Installer Packages: Invokes `msiexec /x {ProductCode}`.
  - Microsoft Store Apps: Executes non-elevated `Remove-AppxPackage`.
  - Steam / Epic Games: Triggers launcher uninstallation protocols (`steam://uninstall/<id>`).
  - Portable Apps: Verifies that no handles or child processes are active, then stages the folder to the Recycle Bin.

---

### 4.7 Cross-Domain Recommendation Engine (`REC`)

Every primary screen features an explainable **`REC`** button opening a contextual modal:
- **Process Recommendations**: Flags non-core background processes consuming $\ge 80$ MB RAM, $\ge 2.5\%$ sustained CPU, or with an Impact Score $\ge 18$.
- **Startup Recommendations**: Flags autostart entries with high boot impact or noticeable boot delay.
- **Storage Recommendations**: Highlights dormant files ($>10$ MB, untouched for $>30$ days), installer remnants, and accumulated leftovers.
- **One-Click Action Triggers**: Direct deep-linking to inspect processes, open File Explorer locations, or toggle autostart entries.

---

### 4.8 Desktop Companion Widget & System Tray

A lightweight, persistent companion designed for continuous ambient awareness:
- **Frameless Transparent Micro-Window**:
  - Built with Tauri v2 window transparency and custom border rendering.
  - Configurable opacity ($60\% - 100\%$) and selectable positioning presets (Top-Right, Top-Left, Bottom-Right, Bottom-Left, or custom drag-and-drop coordinates).
  - Enforced topmost Z-order overlay (`enforce_widget_topmost`).
  - Invisible multi-directional edge resize handles (North, South, East, West, corners).
- **Live System Condition Indicator**: Real-time display of **`GOOD`**, **`ELEVATED`**, or **`ATTENTION`** state with accompanying diagnostic reasons.
- **Mini Sparklines**: Continuous CPU and Memory resource graphs.
- **Rotating Recommendation Carousel**: Auto-scrolls through prioritized insights across Process, Startup, Storage, and Leftovers. Clicking any recommendation automatically opens and focuses the Main Dashboard at the exact relevant view.
- **Native System Tray Integration**: Background tray icon with a right-click context menu to toggle the widget, bring the main window forward, open settings, or terminate the application safely.

---

### 4.9 Nyra — In-App Agentic AI Assistant

ASAO embeds an intelligent system assistant named **Nyra**:
- **Architecture**: Powered by FastAPI, LangGraph, and OpenAI's `gpt-4o-mini`.
- **Local Rust Tool Bridge (`127.0.0.1:8766`)**: Nyra does not rely on static context prompts. Instead, a dedicated `tiny_http` server running inside the Rust backend exposes a local endpoint: `GET /get_info`.
- **Dynamic Tool Execution**: When the user asks *"Why is my PC running hot?"* or *"What is using my RAM?"*, Nyra invokes the `get_info` tool via LangGraph, fetching real-time telemetry metrics and the top resource-consuming processes directly from the local Rust engine.
- **Privacy-Preserving**: System metrics remain on the local machine and are only forwarded to the LLM when explicitly queried.

---

### 4.10 Settings & Preference Management

Settings persist to `%APPDATA%\com.asao.app\settings.json`:
- **Appearance**: Dark theme, Light theme, or dynamic Windows System Theme synchronization.
- **Widget Configuration**: Enable/disable widget, opacity slider, always-on-top toggle, start widget on application boot, position management.
- **Leftover Management**: Configurable folder age threshold (7 to 90 days), custom ignored folder paths, and ignored application IDs.
- **Unused Apps Whitelist**: Management of ignored applications hidden from unused lists.

---

## 5. UI Architecture & Lunar Design System

ASAO features a cohesive design language called the **Lunar Design System**, crafted specifically for high-density, low-latency system telemetry:

```
+-----------------------------------------------------------------------------------+
|  LUNAR DESIGN SYSTEM COLOR PALETTE                                                |
|                                                                                   |
|  [#0E0E0E] Lunar Background    -- Deep obsidian base                             |
|  [#131313] Lunar Surface       -- Primary card container                         |
|  [#191919] Lunar Surface-2     -- Interactive elements and table rows            |
|  [#222222] Lunar Elevated      -- Hover states, modal sheets, and active tabs    |
|  [#242424] Lunar Border        -- High-definition hairline borders               |
|  [#F2F2F2] Lunar Text          -- Crisp primary typography                       |
|  [#8E8E8E] Lunar Text Sec      -- Muted descriptive captions                     |
|                                                                                   |
|  SEMANTIC STATUS TOKENS:                                                          |
|  [#2EB872] Lunar Healthy       -- Nominal performance, optimal system state       |
|  [#EAB308] Lunar Warning       -- Moderate strain, elevated background activity  |
|  [#E5484D] Lunar Critical      -- High strain, attention processes flagged      |
|  [#A6A1B8] Lunar AI Accent     -- Nyra assistant highlights                      |
+-----------------------------------------------------------------------------------+
```

### Core Design Rules
1. **Zero Layout Shifts**: All numeric displays enforce `font-variant-numeric: tabular-nums` to ensure that 1 Hz telemetry updates never cause jitter.
2. **Glassmorphism**: Subtle backdrop blurring (`backdrop-blur-md`) and micro-borders (`border border-lunar-border`) deliver a sleek, modern desktop feel.
3. **No Heavy Routing Overhead**: Navigation uses lightweight reactive state stores (`currentRoute`) rather than heavy multi-page routers, ensuring instantaneous view switching.
4. **Responsive Multi-Window Layout**: Main application shell supports responsive scaling down to $1024 \times 680$ with custom frameless window drag bars.

---

## 6. Codebase Layout & Directory Structure

```
ASAO/
├── package.json                   Frontend dependencies & npm build scripts
├── tauri.conf.json                Tauri v2 multi-window geometry & bundle config
├── vite.config.ts                 Vite build pipeline with Tailwind CSS v4 plugin
├── tsconfig.json                  TypeScript compiler configuration
├── scripts/
│   └── dev.mjs                    Dual-stack dev runner (Vite + Nyra Python API)
│
├── src-tauri/                     === NATIVE RUST BACKEND ===
│   ├── Cargo.toml                 Rust manifest (windows 0.58, tauri 2.0, tiny_http)
│   └── src/
│       ├── lib.rs                 App initialization, window event hooks & IPC dispatch
│       ├── main.rs                Windows binary entry point
│       ├── collector/             Layer 1: Raw Win32 API collectors
│       │   ├── cpu.rs              GetSystemTimes 100ns tick sampling
│       │   ├── memory.rs           GlobalMemoryStatusEx physical RAM query
│       │   ├── gpu.rs              PDH GPU engine counters & compositor fallback
│       │   ├── activity.rs         GetForegroundWindow, family grouping & user idle
│       │   ├── processes.rs        ToolHelp32 snapshot, I/O counters, PE metadata
│       │   ├── storage.rs          Logical volume query & disk space calculation
│       │   └── battery.rs          Win32 Power APIs, charge/discharge Wattage & health
│       ├── analyzer/              Layer 2 & 3: Scoring, classification & storage
│       │   ├── classifier.rs       Process category heuristic classifier
│       │   ├── resource_analyzer.rs Background impact score & sustained load rules
│       │   ├── process_analyzer.rs Delta CPU calculation & System Strain formula
│       │   ├── recommendation_engine.rs Multi-domain recommendation generator
│       │   ├── storage_analyzer.rs  Drive scan aggregator & size rollup
│       │   ├── mft_scanner.rs      Direct NTFS Master File Table raw volume reader
│       │   └── parallel_walker.rs  Multi-threaded work-stealing directory walker
│       ├── startup/               Startup subsystem
│       │   └── scanner.rs          PowerShell autostart discovery across 6 sources
│       ├── residual/              Residual cleanup engine (Leftovers)
│       │   ├── engine.rs           Forensic scan orchestrator & pre-delete validator
│       │   ├── inventory.rs        Installed software cataloging (Registry, MSI, Store)
│       │   ├── history.rs          Historical inventory diff tracking
│       │   ├── evidence.rs         Event log & uninstallation artifact collection
│       │   ├── exclusions.rs       Developer tool cache & system folder exclusions
│       │   ├── scoring.rs          Multi-tier confidence scoring
│       │   ├── cleaner.rs          Safe Recycle Bin staging & dry-run logger
│       │   └── roots.rs            Folder walking, symlink detection & path helpers
│       ├── apps/                  Unused applications manager
│       │   ├── scan.rs             Installed application discovery & UserAssist decoder
│       │   ├── usage.rs            Background execution monitor & usage database
│       │   └── actions.rs          Uninstaller launcher (EXE, MSI, Store, Shortcuts)
│       ├── commands/              #[tauri::command] IPC Handlers
│       │   ├── mod.rs              AppMonitoringState & background worker threads
│       │   ├── process.rs          Process telemetry endpoints
│       │   ├── startup.rs          Startup query & safe toggle handlers
│       │   ├── storage.rs          Storage scan, item query & folder launch
│       │   ├── residual.rs         Leftover scan, clean & ignore management
│       │   ├── apps.rs             Unused apps scan, removal & ignore management
│       │   └── system.rs           Battery, settings, widget & window management
│       ├── settings/              JSON settings persistence & widget geometry
│       └── tray/                  Windows system tray initialization & menu
│
├── src/                           === REACT 19 FRONTEND ===
│   ├── App.tsx                    Root window router (main vs. ?window=widget)
│   ├── main.tsx                   React DOM mounting entry point
│   ├── styles/globals.css         Tailwind CSS v4 theme variables & Lunar design tokens
│   ├── pages/                     Application views
│   │   ├── Dashboard.tsx           Telemetry cards, strain breakdown & battery card
│   │   ├── Processes.tsx           Process table, category tabs & detail drawer
│   │   ├── Startup.tsx             Autostart items, boot impact & WPR trace modal
│   │   ├── StoragePage.tsx         Storage overview, Leftovers tab & Unused apps tab
│   │   └── NyraChat.tsx            Nyra AI assistant conversation interface
│   ├── components/                Modular UI components
│   │   ├── layout/                 AppShell, Sidebar, Topbar custom window controls
│   │   ├── common/                 RecommendationsModal (REC dialog)
│   │   ├── dashboard/              MetricCard, SystemHealth, SystemStrain, BatteryCard
│   │   ├── processes/              ProcessTable, ProcessRow, ProcessFilters, ProcessDetails
│   │   ├── startup/                StartupTable, StartupGroupAccordion, WprBootTraceModal
│   │   ├── storage/                DriveOverview, LargestFiles, FilesystemExplorer
│   │   │   ├── leftovers/          LeftoversView, LeftoverGroupCard, LeftoverConfirmDialog
│   │   │   └── unused/             UnusedAppsView
│   │   └── widget/                 AsaoWidget, SystemCondition, RecommendationCard, WidgetSettings
│   ├── stores/                    Zustand state management
│   │   ├── process-store.ts        Live processes, system metrics, route navigation
│   │   ├── startup-store.ts        Autostart items, boot impact, toggle actions
│   │   ├── storage-store.ts        Drives, scan status, file explorer navigation
│   │   ├── residual-store.ts       Leftover candidates, scan progress, clean actions
│   │   ├── apps-store.ts           Unused applications list & uninstall progress
│   │   └── widget-store.ts         Widget telemetry, historical sparklines, settings
│   ├── services/                  Typed Tauri invoke & listen wrappers
│   │   ├── tauri.rs / widget.ts    Tauri IPC wrappers
│   │   ├── residual.ts / apps.ts   Leftover & unused application endpoints
│   │   └── nyra.ts                 HTTP communication with Python assistant
│   └── types/                     TypeScript interface contracts mirroring Rust structs
│
<<<<<<< HEAD
└── src-python/                    === NYRA AI ASSISTANT BACKEND ===
    └── chatbot/
        ├── main.py                FastAPI application & POST /chat endpoint
        ├── graph.py               LangGraph StateGraph workflow definition
        ├── prompts.py             System diagnostic prompt
        └── tools/                 Local Win32 system inspection tools (GET /get_info)
=======
├── src-python/              Nyra agent service (FastAPI + LangGraph)
│   └── chatbot/
│       ├── main.py            API: streamed chat (SSE), confirmations, stop, conversations
│       ├── graph.py           Orchestrator + 4 specialist agents (LangGraph)
│       ├── tools/              34 system tools, all calling the Rust bridge
│       ├── run_context.py      Live activity feed and confirmation cards for one turn
│       ├── history.py          Saved conversations (+ LangGraph SQLite checkpoints)
│       ├── bridge.py           Client for the authenticated Rust tool bridge
│       └── prompts.py          System prompts
│
└── scripts/dev.mjs          Dev-only launcher: starts Vite + the Python API together
>>>>>>> 72043c4fd5caad3de7ef7a144922a9e47bbfc4bf
```

---

## 7. Tauri IPC Commands & Event Pipeline

The frontend communicates with the Rust backend via strongly-typed Tauri IPC commands and event channels:

### 7.1 Primary Tauri Invoke Commands

<<<<<<< HEAD
| Domain | Command Signature | Description |
| :--- | :--- | :--- |
| **System** | `get_system_metrics()` | Returns instantaneous CPU, RAM, GPU, network, disk, and strain metrics. |
| **System** | `get_battery_status()` | Returns battery percentage, charging state, real-time Wattage, and wear health. |
| **System** | `get_full_snapshot()` | Returns atomic snapshot containing metrics and all active processes. |
| **Processes** | `get_processes()` | Returns current process list with sustained loads and categories. |
| **Startup** | `get_startup_items()` | Enumerates autostart items across all 6 Windows sources. |
| **Startup** | `enable_startup_item(id)` | Clears `StartupApproved` disable flag in registry. |
| **Startup** | `disable_startup_item(id)` | Sets `StartupApproved` binary flag without deleting registry entries. |
| **Startup** | `wpr_start_boot_trace()` | Launches an ETW boot trace using `wpr.exe`. |
| **Storage** | `get_storage_drives()` | Returns all fixed/removable drives with filesystem and volume capacities. |
| **Storage** | `start_storage_scan(drive)`| Triggers MFT direct scan or parallel directory tree walk. |
| **Storage** | `search_storage_items(q)` | Performs fast in-memory search across scanned directory tree. |
| **Storage** | `open_storage_location(p)`| Opens the specified file or folder in native Windows File Explorer. |
| **Leftovers**| `residual_scan(opts)` | Executes forensic leftover scan across AppData and Program Files. |
| **Leftovers**| `residual_clean(items)` | Safely stages selected leftover directories to Windows Recycle Bin. |
| **Unused** | `apps_scan()` | Scans installed applications and correlates with usage frequency. |
| **Unused** | `apps_remove(id)` | Triggers native uninstaller or Recycle Bin staging for selected app. |
| **Widget** | `show_widget()` / `hide_widget()` | Toggles visibility of the companion overlay window. |
| **Settings** | `update_settings(patch)` | Saves updated preferences to `%APPDATA%\com.asao.app\settings.json`. |
=======
| Thread | Interval | Responsibility |
| --- | --- | --- |
| Telemetry loop | 1 s | Collect + analyze processes, emit events to both windows, keep the widget topmost |
| Recommendation refresh | 30 s | Re-run the PowerShell startup scan, recompute startup/storage suggestions |
| Nyra tool bridge (`bridge.rs`) | on request | Authenticated `POST /tool/<name>` on 127.0.0.1 (port 8766+) for the Nyra agent; one thread per request |
>>>>>>> 72043c4fd5caad3de7ef7a144922a9e47bbfc4bf

### 7.2 Core Background Event Channels

| Event Channel | Frequency | Payload | Purpose |
| :--- | :---: | :--- | :--- |
| `PROCESS_SNAPSHOT` | 1 Hz | `Vec<ProcessInfo>` | Updates process table and detail drawer in `process-store.ts`. |
| `SYSTEM_METRICS` | 1 Hz | `SystemMetrics` | Drives Dashboard cards and gauge in `process-store.ts`. |
| `system:update` | 1 Hz | `WidgetSystemUpdate` | Drives condition badge and recommendation carousel in `widget-store.ts`. |
| `STORAGE_SCAN_PROGRESS` | Stream | `StorageScanProgress` | Real-time directory scan counter and percentage in `storage-store.ts`. |
| `STORAGE_SCAN_COMPLETE` | On-Demand | `StorageSnapshotPayload` | Delivers tree hierarchy and top files to `storage-store.ts`. |
| `widget:visibility` | On Change | `bool` | Synchronizes widget toggle states across UI components. |

---

<<<<<<< HEAD
## 8. Getting Started & Development Guide
=======
## 3. Features

### Dashboard
Five metric cards (CPU, RAM, GPU, network, disk) each compared against a
rolling average, plus system health, system strain, and battery panels.
Clicking CPU/RAM cards deep-links into Processes with a matching sort/filter.
GPU usage comes from Windows' "GPU Engine" 3D counters (0% when idle, "N/A" if the
counters are missing). Network is real download plus upload over the physical adapters
(`collector/network.rs`); Windows has no simple per-process network counter, so the
Processes page shows CPU, memory and disk per process only. A process is marked
"Startup" only when it is in the real startup list (Run keys, Startup folders, automatic
services, sign-in tasks) from the startup scan. The battery panel reads Windows directly
(`collector/battery.rs`, `get_battery_status`, polled every 5 s): charge level,
state (charging, on battery, plugged in), the real charge or discharge rate in
watts from the battery driver, time left or time to full, and health
(full-charge vs. design capacity). When the driver reports no rate (usually
while plugged in) or there is no battery, the wattage is an estimate from
current load, shown with a `~`.

Core formulas (`resource_analyzer.rs`, `process_analyzer.rs`):

| Score | Formula |
| --- | --- |
| System strain | `0.40·CPU + 0.35·RAM + 0.10·GPU + 0.15·BackgroundLoad`, clamped 1–100 |
| Background load | `0.65·Σ sustained CPU(bg) + 0.35·(bg RAM share × 100)` |
| Background impact score | `(1.8·CPU + 42·MB/1200 + 3.5·diskMB/s) × durationFactor × activityFactor`, clamped 0–100 |
| Duration factor | 0.45 / 0.85 / 1.10 / 1.25 as sustained load time grows |
| Activity factor | 1.0 background · 0.20 foreground · 0.15 inactive |

### Processes
A filterable/sortable table (category, status, resource level, criticality,
free-text search) backed by an 8-category classifier (`classifier.rs`) that
checks process name, path, and publisher, with hard protection for
system-critical processes. A process counts as "foreground" if it is the
focused window, a child of it, a same-named sibling (covers multi-process
browsers), or was focused within the last 15 seconds. The detail drawer shows
a 30-second resource history built client-side. **There is no way to end a
process from the UI** — the REC modal's only process action is "Inspect".

### Startup
`StartupScanner::scan` shells out to PowerShell to read Registry Run/RunOnce
keys (HKCU/HKLM + WOW6432Node), startup folders, automatic services, boot/logon
scheduled tasks, Winlogon entries, and AppInit/BootExecute, then correlates
each entry with a live process. Classification is keyword-list based
(Essential / Optional / UserDependent → Keep / Disable / Investigate). Boot
CPU/disk/duration numbers are **fixed estimates per source type**, refined by
live memory usage when the item is running — every entry is marked
`etw_traced: true` regardless of whether any real ETW trace was captured.
Toggling writes the same `StartupApproved` binary flag Task Manager uses
(reversible, non-destructive); services use `Set-Service`, tasks use the
`*-ScheduledTask` cmdlets; Winlogon/BootExecute items are blocked from being
disabled. A WPR boot-trace panel can start/stop a real ETW boot trace, but the
resulting trace file is never parsed or read back into the app.

### Storage
Drives are enumerated via Win32 volume APIs. `perform_drive_scan` is a
**single-threaded**, breadth-first walk (not parallel, despite the
architecture doc) seeded from user folders, AppData, Program Files, and
Windows, capped at 95,000 entries and depth 7, skipping WinSxS. Each file is
classified into System / Application / User / Cache / Temporary / Unknown by
path and extension; sizes roll up through parent folders. **On `C:`, bytes the
walk never reached are synthetically split 68% System / 32% Unknown** to fill
out the distribution chart. Results feed the largest-files/folders lists, five
insight types, and an in-memory search index (~10k items). Everything is
read-only — the only action is "open in Explorer" — and results are lost on
restart (nothing is persisted to disk).

### Recommendations (REC buttons)
Each page has a REC button opening a modal scoped to that domain:

| Domain | Qualifying rule (simplified) | Max shown |
| --- | --- | --- |
| Process | Non-core background process ≥80 MB RAM or ≥2.5% CPU or impact score ≥18; falls back to top memory users if fewer than 2 match | 6 (+2 fallback) |
| Startup | Enabled, non-essential, and (flagged Disable/Investigate, or Medium/High impact, or ≥400 ms boot delay, or ≥50 MB) | 7 |
| Storage | User files ≥10 MB idle ≥30 days; AppData/installer items with no matching installed app; caches ≥35 MB | 7 |

The widget interleaves all three lists. Before any manual storage scan,
storage suggestions come from a quick probe of user folders and AppData
rather than a full index.

### Widget, tray, and settings
A frameless, transparent, always-on-top window shows a GOOD / ELEVATED /
ATTENTION condition (a **separate** scale from the dashboard's
healthy/warning/critical status — the two are not the same thresholds), CPU
and RAM sparklines, and a rotating recommendation card that deep-links back
into the main window. Position/opacity persist to a settings JSON file under
the app data directory; closing the widget only hides it. The tray menu can
show/hide the widget, open the main window, open Settings, or quit. The
Settings page covers theme, start-with-Windows, widget enable/opacity/position,
launch-on-startup, always-on-top, show-recommendations, and notifications.

### Nyra agent
Nyra is a LangGraph agent in `src-python/chatbot` that manages the PC through
natural language.

- **Agents.** An orchestrator handles simple requests with tools directly. For
  broad requests it publishes a plan (`update_plan`) and delegates to four
  specialists exposed as tools: Process & Startup, Storage, Application, and
  Cleanup. Each specialist is its own LangGraph loop with a focused prompt and
  tool subset.
- **Parallelism.** `ToolNode` runs every tool call from one model response
  concurrently (tools and specialists alike). The Rust bridge serves each
  request on its own thread.
- **Tools.** Processes (list, inspect, end), startup (list, inspect,
  `disable_Autostart` / `enable_Autostart`, boot performance), storage (drives,
  overview, folder contents and details, search by name terms / kind /
  extension / size / date, file details, large files and folders, duplicates
  by SHA-256, temporary files and cleaning, Recycle Bin, file categories,
  unused files, remove file or folder, open in Explorer), unused apps (list,
  detail, uninstall), and leftovers (list, detail, remove). Rust
  implementations are in `src-tauri/src/commands/agent.rs` and the existing
  command modules. Routing is in `src-tauri/src/bridge.rs`.
- **Safety.** Every destructive tool shows a confirmation card in the chat and
  waits for the user. Rust refuses protected targets regardless:
  - Windows, Program Files, drive roots, profile roots, and ASAO's own data
  - Windows-critical processes

  Deletion goes to the Recycle Bin unless the user asks for permanent deletion.
- **Live feed.** `POST /chat/stream` is a Server-Sent Events stream of tokens,
  activities (agents, tools, notes), progress lines, plan updates and
  confirmations. Long Rust operations also emit `AGENT_TOOL_PROGRESS` Tauri
  events, keyed by activity id.
- **History.** Model state, including tool calls, is checkpointed per
  conversation with `AsyncSqliteSaver`. The chat transcript, including each
  turn's activity trace, is saved alongside it. Both live in
  `%APPDATA%\com.asao.app\nyra.db`.

The Python service only runs in `pnpm tauri dev` (via `scripts/dev.mjs`). It is
not started in production builds.

---

## 4. Known issues to check before building on this code

1. **Settings page currently crashes.** `src/components/widget/WidgetSettings.tsx`
   references the `Check` icon without importing it, and a theme is always
   selected, so the component throws on render. This also fails `tsc` and
   therefore `pnpm build` (which runs `tsc && vite build`):
   ```
   WidgetSettings.tsx(138,22): error TS2304: Cannot find name 'Check'.
   ```
2. **Disabling a registry/startup-folder item can target the wrong entry.**
   The frontend sends the generated item ID (e.g. `reg-run-user-discord`); the
   backend's `clean_item_name` strips the first two hyphen-separated segments
   and lowercases the rest, so the value actually written to
   `StartupApproved` may not match the real registry value name. The UI flips
   the toggle optimistically, so this can look like it worked until the next
   refresh.
3. **"Idle 30+ minutes" process recommendations don't track real idle time.**
   The displayed idle minutes come from process uptime (floored at 30), not
   from when the process last had focus.
4. **Four settings are inert:** `startWithWindows` is saved but never wired to
   an actual autostart entry; `showRecommendations` is ignored by the widget;
   `notifications` never requests browser notification permission;
   `alwaysOnTop` is forced back to `true` on every settings load.
5. **Startup scans run twice on page load** (`getStartupItems` +
   `getBootPerformanceSummary` each trigger a full PowerShell scan), and every
   open REC modal polls `get_categorized_recommendations` every 10 seconds
   even while closed.
6. **The Nyra agent service is dev-only.** Nothing starts the Python service
   in a release build yet.
7. **Dead code:** `AIInsight.tsx`, `ProcessAttention.tsx`,
   `services/process-analysis.ts`, and the SQLite schema in `db/mod.rs` are
   never imported/used (no `sqlite` crate is even in `Cargo.toml`).
8. **`ARCHITECTURE_AND_ENGINE.md` and `ASAO_BTech_Project_Report_NSUT.md` are
   aspirational**, not descriptive — several features and thresholds they
   describe (kill-process command, parallel storage walk,
   Vertex AI integration, different scoring constants) are not in this code.

---

## 5. Getting started
>>>>>>> 72043c4fd5caad3de7ef7a144922a9e47bbfc4bf

### Prerequisites
- **Operating System**: Windows 10 or Windows 11 (64-bit).
- **Rust Toolchain**: Stable `rustc` and `cargo` (1.80+).
- **Node.js**: Node 20+ with `pnpm` installed (`npm install -g pnpm`).
- **Python**: Python 3.12+ (required only if running the optional Nyra AI assistant).
- **C++ Build Tools**: Microsoft C++ Build Tools or Visual Studio 2022 with the "Desktop development with C++" workload.

---

### Step 1: Clone the Repository
```powershell
git clone https://github.com/your-username/ASAO.git
cd ASAO
```

---

### Step 2: Install Node Dependencies
```powershell
pnpm install
```

---

### Step 3: Configure Optional Nyra AI Assistant
If you wish to test the in-app AI assistant during development:
```powershell
python -m venv .venv
.venv\Scripts\Activate.ps1
pip install -r src-python\requirements.txt
```
<<<<<<< HEAD
*Note: You can provide an OpenAI API key directly within the in-app Nyra Settings dialog.*
=======
`scripts/dev.mjs` uses `.venv\Scripts\python.exe` if that virtual environment
exists, otherwise it falls back to `python` on `PATH`. At launch the Rust app
starts the tool bridge on the first free port from `127.0.0.1:8766`. It writes
the port and a random per-launch token to `%APPDATA%\com.asao.app\nyra-bridge.json`.
The Python service reads that file, so ASAO must be running for Nyra's tools
to work. Add an OpenAI API key (and optionally a model or an OpenAI-compatible
endpoint) from Nyra's settings
button — it is stored in frontend `localStorage` and sent to the local Python
API with every chat request. **Do not reuse this storage approach on a
shared-device or production build.**

### Run in development
```powershell
pnpm tauri dev
```
This runs `node scripts/dev.mjs`, which starts Vite and (if the venv/deps are
present) the Nyra FastAPI service side by side.

### Build a release binary
```powershell
pnpm tauri build
```
Note that `pnpm build` (and therefore `tauri build`, which runs
`beforeBuildCommand: pnpm build`) currently fails at the `tsc` step — see
Known Issue #1 above — until `WidgetSettings.tsx` is fixed.
>>>>>>> 72043c4fd5caad3de7ef7a144922a9e47bbfc4bf

---

### Step 4: Run in Development Mode
Launch the complete development environment (Vite frontend + Nyra FastAPI service + Tauri v2 native window):
```powershell
pnpm tauri dev
```

*To run without the Python backend:*
```powershell
pnpm tauri dev --config '{"build":{"beforeDevCommand":"pnpm dev"}}'
```

---

### Step 5: Build a Production Release
To compile an optimized, standalone Windows `.msi` or `.exe` installer:
```powershell
pnpm tauri build
```
The compiled binaries will be output to `src-tauri\target\release\bundle\`.

---

## 9. Verification & Automated Test Suite

ASAO includes an extensive test suite verifying collectors, residual identification, and unused apps:

### Run Core Unit Tests
```powershell
cd src-tauri
cargo test --lib
```
*(Runs 52+ automated unit tests simulating filesystem layouts, registry keys, and scoring models in temporary sandboxes).*

### Run Live Read-Only Residual Diagnostic Smoke Test
```powershell
cargo test --lib live_scan_smoke -- --ignored --nocapture
```
*(Scans the local machine in read-only mode and outputs what leftovers would be detected, without modifying files).*

### Run Live Unused Applications Smoke Test
```powershell
cargo test --lib live_unused_apps_smoke -- --ignored --nocapture
```
*(Queries UserAssist and installed registries, printing the detected software catalog).*

---

## 10. Academic & Engineering Credits

ASAO was designed, engineered, and evaluated as an undergraduate capstone project submitted in partial fulfillment of the requirements for the degree of **Bachelor of Technology in Computer Engineering / Information Technology** at **Netaji Subhas University of Technology (NSUT), New Delhi**.

### Project Developers
- **Sidhanth Kumar Mandal** (Roll No: 2023UCS1522)
- **Gaurav Neupane** (Roll No: 2023UCS1556)
- **Omkar Kiran Mahabole** (Roll No: 2023UCS1576)

### Faculty Supervision
- **Dr. Ankur Gupta**  
  *Department of Computer Engineering / Information Technology*  
  *Netaji Subhas University of Technology, New Delhi, India*

---

<div align="center">
  <sub>Built with precision for Windows performance. Designed with the Lunar Design System.</sub>
</div>
