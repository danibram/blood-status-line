import json
import os
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RUST = ROOT / "reference/rust/target/release/cc-status-line"
BLOOD = ROOT / "build/blood-status-line"
URI = "ui://cc-status-line/footer"
MCP = ["--codex", "--mcp"]


def example(name):
    return json.loads((ROOT / "tests" / "data" / f"{name}.json").read_text())


def encode(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode() + b"\n"


def resource(state, ident=1):
    meta = {"com.openai/codex-statusline-state": state}
    return {"jsonrpc": "2.0", "id": ident, "method": "resources/read",
            "params": {"uri": URI, "_meta": meta}}


class Fixture:
    def __init__(self, path):
        self.home = Path(path).resolve()
        self.repo = self.home / "work" / "demo"
        self.repo.mkdir(parents=True)
        self.codex = self.home / ".codex"
        self.sessions = self.codex / "sessions/2026/01"
        self.sessions.mkdir(parents=True)
        self.projects = self.home / ".claude/projects"
        self.projects.mkdir(parents=True)
        self.env = {"HOME": str(self.home), "PATH": os.environ["PATH"],
                    "GIT_CONFIG_NOSYSTEM": "1", "LC_ALL": "C"}
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.name", "Test")
        self.git("config", "user.email", "test@example.org")
        self.git("commit", "-qm", "Base", "--allow-empty")
        self.git("branch", "base")
        self.git("branch", "--set-upstream-to=base")
        self.git("commit", "-qm", "Local", "--allow-empty")
        (self.repo / "new").write_text("new file\n")
        self.cache = self.codex / "cc-status-line.json"
        self.cache.write_bytes(encode([[10080, 90, None], [300, 10.5, None]]))

    def git(self, *args):
        return subprocess.check_output(["git", *args], env=self.env, cwd=self.repo)

    def rollout(self, ident, cwd, turns=1, **meta):
        path = self.sessions / f"rollout-2026-{ident}.jsonl"
        header = {"type": "session_meta", "payload": {"id": ident, "cwd": str(cwd), **meta}}
        turn = {"type": "turn_context", "payload": {"model": "gpt-6-luna", "effort": "max"}}
        usage = {"type": "event_msg", "payload": {"type": "token_count",
                 "info": {"last_token_usage": {"total_tokens": 37}, "model_context_window": 100},
                 "rate_limits": {"limit_id": "codex", "primary": {"window_minutes": 10080, "used_percent": 72}}}}
        skip = {"type": "response_item", "payload": {"text": "a" * 2048}}
        partial = {"type": "event_msg", "payload": {"type": "token_count", "info": None}}
        block = encode(turn) + encode(skip) + encode(usage)
        path.write_bytes(encode(header) + block * turns + encode(partial) + b'{"type":')
        return path
