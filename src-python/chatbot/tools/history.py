"""Scan history: what changed between an earlier scan and the newest one.

ASAO saves every Storage, Startup, Unused apps and Leftovers scan. The comparison itself runs
in Rust (`history.compare`, see src-tauri/src/db/scan_diff.rs) so only a small summary of
changes reaches the model. Live load (RAM, CPU, processes) is never compared: it depends on
what the user is doing at the moment of each scan.
"""

import asyncio
from datetime import datetime
from typing import Any, Literal

from pydantic import BaseModel, Field

from ..formatting import clamp, human_bytes, now_ms, plural
from .apps import unused_apps
from .base import Call, Result, nyra_tool
from .leftovers import leftover_result
from .startup import startup_items
from .storage import drive_snapshot

Area = Literal["storage", "startup", "apps", "leftovers"]
KIND: dict[str, str] = {"storage": "storage", "startup": "startup", "apps": "unused-apps", "leftovers": "leftover"}
AREA_OF_KIND = {kind: area for area, kind in KIND.items()}
LABEL = {"storage": "storage", "startup": "startup apps", "apps": "unused apps", "leftovers": "leftovers"}

# The newest saved scan is refreshed first when it is older than this, so "now" is now.
FRESH_MS = {"startup": 5 * 60_000, "storage": 30 * 60_000, "apps": 30 * 60_000, "leftovers": 30 * 60_000}


def local_time(ms: int | float | None) -> str | None:
    if not ms:
        return None
    try:
        return datetime.fromtimestamp(ms / 1000).strftime("%Y-%m-%d %H:%M")
    except (OverflowError, OSError, ValueError):
        return None


def signed_bytes(n: int | float) -> str:
    if not n:
        return "no change"
    return ("+" if n > 0 else "-") + human_bytes(abs(n))


def humanize(value: Any) -> Any:
    """`fooBytes` -> readable `foo` size (signed for changes); epoch-ms `…At` -> local time."""
    if isinstance(value, dict):
        out: dict[str, Any] = {}
        for key, v in value.items():
            if key.endswith("Bytes") and (v is None or isinstance(v, (int, float))):
                base = key[:-5] or "size"
                out[base] = None if v is None else signed_bytes(v) if base == "change" else human_bytes(v)
            elif (key == "at" or key.endswith("At")) and isinstance(v, (int, float)):
                out[key] = local_time(v)
            else:
                out[key] = humanize(v)
        return out
    if isinstance(value, list):
        return [humanize(v) for v in value]
    return value


async def rescan(area: str, drive: str | None, call: Call) -> None:
    if area == "startup":
        await startup_items(call, refresh=True)
    elif area == "storage":
        await drive_snapshot(call, drive, True)
    elif area == "apps":
        await unused_apps(call, True)
    else:
        await leftover_result(call, True)


class CompareArgs(BaseModel):
    area: Literal["all", "storage", "startup", "apps", "leftovers"] = Field(
        description="What to compare. 'all' compares storage, startup apps, unused apps and leftovers together."
    )
    drive: str | None = Field(None, description="Storage only: drive such as 'D:'. Default: the system drive.")
    days_ago: int | None = Field(
        None,
        description="Compare with the saved scan closest to this many days ago (for 'since last week' use 7). Default: the previous check.",
    )
    baseline_run_id: int | None = Field(None, description="Compare with this saved scan (run id from get_scan_history). One area only.")
    rescan: bool | None = Field(
        None,
        description="True: scan again first. False: use the newest saved scan as it is. Default: scan again only if the newest saved scan is not recent.",
    )


async def compare_area(call: Call, area: str, a: CompareArgs, max_listed: int) -> dict[str, Any]:
    drive = a.drive if area == "storage" else None
    args = {
        "kind": KIND[area],
        "drive": drive,
        "daysAgo": a.days_ago,
        "baselineRunId": a.baseline_run_id,
        "maxListed": max_listed,
    }
    note = None
    if a.rescan is not True:
        result = await call.bridge("history.compare", args)
        current = result.get("current") or {}
        stale = not current or now_ms() - (current.get("scannedAt") or 0) > FRESH_MS[area]
        if a.rescan is False or not stale:
            return humanize(result)
    call.progress(f"Scanning {LABEL[area]} again to compare it with the earlier scan")
    try:
        await rescan(area, drive, call)
    except Exception as exc:  # compare what is saved, and say so
        note = f"Could not scan {LABEL[area]} again ({exc}); compared the newest saved scan instead."
    result = humanize(await call.bridge("history.compare", args))
    if note:
        result["note"] = note
    return result


def area_summary(area: str, r: Any) -> str:
    if isinstance(r, BaseException):
        return f"{LABEL[area]}: failed"
    if not r.get("hasBaseline"):
        return f"{LABEL[area]}: no earlier scan"
    v = (r.get("changes") or {}).get("verdict") or {}
    return f"{LABEL[area]}: {v.get('betterChanges', 0)} better, {v.get('worseChanges', 0)} worse"


@nyra_tool(
    name="compare_with_previous_scan",
    description=(
        "What changed since an earlier check: compares the newest scan of storage, startup apps, unused apps or "
        "leftovers (or all four) with a saved earlier scan. Each change is marked better, worse or neutral, and "
        "changes made with ASAO in between are listed. Rescans first when the newest saved scan is not recent."
    ),
    args=CompareArgs,
    label=lambda a: "Comparing with your previous scans" if a.area == "all" else f"Comparing {LABEL[a.area]} with the previous scan",
)
async def compare_with_previous_scan(a: CompareArgs, call: Call) -> Result:
    areas = list(KIND) if a.area == "all" else [a.area]
    if a.baseline_run_id is not None and len(areas) > 1:
        return Result({"error": "baseline_run_id works with one area at a time."}, "Pick one area", "error")
    max_listed = 8 if len(areas) > 1 else 15
    results = await asyncio.gather(*(compare_area(call, area, a, max_listed) for area in areas), return_exceptions=True)
    data: dict[str, Any] = {}
    for area, r in zip(areas, results):
        if isinstance(r, BaseException) and not isinstance(r, Exception):
            raise r  # the user pressed Stop
        data[area] = {"error": str(r) or r.__class__.__name__} if isinstance(r, Exception) else r
    summary = "; ".join(area_summary(area, r) for area, r in zip(areas, results))
    return Result(data[areas[0]] if len(areas) == 1 else data, summary)


class HistoryArgs(BaseModel):
    area: Literal["all", "storage", "startup", "apps", "leftovers"] = "all"
    limit: int = 20


@nyra_tool(
    name="get_scan_history",
    description=(
        "List the earlier scans ASAO has saved (storage, startup apps, unused apps, leftovers) with their dates and "
        "run ids. Use it for 'when did I last scan' or to pick a specific earlier scan for compare_with_previous_scan."
    ),
    args=HistoryArgs,
    label=lambda a: "Reading scan history",
)
async def get_scan_history(a: HistoryArgs, call: Call) -> Result:
    kind = None if a.area == "all" else KIND[a.area]
    runs = await call.bridge("history.list", {"kind": kind, "limit": clamp(a.limit, 20, 1, 100)})
    rows = [
        {
            "runId": r["id"],
            "area": AREA_OF_KIND.get(r["kind"], r["kind"]),
            "drive": r.get("scope") or None,
            "scannedAt": local_time(r.get("startedAt")),
            "items": r.get("itemCount"),
        }
        for r in runs
    ]
    return Result(
        {"runs": rows, "kept": "The 10 newest scans of each area, plus the last scan of each day for 60 days."},
        plural(len(rows), "saved scan"),
    )


TOOLS = [compare_with_previous_scan, get_scan_history]
