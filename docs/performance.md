# Blood and Rust performance

Blood used less memory and CPU in the Claude example without Git. Its median response time also fell in both tests without Git. With Git, the timing ranges overlapped in all four cases. The results don't establish a consistent latency improvement for a typical Git workspace.

## Time per update

This run used an Apple M3 Pro with 11 logical CPUs, macOS 27.2.1, Blood 0.0.22, Rust 1.101.0 and Git 2.54.0. Both binaries used release builds. Each cell gives the median of nine batch means and the minimum to maximum batch mean, in milliseconds.

| Operation | Updates per batch | Rust median | Rust range | Blood median | Blood range |
| --- | ---: | ---: | ---: | ---: | ---: |
| Claude without Git | 20 | 9.41 | 9.24 to 10.83 | 6.60 | 6.09 to 6.75 |
| MCP without Git | 500 | 0.0562 | 0.0528 to 0.0635 | 0.0257 | 0.0238 to 0.0557 |
| Claude with Git | 10 | 44.65 | 39.97 to 62.20 | 40.55 | 36.34 to 50.39 |
| Codex with Git | 10 | 43.98 | 39.12 to 54.13 | 40.24 | 34.76 to 53.42 |
| MCP with Git | 10 | 32.10 | 27.67 to 35.04 | 30.35 | 27.51 to 37.87 |
| Codex session with Git | 8 | 57.37 | 47.72 to 73.03 | 57.14 | 42.52 to 95.39 |

Blood finished first in all nine paired rounds without Git. MCP latency fell by 54% for that input. With Git, Blood finished first in five of nine MCP rounds. A separate `git status` in the same fixture took a median of 30.27 ms, ranging from 26.72 to 35.99 ms. That leaves little room for faster JSON processing to affect the full update.

Rust runs `git status` and `git rev-list` concurrently. Blood reads the ahead count and the list of changes from one `git status --porcelain=v2 --branch` call. Median child CPU time per MCP update with Git fell from 41.85 to 26.93 ms. CPU time counts work across processes, so parallel work can exceed wall time. Neither version caches Git status.

## Memory and binary size

A separate macOS run used `/usr/bin/time -l` on the Claude example without Git. The table gives medians and ranges across nine fresh processes per binary.

| Metric | Rust | Blood |
| --- | ---: | ---: |
| Peak resident memory | 5.53 MiB, 5.52 to 5.53 | 2.50 MiB, 2.48 to 2.50 |
| Instructions retired | 32.87 million, 32.76 to 33.73 | 19.45 million, 19.31 to 20.88 |
| Release binary size | 996,464 bytes | 984,446 bytes |

Peak resident memory includes mapped pages. This test covers a single CLI invocation. It does not measure a long-running MCP server or its Git subprocesses.

## Reproduce the run

Run `make test` and then `make bench` from the repository root. The [benchmark](../tests/bench.py) writes `build/results.json`. Compare it with the [recorded samples](results.json).

The harness creates a temporary home and a Git repository with 301 tracked files, one modified file and two commits ahead of a local upstream. The session test reads a 2,384,211-byte synthetic JSONL file with 1,000 turns. The tests use warm filesystem caches and make no live account requests.

Each round swaps the order of the binaries. CLI timing includes Python launching the process, feeding stdin, reading stdout and waiting for exit. MCP timing starts after a warm-up request and measures sequential pipe round trips with one request in flight. CPU samples include process startup and shutdown amortized over each batch. The timer excludes output comparison. All 10,044 timed updates completed and matched the reference.

The machine also ran other workloads. Its one-minute load average was 16.25 at the start. Treat the absolute times as local measurements. A smaller difference than the range of repeated runs gives little reason to switch implementations on latency alone.
