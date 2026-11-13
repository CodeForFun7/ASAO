# ASAO Feature Reference

This document lists every feature of ASAO and gives a short account of how each one is built. It was written from the current source code, not from the older design documents. Where the code and `README.md` disagree, this file follows the code (see [section 11](#11-gaps-and-unfinished-work) for the list).

## Contents

1. [Architecture in brief](#1-architecture-in-brief)
2. [App shell, navigation and theme](#2-app-shell-navigation-and-theme)
3. [Dashboard](#3-dashboard)
4. [Processes](#4-processes)
5. [Startup](#5-startup)
6. [Recommendations](#6-recommendations)
7. [Storage](#7-storage)
8. [Debloat](#8-debloat)
9. [Audit log](#9-audit-log)
10. [Cal assistant](#10-cal-assistant)
11. [Gaps and unfinished work](#11-gaps-and-unfinished-work)

---

## 1. Architecture in brief

ASAO is a Windows-only desktop app built with Tauri v2. The Rust backend (`src-tauri/src`) does all system inspection, scoring and changes. The React 19 + TypeScript + Tailwind frontend (`src`) renders two windows from one Vite bundle: the main window and a small always-on-top companion widget. `App.tsx` decides which to render from the URL (`?window=widget`) or the Tauri window label. There is no router; the active page is the string `currentRoute` in the process store.

| Layer | Where | Role |
| --- | --- | --- |
| Collectors | `src-tauri/src/collector/` | Raw Win32 data: CPU, memory, GPU, network, battery, thermal, processes, foreground window, drives |
| Analyzers | `src-tauri/src/analyzer/`, `startup/`, `bloat/`, `residual/`, `apps/` | Scoring, classification, safety rules, recommendation rules |
| Commands | `src-tauri/src/commands/` | `#[tauri::command]` handlers, one file per domain |
| Shared state | `commands/mod.rs` (`AppMonitoringState`) | Process engine, storage engine, cached recommendations, scan results, busy and cancel flags, each behind a `Mutex` or atomic |
| Persistence | `asao.db` (SQLite, `rusqlite` bundled), JSON files under `%APPDATA%\com.asao.app` | Audit log, scan cache, settings, histories, ignore lists, logs |
| Frontend | `src/pages`, `src/components`, `src/stores` (Zustand), `src/services` | One store and one service file per domain; services wrap `invoke` and `listen` |
| Cal service | `src-python/chatbot` | FastAPI + LangGraph agent, talks back to Rust over a local authenticated HTTP bridge |

Long operations (scans, applies) run on `spawn_blocking` threads, guard themselves with an atomic "busy" flag so two cannot overlap, and stream progress to the UI as Tauri events. A 1 Hz background worker emits process and system snapshots to both windows. Other background threads refresh recommendations, run a quiet leftover scan at launch, and track which programs are running (see sections 6 and 7).

Release builds embed a manifest with `requireAdministrator` (`src-tauri/build.rs`), so the installed app always runs elevated. Debug builds use the normal manifest because an elevated exe cannot be launched by `cargo` (error 740).

---

## 2. App shell, navigation and theme

**Navigation and title bar.** `Sidebar.tsx` lists Dashboard, Processes (with a live process count), Startup (with item count), Storage, Debloat and Audit log. Cal and Settings sit at the bottom. The window is frameless (`decorations: false`), so `Topbar.tsx` draws its own title bar with minimize, maximize and close, backed by the `window_*` commands. The main window is 1320 by 840 with a minimum of 1024 by 680.

**Cross-page links.** Rust and the widget can steer the main window through the events `asao:navigate` and `asao:navigate-inspect`. For example, a widget card can open Processes with a given PID selected, and a storage recommendation can open the Leftovers view.

**Theme.** `services/theme.ts` supports Dark, Light and System. It toggles a `dark` or `light` class and `color-scheme` on `<html>`, and re-applies when the OS preference changes while in System mode. The choice is saved both in `localStorage` and in the Rust settings file.

**System tray.** `tray/mod.rs` builds a tray icon with Show widget, Hide widget, Open Asao, Settings and Quit. A left click does not open the menu; the menu is on the right click.

**Settings page.** `components/widget/WidgetSettings.tsx` holds theme, start with Windows, widget enable, launch widget on startup, widget opacity (60 to 100) and position (four corners or custom), always on top, show recommendations, notifications, the leftover minimum-age chooser (`residualMinAgeDays`), and the ignore lists for leftovers and unused apps. Settings are persisted by `settings/mod.rs` as JSON in the app data folder. The start-with-Windows setting is saved but nothing registers an autostart entry for it yet.

---

## 3. Dashboard

The Dashboard (`pages/Dashboard.tsx`) is a read-only overview fed by the 1 Hz snapshot stream in `process-store.ts`. It shows an "Analyzing system..." state while loading and an error state with Retry.

**CPU, RAM and GPU cards.** Each `MetricCard` shows the current percentage and the difference from the rolling average, with an up or down arrow. CPU and RAM come from `GetSystemTimes` deltas and `GlobalMemoryStatusEx` (`collector/cpu.rs`, `memory.rs`). GPU comes from the Windows "GPU Engine" 3D performance counter through PDH (`collector/gpu.rs`). Clicking CPU or RAM opens Processes sorted by that metric. Clicking GPU opens Processes filtered to the Drivers category.

**System health chart.** `SystemHealth.tsx` plots the last 30 one-second samples kept in the process store. Clicking a series jumps to the matching sorted process list.

**Temperatures.** `TemperaturePanel.tsx` polls `get_system_temperatures` every 4 s. `collector/thermal.rs` reads the CPU from the Windows "Thermal Zone Information" PDH counter (Kelvin converted to Celsius, preferring a zone whose name contains "cpu") and the GPU from `nvidia-smi`. RAM is always shown as unavailable because Windows exposes no sensor for it. Nothing is estimated; a missing sensor shows as missing.

**Storage composition.** `StorageComposition.tsx` reuses the storage store and the distribution chart from the Storage page, with a link to that page.

**Battery.** `BatteryStatusCard.tsx` polls `get_battery_status` every 5 s. `collector/battery.rs` combines `GetSystemPowerStatus` with the battery driver's IOCTLs (summed over multiple batteries) to report charge, state (charging, discharging, plugged in, none), charge or discharge rate in watts, time left or time to full, and health (full-charge versus design capacity). When the driver gives no rate, the card estimates watts from CPU, GPU, RAM and disk load and marks the figure with a `~`.

**Recommendation carousel.** `RecommendationCarousel.tsx` rotates through current recommendations every 6 s and refreshes them every 10 s. Clicking a card routes to the right page and selects the item (see section 6).

**Cal card.** `NyraCtaCard.tsx` opens the assistant.

---

## 4. Processes

**Live process table.** A 1 Hz worker in `commands/mod.rs` takes a snapshot and emits `PROCESS_SNAPSHOT` and `SYSTEM_METRICS`. `collector/processes.rs` enumerates processes with ToolHelp32, then reads kernel and user times (`GetProcessTimes`), working set, I/O counters, and executable metadata (publisher, product name) from PE version info. Metadata is cached by executable path so each binary is parsed once. The table shows CPU, memory and disk per process.

**Per-process analysis.** `process_analyzer.rs` keeps state per PID across ticks. CPU percent is the process's tick delta divided by the system tick delta. A rolling window of recent samples gives a "sustained" CPU figure that ignores one-second spikes, and a counter tracks how long a process has stayed above the load thresholds.

**Foreground detection.** `collector/activity.rs` calls `GetForegroundWindow` for the focused PID and `GetLastInputInfo` for user idle time. A process counts as foreground if it is the focused window, a child of it, a same-named sibling (this covers multi-process browsers), or was focused recently. Everything else is Background or Inactive.

**Classification.** `classifier.rs` assigns one of eight categories (Windows Core, Drivers, Gaming, Development, Productivity, Communication, Browser, Unknown) from process name, path and publisher. System-critical processes are marked protected.

**Impact score.** `resource_analyzer.rs` computes a 0 to 100 background impact score: `(1.8 x sustainedCPU + 42 x MB/1200 + 3.5 x diskMB/s)` multiplied by a duration factor (0.45, 0.85, 1.10, 1.25 as sustained load grows) and an activity factor (1.0 background, 0.20 foreground, 0.15 inactive). A score of 45 or more is High impact.

**System strain.** `process_analyzer.rs` combines the pieces: `0.40 x CPU + 0.35 x RAM + 0.10 x GPU + 0.15 x BackgroundLoad`, clamped to 1 to 100, where background load is `0.65 x sustained background CPU + 0.35 x background RAM share`. This number drives the system status and the widget condition.

**Filtering, sorting and detail.** `Processes.tsx` offers free-text search (name, publisher, product, path, category), category tabs, status, resource-usage and criticality (system-critical versus user-space) filters, and sort by CPU, memory, disk or status. Selecting a row opens `ProcessDetails.tsx` with a 30-sample resource chart built in the browser, and an Ask Cal button.

**No end-process button.** The Processes page and the Rust command set have no "end task" action. Ending a process exists only for Cal (section 10), behind a confirmation card.

---

## 5. Startup

**Startup inventory.** `StartupScanner::scan` in `startup/scanner.rs` (about 1,400 lines) reads, through PowerShell and the registry: `Run` and `RunOnce` keys in HKCU, HKLM and WOW6432Node, the per-user and all-users Startup folders, automatic services, boot and logon scheduled tasks, Winlogon values, and `AppInit_DLLs` and `BootExecute`. Each entry is matched to a live process to fill in running state, PID, memory and publisher.

**Classification and impact.** Entries are classified by keyword lists into Essential, Optional or User-dependent, each with a recommendation (Keep, Disable, Investigate) and an impact (Low, Medium, High). Boot CPU, disk and delay figures are fixed estimates per source type, refined by live memory when the program is running. Every entry is flagged `etw_traced: true` whether or not a trace exists, so the "traced" flag should not be read as a measurement.

**Enable and disable.** `commands/startup.rs` switches registry and Startup-folder items by writing the same `StartupApproved` binary value that Task Manager writes (`02` for enabled, `03` for disabled), which is reversible and deletes nothing. Services use `Set-Service`, and tasks use `Enable-ScheduledTask` and `Disable-ScheduledTask`. Winlogon and BootExecute items cannot be disabled. Before changing a service, ASAO reads its exact start type so the audit log can restore it precisely. Each toggle is written to the audit log with a reverse action.

**Boot trace.** `WprController` wraps `wpr.exe`: it reports status, can arm a boot trace (`wpr -addboot GeneralProfile -filemode`) and cancel it. `WprBootTraceModal.tsx` presents this. The resulting trace file is never parsed back into the app.

**Page.** `Startup.tsx` combines filters, category tabs, a table and a details panel (with Ask Cal), plus the REC button. A scan runs on page load and each scan result is also written to the SQLite scan cache.

---

## 6. Recommendations

**Engine.** `analyzer/recommendation_engine.rs` produces suggestions in three domains and one interleaved list. Everything here only suggests; no recommendation changes the system by itself.

- **Process.** Candidates are non-critical, non-core, background or inactive processes with at least 80 MB RAM, or 2.5% sustained CPU, or an impact score of 18. They are ranked by `MB + 25 x CPU + 5 x score`. Up to 6 are shown, plus up to 2 fallback heavy processes if fewer than 2 qualify. The text says the process has been idle for N minutes, but N is its uptime in minutes (minimum 30), not measured idle time.
- **Startup.** Enabled, non-essential entries that are flagged Disable or Investigate, or have Medium or High impact, or at least 400 ms boot delay, or at least 50 MB. Ranked by impact tier then delay plus memory. Up to 7 are shown.
- **Storage.** A summary card for leftovers of uninstalled apps (from the leftover engine), up to 3 dormant user files (10 MB or more, untouched for 30 days or more, with files untouched for over a year first), and cache or temp folders of 35 MB or more, up to 7 in total. Before any manual scan, a quick probe of Downloads, Documents, Videos, Desktop and AppData supplies the candidates.

**Delivery.** `get_categorized_recommendations` returns the three lists plus a combined list. Startup and storage lists are cached and refreshed by a 30 s background thread. The combined list interleaves the three domains and feeds the widget and the dashboard carousel.

**REC modal.** `RecommendationsModal.tsx` exports `RecButtonAndModal`, used on Processes, Startup and Storage. It shows a count badge, polls every 10 s (even while closed), and offers per-card actions such as Inspect, Disable startup, Open folder and Review leftovers. If Rust returns nothing, the Processes and Storage pages fall back to simple client-side suggestions.

---

## 7. Storage

The Storage page (`pages/StoragePage.tsx`) has four views: Overview, Leftovers, Unused apps and Recycle Bin.

### 8.1 Drive overview and scan

**Drives.** `collector/storage.rs` lists volumes with `GetLogicalDrives`, `GetDriveTypeW`, `GetDiskFreeSpaceExW` and `GetVolumeInformationW`, and returns type, file system, total, used and free space. `DriveOverview.tsx` shows them as a picker.

**Scan.** `perform_drive_scan` in `analyzer/storage_analyzer.rs` first tries to read the NTFS Master File Table directly (`analyzer/mft_scanner.rs`). It opens the raw volume `\\.\X:`, parses the boot sector, locates the `$MFT` extents, streams the table in 8 MB chunks, and rebuilds the folder tree from each record's parent reference, taking names, sizes and timestamps from the `$FILE_NAME`, `$STANDARD_INFORMATION` and `$DATA` attributes. This takes seconds but needs administrator rights and an NTFS volume. If that is unavailable, it falls back to `analyzer/parallel_walker.rs`: a pool of 4 to 16 worker threads sharing a directory stack, sending one batch per directory to a single aggregating thread. Both backends feed the same batch handler, which counts files, classifies each one, rolls sizes up through every ancestor folder, and keeps the largest files and a search index. Because release builds run as administrator, the MFT path is the normal one there. Debug builds use the walk unless the terminal is elevated. Scanning starts automatically when the page opens with no in-memory result, shows live progress with Cancel, and results live in memory for the session.

**Classification.** `classify_storage_item` sorts every file by path and extension into System, Application, User, Cache, Temporary or Unknown, with an importance level and a plain-language explanation. The distribution chart is partly synthetic: space the scan could not attribute is added back, with 68% going to System on C: and the rest to Unknown.

**Lists, explorer and search.** `LargestFolders` and `LargestFiles` show the top entries. `FilesystemExplorer` browses live with breadcrumbs, filters by category, importance and type, and sorts. Folder sizes come from the scan index, with a quick estimate (at most 1,800 entries, 3 levels) for folders it has not seen. Search checks the current folder first and then an in-memory index of up to 8,000 notable files, returning at most 250 results sorted by size. `FileDetailsPanel` offers "open in Explorer" (`explorer.exe /select,`) and an Ask Cal button.

**Insights.** `generate_dynamic_insights` creates up to five insight cards: old downloads, application caches, large temporary files, large unused files, and a drive that is 80% full or more. Review jumps to the path and applies the right filter.

### 8.2 Leftovers of uninstalled apps

This feature finds folders left behind by apps that were removed. Its core rule (`residual/mod.rs`) is that a folder is flagged only if nothing installed owns it, and when in doubt it is not flagged.

**Scope.** `roots.rs` resolves Program Files, Program Files (x86), Roaming, Local, LocalLow and ProgramData with `SHGetKnownFolderPath`. Only depth 1 and depth 2 folders are examined. `engine.rs` runs 2 to 8 worker threads, skips reparse points, and evaluates each folder with a single function, `Engine::evaluate`, that is used both for the scan and for a re-check right before deletion, so the two cannot disagree.

**Knowing what is installed.** `inventory.rs` reads the registry uninstall keys (64-bit, 32-bit and per-user) and the Store packages (`Get-AppxPackage`). `references.rs` collects executables started by services, scheduled tasks, Run keys and Startup shortcuts. `history.rs` keeps an app history file so an app that disappears is remembered as uninstalled, with guards against a failed read marking everything as removed. `evidence.rs` adds older uninstalls from the Windows Installer event log (event 1034) and from UserAssist run records (ROT13-decoded).

**Ownership and exclusion rules.** `ownership.rs` treats a folder as owned if its name matches an installed app or publisher (exact or edit distance of 2), if an install, uninstaller or icon folder equals, contains or sits inside it, if it matches a Store package, or if it holds a running or auto-started executable. `exclusions.rs` never flags Microsoft and Windows folders, drivers, runtimes, game launchers, ASAO's own data, drive roots, or anything the user ignored. Developer caches (npm, pip, Go, NuGet and others) are treated as owned while the matching tool is on PATH. A folder with any file modified within the minimum age (default 30 days, set in Settings) is skipped. A folder with more than 250,000 entries is skipped as unverifiable. A folder containing a Microsoft-signed binary is excluded.

**Scoring.** `scoring.rs` gives points for the evidence: a removed-app match (8 for ASAO's history or the installer log, 6 for UserAssist), the app's former install folder (8), an exact name (6) or fuzzy name (3), sitting inside its publisher's folder (3), being directly in a root (2), being empty or holding only logs (2), nothing changed for a year (3), and a generic or very short name (-6). Program Files folders start at 7. A score of 12 or more is High, 7 or more is Medium, and anything else is Low. If no uninstalled app matches, High is capped at Medium. Each candidate carries a list of plain-language reasons shown in the UI.

**Grouping and sizing.** Results are grouped by the matched app, or by a kind (developer cache, game data, web app data, install remnant, caches and logs, app data) for unmatched folders. Low-confidence folders under 1 MB are only counted. Sizes are measured in the background and streamed to the page.

**Cleaning.** `cleaner.rs` accepts only paths from the latest scan. For each one it re-runs the ownership check, checks whether any program is using files inside (Windows Restart Manager, with a file-lock fallback), and then deletes with `SHFileOperationW`, to the Recycle Bin unless the user chose permanent deletion. The page defaults to a dry run that does everything except delete. Items under Program Files or ProgramData need administrator rights: if ASAO is not elevated, `residual/elevated.rs` writes a job file and relaunches itself with `ShellExecuteExW` and the `runas` verb. The helper does not trust the job; it rebuilds the context and re-verifies every item. A one-click "Clean empty folders" removes hidden empty folders in the user's own AppData. Only High-confidence items start ticked.

**Ignore list and logs.** Individual folders or whole apps can be ignored, and each change is audited and reversible. Deletions, dry runs and scans are logged as JSON lines under the residual data folder. A quiet background scan runs about 48 seconds after launch so the Storage suggestion has numbers; it never deletes anything.

### 8.3 Unused apps

**Usage tracking.** A background thread (`commands/apps.rs`) records which programs are running every 30 s and saves every 5 minutes to `app_usage.json` (capped at 20,000 entries). Last use is the newest of three sources: UserAssist launch records, ASAO's own monitor, and Windows Prefetch file times (readable only as administrator). The UI states the date tracking began and warns that terminal or background apps may show no record.

**Which apps appear.** `apps/scan.rs` lists registered and Store apps, and hides runtimes, drivers, SDKs, updates, most Microsoft components, hardware-vendor packages, running apps, apps in PATH folders (command-line tools), and anything on the ignore list. It also finds unregistered programs from run records and groups them by folder, and detects Steam and Epic games from their folder layouts. A row of preset buttons sets the threshold (default 90 days) that splits "unused" apps from apps with no record.

**Removal.** `RemovalMethod` is chosen per app: the app's own uninstaller (launched through the shell so its window and any UAC prompt appear), `msiexec /x {product code}`, Windows Settings, `Remove-AppxPackage` for Store apps, moving an unregistered app's folder to the Recycle Bin (after checks that nothing runs from it, no service or task references it, and it is not a broad or protected folder, followed by removal of its shortcuts), `steam://uninstall/<id>`, or opening the Epic library. After launching an uninstaller, `watch_for_removal` polls the registry for up to 20 minutes and, once the app is gone, records the removal so its leftovers score as "uninstalled". Every action starts from a click and a confirmation dialog.

### 8.4 Recycle Bin

`commands/recycle_bin.rs` reads totals with `SHQueryRecycleBinW` and lists items through a Shell.Application PowerShell script (original name, location, deletion date, size). Folders are measured separately. `RecycleBinView.tsx` supports search, sort by date, size or name, multi-select, and a confirmation before permanent deletion. Deletion accepts only paths of the exact form `X:\$Recycle.Bin\S-1-...\$R...`, removes the matching `$I` metadata file, and reports per-item failures. Restore is not built into ASAO; the view opens the Recycle Bin in Explorer for that.

---

## 8. Debloat

Debloat (`pages/DebloatPage.tsx`, `src-tauri/src/bloat/`, `commands/bloat.rs`) reviews preinstalled and unwanted software, background services and Windows settings, then applies the ticked changes with an undo trail. Its core rule is that ASAO only recommends what its data positively knows; unknown or needed items are shown for information and cannot be selected.

**Data sources.** Two sources are combined. Win11Debloat data (MIT licence, pinned commit, copied unchanged into `resources/win11debloat/`) supplies 162 apps, 104 tweaks and 90 registry files. ASAO's own `resources/bloatware-db.json` supplies 301 entries covering Windows services, OEM utilities, updaters and trialware. Both are compiled into the binary (`build.rs` embeds the `.reg` files), and a user override folder in `%APPDATA%` can replace them. ASAO never downloads these files. Win11Debloat entries decide for any Store app they list.

**Scan.** `scan_blocking` collects installed apps, services (`Win32_Service`), scheduled tasks outside `\Microsoft\`, startup entries (reusing the Startup scanner), and device context: manufacturer, antivirus state, whether the PC is managed by an organisation, Windows build, and whether games are installed. It reads Windows' own startup measurements from `StartupInfo` files when running as administrator, and samples background CPU and memory for 30 s. `scan.rs` then builds one row per app, attaches services, startup entries and tasks to their owning app by install folder, adds standalone rows for known services and startup entries, and sorts by impact. Rows are tabbed as Recommended, All apps, Services, Windows tweaks and Recent changes, with safety and category filters.

**Impact score.** `impact.rs` totals five parts to 0 to 100: startup (up to 30), background CPU (25), memory (20), disk space (15) and auto services plus frequent tasks (10). Each part carries a plain-words value shown as bars in the detail panel. 60 or more is High and 30 or more is Medium. All thresholds are in `thresholds.rs`.

**Safety rules.** `safety.rs` starts from the database rating (Safe, Usually safe, Caution, Not recommended, Protected, Not rated) and only ever tightens it: an always-kept list (Store, VC++, .NET, WebView2, drivers, firmware), packages Windows marks as non-removable, services that other services depend on, the active antivirus product, an app that is running now, one used in the last 30 days, and OEM tools on a managed PC. Only Safe and Usually safe items can be selected. The planner and the elevated helper both re-check this.

**What can be changed.** The executor (`executor.rs`) runs PowerShell and `reg.exe`. Startup entries are disabled with the `StartupApproved` switch. Scheduled tasks use `Disable-ScheduledTask`. Services are set to Manual or Disabled and stopped without `-Force`; they are never deleted. Store apps are removed with `Remove-AppxPackage`, optionally also for new users with `Remove-AppxProvisionedPackage`. Desktop apps run their own uninstaller (quiet when available) and the registry is polled to confirm removal. Windows tweaks import the Win11Debloat `.reg` file and then read the values back to confirm; categories that can stop security updates or change core behaviour (Windows Update, System, Optional Windows Features) are not offered. Pick-one tweak groups and preset buttons ("Xbox gaming apps", "PC maker apps") are supported.

**Plan, confirm, preview.** `planner.rs` orders actions (restore point, startup, tasks, services, uninstalls, provisioned removal, tweaks), rejects anything not allowed, and flags what cannot be undone. `BloatConfirmDialog.tsx` shows the plan, space freed, services stopped, and any "can't undo" warnings. A System Restore point is made first (`Checkpoint-Computer`); if none can be made, the run stops unless the user ticks "continue without a restore point". Dev builds default to preview mode, which runs the whole plan read-only and logs what it would do; release builds apply for real unless a dry run is forced.

**Elevation.** If ASAO is not already elevated, `elevated.rs` writes a job file and relaunches itself with `--asao-bloat-apply` through `ShellExecuteExW` with the `runas` verb. The helper rescans and re-plans on its own and acts only on what is still rated safe, so a tampered job file cannot widen the change. A declined UAC prompt changes nothing.

**Recent changes and undo.** `history.rs` stores the last 50 batches with the original state of each change. `RecentChanges.tsx` offers Undo for startup entries (original `StartupApproved` bytes restored), tasks, services (start type, delayed start and running state restored) and tweaks (original registry values or exported keys restored). Store app removals cannot be undone automatically, so the button opens the app's Microsoft Store page. Desktop app removals cannot be undone, and the UI points to the restore point. Undo marks the matching audit-log entry as restored.

**Report and follow-ups.** `BloatReportDialog.tsx` lists each action's result and log path, offers "Restart File Explorer" for taskbar and Start settings, and a "Find their leftovers" button that jumps to the Leftovers scan. `BloatDetails.tsx` explains each item (what it is, impact bars, safety checks, planned changes, what stops working, dependencies, how to undo, source of the rating) and has an Ask Cal button.

---

## 9. Audit log

Every change ASAO makes is recorded in the `audit_log` table of `asao.db` (`db/audit_log.rs`, `audit.rs`). `AuditLogPage.tsx` lists entries newest first with category, title, detail and time, with "Load older" paging. Recording is best effort and never blocks the change it describes. Entries come from startup toggles, Debloat changes, leftover and unused-app deletions, Recycle Bin purges, ignore-list edits, Cal actions, and restores themselves.

Each entry stores an `AuditUndo` payload as JSON, or a note explaining why it cannot be reversed. The variants are: restore a startup item (including a service's exact previous start type), undo a Debloat change (delegating to the Debloat history), restore a file or folder from the Recycle Bin (a Shell.Application `undelete` verb, checked afterwards), and add or remove an ignore-list entry. A Restore button is enabled only for reversible entries that have not already been restored. `audit_restore` runs on a blocking thread because a restore can raise a UAC prompt, and it writes its own non-reversible "restore" entry. Permanent deletions and Store or desktop uninstalls are logged with an honest note that ASAO cannot bring them back.

---

## 10. Cal assistant

Cal is a chat assistant that can inspect and manage the PC through the same tools the app uses. It is a React page (`pages/NyraChat.tsx`) talking over HTTP and Server-Sent Events to a local FastAPI service (`src-python/chatbot`, `127.0.0.1:18743`), which talks back to Rust through a local bridge.

**Model.** There is no bundled model. Cal calls any OpenAI-compatible endpoint with the user's own key (`langchain_openai.ChatOpenAI`, default `gpt-4o-mini`, 2 retries, 180 s timeout). `NyraSettingsDialog.tsx` stores the key, model name and optional endpoint in the browser's `localStorage` and sends them with each chat request; they are not uploaded to ASAO's servers.

**Agents.** `graph.py` builds a LangGraph orchestrator that answers simple requests with tools directly. For broad requests it publishes a plan with `update_plan` and delegates to four specialist agents exposed as tools: Process & Startup, Storage Management, Application Management and Cleanup. Each specialist is its own loop with a focused prompt and tool subset. Tool calls within one model response run in parallel. Step caps are 20 rounds for the orchestrator and 14 for a specialist; after the cap the model is forced to report without tools. History is trimmed to a 90,000 character budget, and orphaned tool calls from a stopped run are repaired before the next turn.

**Tools.** There are 34 system tools, all declared with `nyra_tool` (`tools/base.py`) and all executed by Rust:

| Group | Tools |
| --- | --- |
| Processes and system (5) | list, inspect, end a background task, system metrics, recommendations |
| Startup (5) | list, inspect, disable, enable, boot performance |
| Storage (18) | user folders, drives, overview, folder contents and details, file details, search by name, kind, extension, size and date, large files, large folders, duplicates (SHA-256), temporary files, file categories, unused files, open in Explorer, remove file, remove folder, clean temporary files, empty Recycle Bin |
| Unused apps (3) | list, detail, uninstall |
| Leftovers (3) | list, detail, remove |

**Rust bridge.** `bridge.rs` runs a `tiny_http` server on the first free port from 8766 on loopback only. Each launch generates a random token and writes the port and token to `nyra-bridge.json` in the app data folder. Requests need the `X-Asao-Token` header (compared in constant time), are refused if they carry an `Origin` header (so web pages cannot reach it), are limited to 2 MB, and run one thread each. `dispatch()` routes `POST /tool/<name>` to the existing command modules and to `commands/agent.rs`, which holds the agent-only operations (path details, folder summaries, search, duplicate detection, temp cleaning, delete, process termination). Long operations emit `AGENT_TOOL_PROGRESS` events tagged with an operation id so the chat shows progress next to the right tool call.

**Safety model.** Every tool has a risk level (read, change, destructive). Changes and destructive actions show a confirmation card and wait up to 15 minutes. A declined action tells the model not to retry. Danger is raised to "high" for permanent deletion, large sizes or counts, folders, and disabling an essential startup item. Deletions go to the Recycle Bin unless permanent deletion is requested. Python refuses to end critical processes by name list and by PID. Rust independently refuses protected paths (Windows, Program Files, drive roots, profile roots, ASAO's own data) and Windows-critical processes whatever the agent asks.

**Live feed.** `POST /chat/stream` streams `run`, `token`, `text_reset`, `activity`, `activity_update`, `activity_progress`, `plan` and `done` events. `ActivityFeed.tsx` renders agents, tools, the plan, progress lines and confirmation cards live, and `Markdown.tsx` renders answers. A turn can be stopped, and it continues and saves its result even if the window stops listening.

**Conversations.** `history.py` stores conversations and messages (including each turn's activity trace) in `nyra.db`, and LangGraph checkpoints in the same file through `AsyncSqliteSaver`. Chats stay on this PC. `ConversationList.tsx` supports rename and delete.

**Ask Cal buttons.** `AskNyraButton.tsx` appears in the details panels for processes, startup items, Debloat items, files, unused apps and leftovers. `services/ask-nyra.ts` builds a prompt from the item's data, starts a new conversation and opens the assistant. Every such prompt ends with an instruction to only explain, never to change anything.

**Availability.** The Python service starts only in development, from `scripts/dev.mjs`. Nothing bundles or launches it in a release build, so in a release build Cal shows "Agent offline".

---

## 11. Gaps and unfinished work

These items affect how the features above should be described.

- **`ssi/` is not built.** `src-tauri/src/ssi` (System Strain Index: a nine-factor weighted score with thermal, boot and storage inputs) has four files but no `mod.rs`, no `mod ssi` in `lib.rs`, and imports modules that do not exist. It is not a user-visible feature. The dashboard and widget use the older strain formula in section 4.
- **Scan cache is write-only.** Storage, startup, leftover and unused-app scans are saved to the `scan_runs` table, and the `cache_*` commands exist, but nothing reads them back. Results do not survive a restart.
- **Start with Windows does nothing.** The setting is saved but no autostart entry is created.
- **Python service is dev-only** (section 10).
- **Startup figures are estimates.** Boot delay and CPU numbers are fixed per source type, and the WPR trace is never parsed.
- **Leftover and idle wording.** Process recommendations quote uptime as idle time. The Storage page's fallback "Dormant User File" card claims a year of inactivity without checking.
- **Dead code.** `AIInsight.tsx`, `ProcessAttention.tsx`, `SystemStrainPanel.tsx`, `services/process-analysis.ts`, the empty `dashboard/chart` and `dashboard/strain` folders, and the unused `telemetry.rs` schema are not used.
- **Network throughput** is collected (`collector/network.rs`) but the Dashboard does not display it.
- **`README.md` is out of date.** It still describes five dashboard metric cards, a single-threaded storage walk, an unused SQLite schema, a crashing Settings page, and omits Debloat, Audit log, Leftovers, Unused apps, Recycle Bin and thermal sensors. `ARCHITECTURE_AND_ENGINE.md` and the project report describe some behaviour the code does not have.
