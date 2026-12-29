# blood-status-line

A native status line for Claude Code and Codex CLI, written in [Blood](https://github.com/anomalyco/blood). See your model, reasoning level, working directory, Git changes, session cost and remaining time before your limits reset.

Install the prebuilt binary with [Homebrew](https://github.com/danibram/homebrew-tap) on Apple Silicon or Linux.

```sh
brew install danibram/tap/blood-status-line
```

You can also [download a release](#install-a-prebuilt-binary) or [build from source](#build-and-try-it).

Each screenshot shows the Rust reference on top and Blood below. Both programs received the same sample data.

**Claude Code in Herdr** shows the five-hour and weekly limits. `O46H` means Opus 4.6 with high reasoning effort.

![Claude output from Rust and Blood with white markers at the same positions](docs/claude.png)

**Codex in Rex** shows only a weekly limit because the sample account reports just that window. The preview renders each program's MCP response with the Codex CLI palette. Git reports 43 changes in the sample repository.

![Codex MCP rows from Rust and Blood with 23% context and 49% weekly usage](docs/codex.png)

The colored bars show how much you've used. Yellow starts at 60% and red at 85%. The `ctx` bar shows context usage.

The vertical line `│` marks how much of the time window has elapsed. If the fill passes the line, you're using your allowance faster than time is passing. The countdown `↻` shows how much time remains. Both need a reset time from the client. The command prints a white marker in ANSI mode. Codex uses the theme's accent color for the MCP marker.

## Homebrew

The fully qualified command above adds the tap and installs the formula. To use the short name on a fresh machine, run these commands instead.

```sh
brew tap danibram/tap
brew trust --formula danibram/tap/blood-status-line
brew install blood-status-line
```

Run `brew --prefix blood-status-line` to find the installation directory. For [Claude Code](#claude-code) and [Codex CLI](#codex-cli), use the executable in that directory's `bin` folder in place of `$HOME/.local/bin/blood-status-line`. If Homebrew is on your client's `PATH`, you can use `blood-status-line` directly.

## Install a prebuilt binary

Choose a download or paste the commands below to detect your platform. Git is optional for the usage bars. Install it to show branch and change counts.

| Platform | Download |
| --- | --- |
| macOS 15+ on Apple Silicon | [macOS ARM64](https://github.com/danibram/blood-status-line/releases/download/v0.1.1/blood-status-line-0.1.1-macos-arm64.tar.gz) |
| Linux x86-64 with glibc 2.36+ | [Linux x86-64](https://github.com/danibram/blood-status-line/releases/download/v0.1.1/blood-status-line-0.1.1-linux-x86_64.tar.gz) |
| Linux ARM64 with glibc 2.36+ | [Linux ARM64](https://github.com/danibram/blood-status-line/releases/download/v0.1.1/blood-status-line-0.1.1-linux-arm64.tar.gz) |

The commands verify the archive against [SHA256SUMS](https://github.com/danibram/blood-status-line/releases/download/v0.1.1/SHA256SUMS) and install the executable in `~/.local/bin`. The macOS binary has an ad hoc signature and no Apple notarization.

```sh
(
  set -eu
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) platform=macos-arm64 ;;
    Linux-x86_64) platform=linux-x86_64 ;;
    Linux-aarch64|Linux-arm64) platform=linux-arm64 ;;
    *) echo "No binary for this platform" >&2; exit 1 ;;
  esac
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  cd "$tmp"
  base=https://github.com/danibram/blood-status-line/releases/download/v0.1.1
  archive=blood-status-line-0.1.1-$platform.tar.gz
  curl -fsSLO "$base/$archive"
  curl -fsSLO "$base/SHA256SUMS"
  grep -F "  $archive" SHA256SUMS > checksum
  if command -v sha256sum >/dev/null; then
    sha256sum -c checksum
  else
    shasum -a 256 -c checksum
  fi
  tar -xzf "$archive" blood-status-line
  mkdir -p "$HOME/.local/bin"
  install -m 755 blood-status-line "$HOME/.local/bin/blood-status-line"
  "$HOME/.local/bin/blood-status-line" --help
)
```

After installation, configure [Claude Code](#claude-code) or [Codex CLI](#codex-cli).

## Build and try it

Install [Blood 0.0.22](https://github.com/anomalyco/blood/releases/tag/v0.0.22), Git and Make. Put the extracted compiler directory on your `PATH`. Keep the compiler next to its `std-store` directory. Blood is in pre-alpha, so other compiler versions may need changes.

```sh
git clone https://github.com/danibram/blood-status-line.git
cd blood-status-line
make
./examples/claude | ./build/blood-status-line --claude
./examples/codex | ./build/blood-status-line --codex
```

The examples generate synthetic usage and reset times relative to your clock. The commands show your working directory and local Git status where available. To install the binary in `~/.local/bin`, run `make install`. You only need Rust to run the comparison suite.

## Claude Code

Merge this setting into `~/.claude/settings.json`. Claude Code sends the current session to the command on standard input.

```json
{
  "statusLine": {
    "type": "command",
    "command": "\"$HOME/.local/bin/blood-status-line\" --claude"
  }
}
```

The default mode is `--claude`. When Claude omits five-hour usage, the command estimates it from local logs. Set `CC_5H_TOKEN_BUDGET` to show the estimate as a percentage.

## Codex CLI

Run this command to register the local MCP provider.

```sh
codex mcp add blood-status-line -- "$HOME/.local/bin/blood-status-line" --codex --mcp
```

Start a new Codex session, enter `/statusline` and choose **blood-status-line**. To switch back, choose **Default status line**. Use `codex mcp remove blood-status-line` to remove the registration.

For one update, run `~/.local/bin/blood-status-line --codex`. With no JSON on stdin, the command looks for the current thread or the most recent session in this directory.

## Data sources

The MCP provider reads the state Codex sends with each request. It checks Git in the workspace directory. The one-shot commands can also read local session logs.

| Variable | Effect |
| --- | --- |
| `CODEX_HOME` | Selects the Codex data directory. Defaults to `~/.codex`. |
| `CODEX_THREAD_ID` | Selects a Codex session by thread ID. |
| `CLAUDE_CONFIG_DIR` | Lists comma-separated Claude directories containing `projects/`. Defaults to `~/.config/claude` and `~/.claude`. |
| `CLAUDE_MODEL` | Supplies a fallback Claude model name. |
| `CC_LOG_SCAN_HOURS` | Limits the age of files used for the Claude usage estimate. Defaults to 48 hours. |
| `CC_5H_TOKEN_BUDGET` | Sets the denominator for output and cache creation tokens in a five-hour window. |

When `--codex` receives a Claude hook or finds no session, it can ask `codex app-server` for account limits. It waits up to two seconds and shares the Rust version's 60-second cache at `$CODEX_HOME/cc-status-line.json`. The two providers also share the resource URI `ui://cc-status-line/footer`.

## Comparison with Rust

The status rows above match pixel for pixel within each terminal. The one-shot `--codex` command prints ANSI text, so its colors and spacing can differ from the MCP preview.

The [Rust reference](reference/rust) and Blood produced matching output in 55 CLI cases and 173 MCP replies. The suite checks ANSI bytes, exit codes, Git worktrees, log selection, resets, malformed requests and the full footer tree. It checks each program's own name in help and MCP metadata.

On an Apple M3 Pro, the median time for a persistent MCP update without Git fell from 56.20 to 25.67 µs. With Git, the two runs overlapped. A standalone Git status check took 30.27 ms. See the [measurements, ranges and limits](docs/performance.md) and [raw samples](docs/results.json).

To reproduce the comparison, install Python 3.9 or newer and a Rust toolchain that supports edition 2024. Run both commands from the repository root.

```sh
make test
make bench
```

## Publishing a release

Push a stable tag such as `v0.1.1` that matches the version in `src/package.blood`. [GitHub Actions](.github/workflows/test.yml) tests all three platforms before attaching their archives and `SHA256SUMS` to the GitHub release. A rerun checks existing downloads and refuses to replace files that differ.

After publication, [Update Homebrew](.github/workflows/homebrew.yml) downloads the latest stable release, verifies all three archives against `SHA256SUMS` and commits the new URLs and checksums to the [Homebrew formula](https://github.com/danibram/homebrew-tap/blob/main/Formula/blood-status-line.rb). The workflow also checks the latest stable release after successful builds on `main` and when someone publishes a stable release manually.

To retry, run [Update Homebrew](https://github.com/danibram/blood-status-line/actions/workflows/homebrew.yml) on `main`. The workflow skips unchanged versions and rejects downgrades or changed checksums for an existing version. It uses a tap deploy key stored in the `homebrew` GitHub environment.

## License

[MIT](LICENSE)
