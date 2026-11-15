# Cal agent: capabilities and use cases

Source studied: `src-python/chatbot/` (graph, prompts, run context, history, all five tool modules) and the operation table in `src-tauri/src/bridge.rs`. Every Rust bridge operation is used by at least one Python tool, so the list below covers everything Cal can reach today.

---

## 1. How the agent is built

- **Orchestrator ("Cal")** is a LangGraph loop that holds **all 34 system tools**, plus **4 specialist delegates** and `update_plan`. It may use up to 20 tool rounds per turn.
- **Specialists** are separate agent loops started through `delegate_to_*`. Each gets a focused prompt, a subset of tools, and up to 14 rounds:

| Specialist | Tools it gets |
|---|---|
| Process & Startup | 5 process tools + 5 startup tools |
| Storage | all 18 storage tools |
| Applications | 3 app tools + `get_file_details`, `get_folder_details` |
| Cleanup | 3 leftover tools + `get_temporary_files`, `clean_temporary_files`, `empty_recycle_bin`, `get_file_details`, `remove_file`, `remove_folder` |

- **Parallelism:** every tool call in one model response runs at the same time. That includes several specialists at once.
- **Memory:** a SQLite checkpointer stores each conversation, so follow-ups like "delete those" or "the second one" resolve against earlier results.
- **Safety layer:** each change goes through a confirmation card that lists the items and waits up to 15 minutes. If the user declines, the agent is told not to retry. Protected processes, startup sources and paths are refused in code, whatever the model asks for.
- **Live UX:** an activity tree, progress lines, a plan panel, a Stop button, and saved transcripts that can be renamed or deleted.
- **Model:** any OpenAI-compatible endpoint through `base_url`. The default is `gpt-4o-mini`.
- **Voice** (`src-python/chatbot/voice.py`, `src/stores/voice-store.ts`): the user talks to Cal with the mic button in the composer or, when Settings > Cal Voice > "Hey Cal" is on, by saying "Hey Cal" on any page while ASAO is open.
  - The service reads the microphone. The wake word and end of speech are detected offline with Vosk (`vosk-model-small-en-us-0.15`, about 40 MB, downloaded on first use). Audio leaves the PC only after the wake word or a mic press.
  - The request is transcribed with `gpt-transcribe` (falls back to `gpt-4o-mini-transcribe`, then to the offline Vosk text) and sent as a normal chat turn. The written answer is unchanged.
  - For spoken requests, `/voice/reply` then produces a separate spoken answer: `gpt-realtime-2.1-mini` reads the question and the written answer and says a short, Markdown-free version, streamed as 24 kHz PCM. With the "Windows voice" option or a non-OpenAI endpoint, the chat model writes the spoken text and the Windows voice reads it.
  - Saying "Hey Cal" while Cal speaks stops the speech. "Hey Cal, stop" while a turn runs stops the turn. A chime plays when a spoken request needs an approval; approvals are still given on the card.

---

## 2. Tool inventory (34 system tools)

### Processes and system load (5)
| Tool | What it gives | Risk |
|---|---|---|
| `get_processes_list` | Processes sorted by impact, CPU, memory, disk, network or name. Filters: name, category (windows-core, drivers, gaming, development, productivity, communication, browser, unknown), background-only. Optional grouping by app. Includes system totals. | read |
| `get_process` | One PID, or all instances of a name: exe path, publisher, threads, sustained CPU, running time, parent and children, whether it can be ended | read |
| `end_background_task` | Ends processes by PID list or by name (all instances). Refuses critical processes and reports approximate memory freed. | destructive |
| `get_system_metrics` | CPU, RAM, GPU, disk and network load, strain %, background load %, foreground app, battery (percent, state, health, time left, saver) | read |
| `get_recommendations` | ASAO's rule-based tips for processes, startup and storage | read |

### Startup and boot (5)
| Tool | What it gives | Risk |
|---|---|---|
| `get_startup_list` | Run keys, scheduled tasks and services (optional) with impact, usage, keep/investigate/disable advice. Filters: status, impact, recommendation, name. | read |
| `get_startup` | Command, registry key or task path, boot CPU and disk cost, what disabling does, how to restore it, whether it can be changed | read |
| `disable_Autostart` / `enable_Autostart` | Toggles one entry, reversibly | change |
| `get_boot_performance` | Last boot, uptime, estimated startup delay, boot phases, RAM used by startup apps | read |

### Storage: reading (14)
`get_user_folders`, `get_drives_list`, `get_storage_overview` (drive scan with categories, insights and reclaimable space), `get_folder_contents`, `get_folder_details` (recursive breakdown by kind and extension, largest items, files untouched for a year), `search_files`, `get_file_details` (importance, explanation, protected or not), `get_large_files`, `get_large_folders`, `get_duplicate_files` (BLAKE3 hashes, with sampled matching for files over 64 MB), `get_temporary_files`, `get_file_categories`, `get_unused_files`, `open_in_explorer`.

`search_files` is the most flexible tool. It combines name terms (any match, separators ignored), full-path matching, extensions, 12 file kinds, min and max size, modified older than or within N days, not accessed for N days, folder-level matches, max depth, 5 sort orders, and up to 1000 results.

### Storage: deleting (4)
`remove_file`, `remove_folder` (Recycle Bin by default, permanent on request, up to 5000 paths, protected paths skipped), `clean_temporary_files` (by location id, keeps files in use or changed recently), `empty_recycle_bin`.

### Applications (3)
`get_unused_app_list` (desktop, Store, Steam, Epic and unregistered apps, with last use, install date, size and removal method), `get_unused_apps_detail`, `uninstall_app` (runs the app's own uninstaller, Windows Installer, Store removal, Steam or Epic, or moves the folder to the Recycle Bin, with an alternative method as fallback).

### Leftovers of uninstalled apps (3)
`get_leftovers_list` (grouped by app, with confidence and category: install-remnant, cache, logs, app-data), `get_leftover_detail` (the evidence and reasons), `remove_leftovers`.

---

## 3. Use cases by area

Each use case shows a sample request and the tool chain Cal would run. `A ∥ B` means A and B run in parallel.

### A. Performance and "why is my PC slow?"
| # | User says | Tool chain |
|---|---|---|
| A1 | "Why is my PC slow right now?" | `get_system_metrics ∥ get_processes_list(sort=impact)` → `get_process` on the top offenders → explain, and offer to end them |
| A2 | "What's eating my CPU / RAM / disk / internet?" | `get_processes_list(sort=cpu/memory/disk/network)` |
| A3 | "How much RAM is Chrome using in total?" | `get_process(name=chrome.exe)` or `get_processes_list(group_by_name)` |
| A4 | "Which apps are hungriest, counting all their helper processes?" | `get_processes_list(group_by_name, sort=memory)` |
| A5 | "Something in the background keeps my fan loud" | `get_processes_list(background_only, sort=cpu)` → `get_process` (sustained CPU, running time) |
| A6 | "Close Discord / kill all Teams processes" | `end_background_task(name=…)` |
| A7 | "Free up RAM before I play" | `get_system_metrics ∥ get_processes_list(background_only, sort=memory)` → `end_background_task(pids)` → `get_system_metrics` to show before and after |
| A8 | "Which browser is using the most?" / "What dev tools are running?" | `get_processes_list(category=browser/development, group_by_name)` |
| A9 | "What launched this process?" | `get_process` (parent and children tree) |
| A10 | "What does ASAO itself suggest?" | `get_recommendations` |
| A11 | "What app am I in / how many processes are running?" | `get_system_metrics` (foreground app, process counts) |

### B. Process investigation and security triage
| # | User says | Tool chain |
|---|---|---|
| B1 | "What is `xyz.exe`? Is it safe?" | `get_process` (path, publisher, canEnd) → `get_file_details(exe path)` (category, importance, explanation) ∥ `get_startup_list(name_contains)` (does it auto-start?) |
| B2 | "Is anything suspicious running?" | `get_processes_list(category=unknown)` → `get_process` on each → flag unknown publishers running from Temp or Downloads (the prompt says to flag these without calling them malware) → `get_startup_list` to check if they persist across reboots |
| B3 | "Stop this thing for good" | `end_background_task` + `disable_Autostart` for the matching startup entry |
| B4 | "Why can't you end svchost?" | `get_process` → `cannotEndReason` |

### C. Startup and boot
| # | User says | Tool chain |
|---|---|---|
| C1 | "Why does my PC boot slowly?" | `get_boot_performance ∥ get_startup_list(status=enabled, impact=high)` → `get_startup` per item → recommend, or disable if asked |
| C2 | "Disable everything ASAO recommends disabling" | `get_startup_list(recommendation=disable)` → one `disable_Autostart` per item, all in parallel (one confirmation card each) |
| C3 | "What happens if I turn off X, and how do I undo it?" | `get_startup` (disableConsequences, restoreMethod) |
| C4 | "Turn Spotify back on at startup" | `get_startup_list(status=disabled, name_contains)` → `enable_Autostart` |
| C5 | "Which startup apps do I never actually use?" | `get_startup_list` (usage frequency field) |
| C6 | "Show me startup services too" | `get_startup_list(include_services=true)` |
| C7 | "When did I last restart? Should I?" | `get_boot_performance` (uptime) ∥ `get_system_metrics` |
| C8 | "Is this startup entry broken?" | `get_startup` → `get_file_details(executablePath)` → `exists=false` means it points to a missing file → disable it |
| C9 | "How much RAM do my startup apps cost me?" | `get_boot_performance` (memoryUsedByStartupApps) |

### D. Storage analysis (read-only)
| # | User says | Tool chain |
|---|---|---|
| D1 | "Why is my C: drive full?" | `get_drives_list ∥ get_storage_overview` → `get_large_folders(path)` drill-down → `get_folder_details` |
| D2 | "How much space is left on all my drives?" | `get_drives_list` |
| D3 | "What's taking space in Downloads / Desktop / OneDrive?" | `get_user_folders` → `get_folder_details` or `get_folder_contents` |
| D4 | "What kinds of files fill my D: drive?" | `get_file_categories(drive)` or `get_file_categories(path)` |
| D5 | "Find my biggest videos / all ISOs / all installers" | `search_files(kinds=[video] or extensions=[iso,exe,msi], sort=size)` |
| D6 | "Which files haven't I touched in a year?" | `get_unused_files` or `search_files(not_accessed_for_days)` |
| D7 | "What was added this week? What's suddenly filling my disk?" | `search_files(root='C:\\', modified_within_days=7, sort=size)` |
| D8 | "Find everything related to Coldplay / my old job / Project X" | expand into name variants → `search_files(name_terms, include_folders, match_full_path)` → filter out false positives and say why |
| D9 | "Where is my file called 'tax 2023'?" | `search_files(root=drive, name_terms)` |
| D10 | "Do I have duplicate photos?" | `get_user_folders` → `get_duplicate_files(Pictures, kinds=[image])` |
| D11 | "Is it safe to delete this folder?" | `get_file_details` (importance, explanation, protectedReason) |
| D12 | "How many photos do I have, and how big is my music?" | `get_folder_details` (byKind) or `search_files(kinds)` totals |
| D13 | "Show it to me" | `open_in_explorer` |
| D14 | "Find tiny or empty-ish files" | `search_files(max_size_mb=…)` |
| D15 | "Only look at the top level" | `search_files(max_depth=1)` |

### E. Storage cleanup (destructive, always confirmed)
| # | User says | Tool chain |
|---|---|---|
| E1 | "Clean temp files and caches" | `get_temporary_files` → `clean_temporary_files(ids marked 'safe', min_age_hours=24)` |
| E2 | "Empty the Recycle Bin" | `empty_recycle_bin` |
| E3 | "Delete old installers in Downloads older than 3 months" | `get_user_folders` → `search_files(extensions=[exe,msi,zip], modified_older_than_days=90)` → `remove_file` |
| E4 | "Remove duplicates but keep the originals" | `get_duplicate_files` → if any groups are unverified, call again with `confirm_large=true` → `remove_file(duplicates)` (the oldest copy is kept) |
| E5 | "Delete everything related to X" | D8 → `remove_file` ∥ `remove_folder` |
| E6 | "Permanently delete these" | `remove_file(permanent=true)` |
| E7 | "Delete the 10 largest videos I haven't watched in a year" | `search_files(kinds=[video], not_accessed_for_days=365, sort=size, limit=10)` → `remove_file` |
| E8 | "Clean up old screen recordings / screenshots" | `search_files(name_terms=[screenshot, screen recording…], kinds)` → `remove_file` |
| E9 | Follow-up: "delete the second one" / "delete all of those" | uses the checkpointed history → `remove_file` |

### F. Applications
| # | User says | Tool chain |
|---|---|---|
| F1 | "Which apps haven't I used in 6 months?" | `get_unused_app_list(min_days_unused=180)` |
| F2 | "How big is X, where is it, and when did I last use it?" | `get_unused_apps_detail` (measures the install folder if its size is unknown) |
| F3 | "How would removing X work?" | `get_unused_apps_detail` (whatRemovalDoes, alternativeRemoval) |
| F4 | "Uninstall the games I don't play" | `get_unused_app_list` → filter Steam and Epic → `uninstall_app` per game |
| F5 | "The uninstaller failed" | `uninstall_app(use_alternative=true)` |
| F6 | "Which unused apps take the most space?" | `get_unused_app_list` (sorted by last use, then size) |

### G. Leftovers of uninstalled apps
| # | User says | Tool chain |
|---|---|---|
| G1 | "Clean up what uninstalled apps left behind" | `get_leftovers_list(min_confidence=high)` → `remove_leftovers` |
| G2 | "What did Adobe leave on my PC?" | `get_leftovers_list(app_name=Adobe)` → `get_leftover_detail` |
| G3 | "Why do you think this folder is a leftover?" | `get_leftover_detail(path)` (reasons, matched app, score) |
| G4 | "Include the uncertain ones" | `get_leftovers_list(min_confidence=low)` |

---

## 4. Cross-area combinations

These requests need tools from several areas. The orchestrator handles them, either by calling the tools directly or by delegating to several specialists in parallel and merging their reports.

| # | Scenario | How Cal combines tools |
|---|---|---|
| X1 | **Full system health check** | `update_plan` → all 4 specialists in parallel (load and startup, drive analysis, unused apps, temp and leftovers) → one combined report |
| X2 | **"Speed up my PC and free up space"** | plan → Process & Startup agent (heavy background apps, startup items to disable) ∥ Storage agent ∥ Cleanup agent ∥ App agent → act on what the user confirms |
| X3 | **"Free 20 GB on C:"** | `get_drives_list` → gather sources in parallel: temp and caches, Recycle Bin, leftovers, duplicates, large old files, unused apps → rank by size and safety → clean the safe ones first until the target is met, and report progress against the target |
| X4 | **Complete app removal** | `uninstall_app` → `get_leftovers_list(rescan=true, app_name)` → `remove_leftovers` ∥ `get_startup_list(name_contains)` → disable any leftover autostart ∥ `get_process(name)` → end it if still running |
| X5 | **Unused apps that still cost you** | `get_unused_app_list ∥ get_startup_list ∥ get_processes_list` → cross-reference names → "you never open X, but it starts at boot and uses 300 MB" → disable or uninstall |
| X6 | **Unknown process from start to finish** | `get_process` → `get_file_details(exe)` → `get_startup_list` → `open_in_explorer(exe)` → `end_background_task` + `disable_Autostart` |
| X7 | **"Battery drains fast"** | `get_system_metrics` (battery health, state, time left) ∥ `get_processes_list(background_only, sort=impact)` ∥ `get_startup_list(impact=high)` → end or disable items |
| X8 | **"Disk is always at 100%"** | `get_processes_list(sort=disk)` ∥ `search_files(modified_within_days=1, sort=size)` → find what is writing and what it creates |
| X9 | **Gaming or presentation prep** | `get_system_metrics` → `get_processes_list(background_only)` minus the gaming category → `end_background_task` → `get_system_metrics` again to show the gain |
| X10 | **"Big AppData folder, is it junk?"** | `get_user_folders` → `get_large_folders(AppData)` → `get_leftover_detail(path)` ∥ `get_unused_app_list(name_contains)` → decide between an orphaned leftover and data from an app still installed |
| X11 | **"Is my Steam library full of games I don't play?"** | `search_files(name_terms=[steamapps], include_folders)` or `get_folder_details` ∥ `get_unused_app_list` (filter Steam) → `uninstall_app` |
| X12 | **Developer disk cleanup** | `search_files(name_terms=[node_modules, target, .gradle, __pycache__, venv], include_folders, not_accessed_for_days=90)` ∥ `get_temporary_files` (developer caches) → `remove_folder` ∥ `clean_temporary_files` |
| X13 | **Broken startup entries** | `get_startup_list` → `get_file_details` on each executable path, in parallel → disable the ones whose file is missing |
| X14 | **Before and after report** | `get_drives_list` / `get_system_metrics` before → actions → same tools after → "freed 14.2 GB, RAM went from 87% to 61%" |
| X15 | **Recommendation-driven fixes** | `get_recommendations` → each item carries a PID, startup id or path → the matching action tool |

---

## 5. What Cal cannot do today

These are limits in the code, worth knowing when you plan features or set user expectations.

**File operations**
- It searches names and paths only. It cannot read file contents or look inside images. The prompt makes Cal say so.
- It can only delete. It cannot move, copy, rename, compress or organize files, so a request like "sort my Downloads into folders" is out of reach.
- It can empty the Recycle Bin, but it cannot list the bin's contents or restore anything.

**Apps**
- `uninstall_app` only works on apps in the **unused** list (`find_app` looks only in `unused_apps()`). "Uninstall Chrome" fails if Chrome was used recently.

**Processes and system**
- It can only end processes. It cannot suspend, restart, launch, or change priority or CPU affinity.
- It has no per-process GPU data, no temperatures, no network connections or ports, and no power plans.

**ASAO features with no agent tool**
- Bloatware and tweaks (`components/bloat/*`), the temperature panel, and the WPR boot trace have no bridge operation, so Cal cannot use them.

**General**
- Cal works only when the user asks. It cannot watch the system or schedule recurring cleanups.
- Startup toggles take one id per call, so "disable 8 items" shows 8 confirmation cards.

---

## 6. Gaps found in the code

1. **`get_user_folders` is missing from three specialists.** The shared prompt tells every agent to "Use get_user_folders to resolve Downloads, Desktop…", but only the orchestrator and the Storage agent have that tool. The Process & Startup, Applications and Cleanup agents will either guess paths or fail.
2. **The Cleanup agent can delete files but cannot search for them.** It has `remove_file` and `remove_folder` but no `search_files`, so it can only delete paths it got from the temp or leftover tools or from the task text.
3. **The App agent has no process or startup tools.** Cases like X5 work only when the orchestrator does the cross-referencing itself.
4. **The leftover scan can be stale right after an uninstall.** `get_leftovers_list` defaults to ASAO's last scan, so leftovers of an app removed moments ago are missed unless the model passes `rescan=true`. No prompt tells it to.
