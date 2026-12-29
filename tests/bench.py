import json
import os
import platform
import resource
import re
import select
import statistics
import subprocess
import tempfile
import time

from fixtures import BLOOD, MCP, ROOT, RUST, Fixture, encode, example, resource as read_footer

ROUNDS = 9


def cli(exe, fx, args, data):
    return subprocess.check_output([exe, *args], input=data, cwd=fx.repo, env=fx.env, timeout=10)


def call(p, request):
    p.stdin.write(request)
    p.stdin.flush()
    if not select.select([p.stdout], [], [], 5)[0]:
        raise TimeoutError("MCP reply")
    return p.stdout.readline()


def normalize(line):
    response = json.loads(line)
    row = json.loads(response["result"]["contents"][0]["text"])
    assert response["id"] == 1 and row["type"] == "row"
    return row


def cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def batch(exe, fx, args, data, n, expected):
    process = None
    if args == MCP:
        process = subprocess.Popen([exe, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                   cwd=fx.repo, env=fx.env)
        assert normalize(call(process, data)) == expected
    try:
        start = time.perf_counter_ns()
        if process:
            results = [call(process, data) for _ in range(n)]
        else:
            results = [cli(exe, fx, args, data) for _ in range(n)]
        elapsed = time.perf_counter_ns() - start
        for line in results:
            actual = normalize(line) if process else line
            if actual != expected:
                raise ValueError(f"{exe.name} returned a different result: {actual!r}")
        return elapsed / 1000 / n
    finally:
        if process:
            process.stdin.close()
            if process.wait(timeout=5):
                raise RuntimeError(exe.name)
            process.stdout.close()


def measure(fx, args, data, n, needle):
    baseline = cli(RUST, fx, args, data)
    assert needle in baseline, baseline
    expected = normalize(baseline) if args == MCP else baseline
    samples = {exe: {"us": [], "cpu_us": []} for exe in (RUST, BLOOD)}
    for exe in samples:
        batch(exe, fx, args, data, 1, expected)
    git_us = []
    for i in range(ROUNDS):
        if args == MCP and b"main" in needle:
            git_us.append(git_time(fx))
        for exe in list(samples)[::(-1 if i % 2 else 1)]:
            start = cpu()
            wall = batch(exe, fx, args, data, n, expected)
            samples[exe]["cpu_us"].append(round((cpu() - start) * 1e6 / n, 2))
            samples[exe]["us"].append(round(wall, 2))
    report = {"per_round": n}
    if git_us:
        report["git_status_us"] = git_us
    for exe, values in samples.items():
        v = values["us"]
        report[exe.name] = {**values, "median_us": statistics.median(v)}
        print(f"  {exe.name:18} {statistics.median(v):9.2f} µs [{min(v):.2f}, {max(v):.2f}]")
    return report


def git_time(fx):
    start = time.perf_counter_ns()
    out = fx.git("--no-optional-locks", "status", "--porcelain=v2", "--branch", "--ahead-behind", ".")
    elapsed = time.perf_counter_ns() - start
    assert b"# branch.ab +2 -0" in out and b"file-1" in out
    return round(elapsed / 1000, 2)


def profile(fx):
    stats = {}
    if platform.system() == "Darwin":
        data = encode(example("claude"))
        expected = cli(RUST, fx, ["--claude"], data)
        for i in range(ROUNDS):
            for exe in (RUST, BLOOD)[::(-1 if i % 2 else 1)]:
                result = subprocess.run(["/usr/bin/time", "-l", exe, "--claude"],
                                        input=data, capture_output=True, check=True,
                                        env=fx.env, cwd=fx.repo, timeout=10)
                assert result.stdout == expected
                for key in ["maximum resident set size", "instructions retired"]:
                    value = re.search(r"(\d+)\s+" + key, result.stderr.decode())
                    if value:
                        stats.setdefault(exe.name, {}).setdefault(key, []).append(int(value[1]))
    return stats


def run(fx):
    for i in range(300):
        (fx.repo / f"file-{i}").write_text(f"value {i}\n")
    fx.git("add", ".")
    fx.git("commit", "-qm", "Populate")
    (fx.repo / "file-1").write_text("dirty\n")
    rollout = fx.rollout("active", fx.repo, turns=1000)
    claude = example("claude")
    codex = example("codex")
    cases = [
        ("Claude without Git", ["--claude"], encode(claude), 20, b"89%"),
        ("MCP without Git", MCP, encode(read_footer(codex)), 500, b"72%"),
    ]
    claude["cwd"] = str(fx.repo)
    codex["thread"]["workspace"] = {"cwd": str(fx.repo)}
    git = "main ±1 ⇡2".encode()
    cases.extend([
        ("Claude with Git", ["--claude"], encode(claude), 10, git),
        ("Codex with Git", ["--codex"], encode(codex), 10, git),
        ("MCP with Git", MCP, encode(read_footer(codex)), 10, git),
        ("Codex session with Git", ["--codex"], b"", 8, b"37%"),
    ])
    report = {"platform": platform.platform(), "cores": os.cpu_count(),
              "load": os.getloadavg(), "rounds": ROUNDS, "session_bytes": rollout.stat().st_size,
              "bytes": {exe.name: exe.stat().st_size for exe in (RUST, BLOOD)}}
    for name, *case in cases:
        print(name, flush=True)
        report[name] = measure(fx, *case)
    report["profile"] = profile(fx)
    path = ROOT / "build/results.json"
    path.write_text(json.dumps(report, indent=2) + "\n")
    print(f"All measured outputs matched. Saved {path.relative_to(ROOT)}")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Fixture(tmp))
