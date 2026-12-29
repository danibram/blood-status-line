import json
import os
import re
import select
import subprocess
import tempfile
import time
from datetime import datetime, timezone

from fixtures import BLOOD, MCP, ROOT, RUST, URI, Fixture, encode, example, resource


def invoke(exe, fx, args, data, env):
    p = subprocess.run([exe, *args], input=data, capture_output=True, timeout=8,
                       cwd=fx.repo, env=fx.env | env)
    return p.returncode, p.stdout, p.stderr


def demo(name):
    return json.loads(subprocess.check_output([ROOT / "examples" / name], timeout=5))


def cli(fx):
    count = 0

    def compare(args, data=b"", expect=None, code=0, **env):
        nonlocal count
        if not isinstance(data, bytes):
            data = encode(data)
        rust, blood = [invoke(exe, fx, args, data, env) for exe in (RUST, BLOOD)]
        if code or "--help" in args:
            rust = (rust[0], *(s.replace(b"cc-status-line", b"blood-status-line") for s in rust[1:]))
        assert rust[0] == code and rust == blood, (args, data[:500], rust, blood)
        if expect:
            assert expect.encode() in blood[1], blood
        count += 1
        return blood[1].decode()

    for name, resets, percentages in [
        ("claude", ["2h48", "5d1h"], ["86%", "25%", "20%"]),
        ("codex", ["6d8h"], ["23%", "49%"]),
    ]:
        line = compare(["--" + name], demo(name))
        assert re.findall(r"\d+%", line) == percentages, line
        markers = re.findall(r"\x1b\[1;97;48;5;\d+m│", line)
        assert len(markers) == len(resets), f"{name}: expected {len(resets)} white markers, got {len(markers)}"
        assert re.findall(r"↻([0-9dh]+)", line) == resets, line
        assert ("5h\x1b" in line) == (name == "claude"), line

    compare(["--help"])
    for args in [["--mcp"], ["--codex", "--claude"], ["--invalid"], MCP + ["x"]]:
        compare(args, code=2)
    for data in (b"", b"{", b"null", {}, example("claude")):
        compare([], data)
    claude = example("claude")
    claude.update(cwd=str(fx.repo), worktree={"name": "fix/42"})
    compare(["--claude"], claude, "⎇ main ±1 ⇡1")
    for pct in [-10, 0, 0.1, 3.125, 12.5, 59.9, 60, 84.9, 85, 99.5, 100, 120]:
        claude["context_window"]["used_percentage"] = pct
        claude["cost"]["total_cost_usd"] = pct / 10
        compare(["--claude"], claude)
    compare(["--claude"], {"model": "Sonnet 4.5", "workspace": {"current_dir": "/"}}, "S45 /")
    compare(["--claude"], {}, "H45", CLAUDE_MODEL="Haiku 4.5")
    compare(["--codex"], claude, "Codex ", ANTHROPIC_MODEL="gpt-6.2-sol")
    compare(["--codex"], b"", "Codex ")
    compare(["--codex"], b"{", "Codex ")
    compare(["--codex"], b"", "S62", ANTHROPIC_MODEL="gpt-6.2-sol")
    state = example("codex")
    compare(["--codex"], json.dumps(state, indent=2).encode(), "A63H")
    state["thread"]["workspace"] = {"cwd": str(fx.repo)}
    for name in ("gpt-6.3-astra-fast", "Sol 6.2", "GPT-6.1 Terra", "gpt-6-luna",
                 "Custom Fast", "astra-6..0", "custom\n\x1b猫", ""):
        state["thread"]["model"]["id"] = name
        compare(["--codex"], state)
    fx.git("checkout", "-qb", "feat/short")
    sub = fx.repo / "café" / "数字"
    sub.mkdir(parents=True)
    (sub / "local").touch()
    compare(["--claude"], {**claude, "cwd": str(sub)}, "⎇ short ±1")
    tree = fx.home / "tree"
    fx.git("worktree", "add", "-q", "--detach", str(tree))
    compare(["--claude"], {**claude, "cwd": str(tree)}, "⎇ " + fx.git("rev-parse", "HEAD").decode()[:7])
    fx.rollout("active", fx.repo)
    fx.rollout("other", fx.home)
    fx.rollout("sub", fx.repo, source={"subagent": "review"})
    compare(["--codex"], expect="L6!")
    compare(["--codex"], expect="L6!", CODEX_THREAD_ID="other")
    compare(["--codex"], expect="Codex ", CODEX_THREAD_ID="missing")
    project = fx.projects / str(fx.repo).replace("/", "-")
    project.mkdir()
    transcript = project / "active.jsonl"
    event = {"timestamp": datetime.now(timezone.utc).isoformat(), "costUSD": 0.75,
             "message": {"model": "Sonnet 4.6", "usage": {"output_tokens": 380, "cache_creation_input_tokens": 120}}}
    transcript.write_bytes(b"bad\n" + encode(event) * 2)
    for hook in ({}, {"transcriptPath": str(transcript)}, {"session_id": "active"},
                 {"sessionId": "active", "cwd": str(fx.home)}):
        compare(["--claude"], hook, "1ktok")
        compare(["--claude"], hook, "50%", CC_5H_TOKEN_BUDGET="2000")
    os.utime(transcript, (1, 1))
    compare(["--claude"], {"session_id": "active"}, "$1.50", CC_LOG_SCAN_HOURS="1")
    compare(["--claude"], {"transcript_path": str(transcript)}, "5h --",
            CLAUDE_CONFIG_DIR=f"{fx.home}/absent, {fx.home}/.claude")
    return count


def exchange(exe, fx, requests):
    with subprocess.Popen([exe, *MCP], cwd=fx.repo, env=fx.env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, bufsize=0) as p:
        answers = []
        try:
            p.stdin.write(encode({"method": "notifications/initialized"}))
            for req in requests:
                p.stdin.write(req if isinstance(req, bytes) else encode(req))
                assert select.select([p.stdout], [], [], 5)[0], (exe, req)
                answer = json.loads(p.stdout.readline())
                result = answer.get("result", {})
                if "serverInfo" in result or "tools" in result:
                    key = "name" if "serverInfo" in result else "title"
                    info = result["serverInfo"] if key == "name" else result["tools"][0]
                    assert info.pop(key) == exe.name
                    if key == "name":
                        manifest = ROOT / ("src/package.blood" if exe == BLOOD else "reference/rust/Cargo.toml")
                        version = re.search(r'^\s*version\s*[:=]\s*"([^"]+)"', manifest.read_text(), re.M)[1]
                        assert info.pop("version") == version, (exe, version, result)
                if "contents" in result:
                    item = result["contents"][0]
                    assert item["uri"] == URI and item["mimeType"] == "application/json"
                    item["text"] = json.loads(item["text"])
                    assert item["text"]["type"] == "row"
                answers.append(answer)
            p.stdin.close()
            assert p.wait(5) == 0 and not p.stdout.read() and not p.stderr.read()
        finally:
            if p.poll() is None:
                p.kill()
        return answers


def mcp(fx):
    requests = [b"{\n", b"\xff\n", {}, resource({})]
    for method in ["initialize", "ping", "tools/list", "tools/call", "resources/list",
                   "resources/templates/list", "resources/read", "unknown"]:
        requests.append({"id": "test", "method": method})
    requests.append({"id": 0, "method": "tools/call", "params": {"name": "statusline"}})
    half_steps = [(n + 0.5) * 100 / 48 for n in range(48)]
    for i in [*range(101), -10, 125, 84.5, *half_steps]:
        state = example("codex")
        state["thread"]["usage"]["context"] = {"used_percentage": i}
        requests.append(resource(state, len(requests)))
    state = example("codex")
    thread = state["thread"]
    thread["workspace"] = {"cwd": str(fx.repo)}
    thread["model"] = {"id": "", "display_name": 'a"猫\t\x1b', "reasoning_level": "xhigh"}
    thread["usage"]["cost"] = {"total_cost_usd": 1.125}
    plan = state["account"]["rate_limits"][0]
    plan["primary_limit"], plan["secondary_limit"] = plan["secondary_limit"], plan["primary_limit"]
    for delta in [-1000, 35, 1825, 7235, 172825]:
        plan["primary_limit"]["resets_at"] = int(time.time()) + delta
        plan["secondary_limit"]["resets_at"] = int(time.time()) + delta
        requests.append(encode(resource(state)))
    requests.append(resource({"account": {"rate_limits": [{"limit_id": "other"}, {
        "primary_limit": {"window_minutes": 10080, "used_percent": 35}}]}}))
    requests.append(resource({"account": {"rate_limits": [None, {
        "primary_limit": {"window_minutes": 300, "used_percent": 8}}]}}))
    requests.append(resource(demo("codex")))
    a, b = [exchange(exe, fx, requests) for exe in (RUST, BLOOD)]
    for req, rust, blood in zip(requests, a, b):
        assert rust == blood, (req, rust, blood)
    row = b[-1]["result"]["contents"][0]["text"]
    meters = [field["children"] for field in row["children"] if field["props"].get("preserveWhitespace")]
    assert [meter[0]["children"][0] for meter in meters] == ["ctx ", "7d "], meters
    weekly = meters[1]
    assert [part["children"] for part in weekly if part["props"]["color"] == "accent"] == [["│"]]
    assert "".join(part["children"][0] for part in weekly) == "7d │██░░░ 49% ↻6d8h", weekly
    return len(requests)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        fixture = Fixture(tmp)
        print(f"{cli(fixture)} CLI cases and {mcp(fixture)} MCP replies matched Rust")
