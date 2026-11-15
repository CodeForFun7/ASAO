"""Paths and defaults for the Cal agent service."""

import os
from pathlib import Path

# Server secrets such as TAVILY_API_KEY live in the project's .env file (or the real
# environment, which wins). Read once at import, before anything asks for them.
ENV_FILE = Path(os.environ.get("ASAO_ENV_FILE") or Path(__file__).resolve().parents[2] / ".env")


def load_env_file(path: Path = ENV_FILE) -> None:
    """Minimal .env reader: KEY=value lines, # comments, optional quotes. Never overrides."""
    try:
        lines = path.read_text(encoding="utf-8-sig").splitlines()
    except OSError:
        return
    for line in lines:
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, value = line.removeprefix("export ").split("=", 1)
        key, value = key.strip(), value.strip()
        if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
            value = value[1:-1]
        if key and value and key not in os.environ:
            os.environ[key] = value


load_env_file()

# Tauri's app data folder for identifier com.asao.app (see src-tauri/tauri.conf.json).
APP_IDENTIFIER = "com.asao.app"


def app_data_dir() -> Path:
    override = os.environ.get("ASAO_APP_DATA_DIR")
    if override:
        return Path(override)
    base = os.environ.get("APPDATA") or str(Path.home() / "AppData" / "Roaming")
    return Path(base) / APP_IDENTIFIER


def bridge_file() -> Path:
    """Written by the Rust app at launch: {"port": ..., "token": ...}."""
    return Path(os.environ.get("ASAO_BRIDGE_FILE") or app_data_dir() / "nyra-bridge.json")


def database_file() -> Path:
    """Conversation history and LangGraph checkpoints."""
    path = Path(os.environ.get("NYRA_DB_FILE") or app_data_dir() / "nyra.db")
    path.parent.mkdir(parents=True, exist_ok=True)
    return path


DEFAULT_MODEL = "gpt-4o-mini"

# Orchestrator and sub-agent tool rounds before they must answer.
ORCHESTRATOR_MAX_ROUNDS = 20
SPECIALIST_MAX_ROUNDS = 14

# Longest tool result passed back to the model, in characters.
MAX_TOOL_RESULT_CHARS = 14_000

# How long a confirmation card waits for the user before counting as declined.
CONFIRMATION_TIMEOUT_SECONDS = 15 * 60
