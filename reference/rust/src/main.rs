mod codex;
mod footer;
mod session;

use chrono::{DateTime, Duration, Timelike, Utc};
use serde_json::Value;
use std::env;
use std::fs;
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use walkdir::WalkDir;

#[derive(Default, Debug)]
struct UsageInfo {
    model: Option<String>,
    session_cwd: Option<PathBuf>,
    context_percent: Option<f64>,
    session_cost_usd: Option<f64>,
    window_used_percent: Option<f64>,
    window_remaining_minutes: Option<i64>,
    window_tokens_used: Option<f64>,
    week_used_percent: Option<f64>,
    week_remaining_minutes: Option<i64>,
    effort_level: Option<String>,
    worktree_name: Option<String>,
}

#[derive(Default, Debug)]
struct HookData {
    session_id: Option<String>,
    transcript_path: Option<PathBuf>,
    cwd: Option<PathBuf>,
    model_display: Option<String>,
    model_id: Option<String>,
    cost_total_usd: Option<f64>,
    context_percent: Option<f64>,
    rate_5h_used_pct: Option<f64>,
    rate_5h_resets_at: Option<i64>,
    rate_7d_used_pct: Option<f64>,
    rate_7d_resets_at: Option<i64>,
    effort_level: Option<String>,
    worktree_name: Option<String>,
}

#[derive(Clone, Debug)]
struct UsageEntry {
    timestamp: DateTime<Utc>,
    output_tokens: f64,
    cache_creation_tokens: f64,
}

#[derive(Clone, Debug)]
struct SessionBlock {
    end: DateTime<Utc>,
    actual_end: DateTime<Utc>,
    total_output_tokens: f64,
    total_cache_creation_tokens: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Claude,
    Codex,
    CodexHook,
}

const HELP: &str = "Usage: cc-status-line [--claude | --codex [--mcp]]
  --claude       Print the Claude Code status line (default).
  --codex        Print the Codex status line from stdin or a local session.
  --codex --mcp  Serve the Codex footer over stdio.";

fn main() {
    let mut args = env::args().skip(1);
    match (args.next().as_deref(), args.next().as_deref(), args.next()) {
        (None | Some("--claude"), None, None) => {
            let hook = read_input().map(parse_hook).unwrap_or_default();
            print_line(get_usage_info(&hook, false), Source::Claude);
        }
        (Some("--codex"), None, None) => match read_input() {
            Some(data) if data.get("thread").is_none() && data.get("account").is_none() => {
                print_line(get_usage_info(&parse_hook(data), true), Source::CodexHook);
            }
            data => {
                if let Some(state) = data.or_else(session::snapshot) {
                    let mut usage = footer::usage_from_state(&state);
                    usage.session_cwd = usage.session_cwd.or_else(|| env::current_dir().ok());
                    print_line(usage, Source::Codex);
                } else {
                    let hook = HookData {
                        cwd: env::current_dir().ok(),
                        ..Default::default()
                    };
                    print_line(get_usage_info(&hook, true), Source::CodexHook);
                }
            }
        },
        (Some("--codex"), Some("--mcp"), None) | (Some("--mcp"), Some("--codex"), None) => {
            footer::serve()
        }
        (Some("--help" | "-h"), None, None) => println!("{HELP}"),
        _ => {
            eprintln!("Invalid arguments.\n{HELP}");
            std::process::exit(2);
        }
    }
}

fn header(usage: &UsageInfo, source: Source) -> Vec<(&'static str, String)> {
    let claude = source == Source::Claude;
    let mut fields = Vec::new();
    if let Some(name) = usage.worktree_name.as_deref().filter(|s| !s.is_empty()) {
        fields.push(("status-thread", format!("[{name}]")));
    }
    let effort = condense_effort(usage.effort_level.as_deref());
    let model = if claude {
        let model = usage
            .model
            .clone()
            .or_else(|| env::var("CLAUDE_MODEL").ok());
        format!(
            "{}{effort}",
            condense_model(model.as_deref().unwrap_or("Opus 4.6"))
        )
    } else {
        let model = usage.model.as_deref().unwrap_or(match source {
            Source::CodexHook => "GPT",
            _ => "Codex",
        });
        codex::model_name(model, effort)
    };
    fields.push(("status-model", model));
    let cwd = usage.session_cwd.as_deref();
    if source != Source::Codex || cwd.is_some() {
        fields.push(("status-path", fish_like_path(cwd)));
    }
    if let Some(label) = git_label(cwd) {
        fields.push(("status-branch", label));
    }
    if let Some(cost) = usage.session_cost_usd.or(claude.then_some(0.0)) {
        fields.push(("status-usage", format_usd(cost)));
    }
    fields
}

fn print_line(usage: UsageInfo, source: Source) {
    let claude = source == Source::Claude;
    let mut fields: Vec<_> = header(&usage, source)
        .into_iter()
        .map(|(_, label)| label)
        .collect();
    let mut meters = Vec::new();
    if let Some(pct) = usage.context_percent {
        meters.push(meter("ctx", pct, None, None));
    } else if source != Source::Codex {
        meters.push(format!("{DIM}ctx --{RESET}"));
    }

    let left = usage.window_remaining_minutes;
    if source == Source::CodexHook {
        meters.push(codex::limits_text());
    } else if let Some(pct) = usage.window_used_percent {
        meters.push(meter("5h", pct, left, Some(FIVE_HOURS_MIN)));
    } else if claude {
        meters.push(match (left, usage.window_tokens_used) {
            (Some(left), Some(tokens)) if tokens > 0.0 => format!(
                "{DIM}5h{RESET} {} left · {}tok",
                format_left_minutes(left),
                format_tokens(tokens)
            ),
            (Some(left), _) => format!("{DIM}5h{RESET} ~{} left", format_left_minutes(left)),
            _ => format!("{DIM}5h --{RESET}"),
        });
    }
    if let Some(pct) = usage.week_used_percent {
        meters.push(meter(
            "7d",
            pct,
            usage.week_remaining_minutes,
            Some(SEVEN_DAYS_MIN),
        ));
    }
    if !meters.is_empty() {
        fields.push(format!("{DIM}·{RESET} {}", meters.join("  ")));
    }
    let prefix = if source == Source::Codex { "" } else { "\n" };
    println!("{prefix}{}", fields.join(" "));
}

const RESET: &str = "\x1b[0m";
const DIM: &str = "\x1b[38;5;245m";
const TRACK: u8 = 238;
const BAR_WIDTH: usize = 6;
const FIVE_HOURS_MIN: i64 = 5 * 60;
const SEVEN_DAYS_MIN: i64 = 7 * 24 * 60;

fn level_color<T>(pct: f64, [low, medium, high]: [T; 3]) -> T {
    if pct < 60.0 {
        low
    } else if pct < 85.0 {
        medium
    } else {
        high
    }
}

/// `label ████▌░░│░░ 42% ↻2h10m`. The `│` marks how much of the window has elapsed:
/// fill past the marker means usage is outpacing the clock.
fn meter(label: &str, pct: f64, left_min: Option<i64>, window_min: Option<i64>) -> String {
    let color = level_color(pct, [71, 178, 167]);
    let reset = left_min
        .map(|left| format!(" {DIM}↻{}{RESET}", format_left_minutes(left)))
        .unwrap_or_default();
    format!(
        "{DIM}{label}{RESET} {} \x1b[38;5;{color}m{pct:.0}%{RESET}{reset}",
        bar(pct, color, left_min, window_min)
    )
}

enum Cell {
    Marker { filled: bool },
    Empty,
    Full,
    Partial(char),
}

fn cells(pct: f64, left: Option<i64>, window: Option<i64>) -> impl Iterator<Item = Cell> {
    const PARTIAL: [char; 7] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉'];
    let total_eighths = (pct / 100.0 * (BAR_WIDTH * 8) as f64).round() as usize;
    let marker = left.zip(window).map(|(left, window)| {
        let elapsed = (1.0 - left as f64 / window as f64).clamp(0.0, 1.0);
        ((elapsed * BAR_WIDTH as f64 + 1e-6) as usize).min(BAR_WIDTH - 1)
    });

    (0..BAR_WIDTH).map(move |cell| {
        let eighths = total_eighths.saturating_sub(cell * 8).min(8);
        if marker == Some(cell) {
            return Cell::Marker {
                filled: eighths >= 4,
            };
        }
        match eighths {
            0 => Cell::Empty,
            8 => Cell::Full,
            n => Cell::Partial(PARTIAL[n - 1]),
        }
    })
}

fn bar(pct: f64, color: u8, left: Option<i64>, window: Option<i64>) -> String {
    let mut out = String::new();
    for cell in cells(pct.clamp(0.0, 100.0), left, window) {
        match cell {
            Cell::Marker { filled } => {
                let bg = if filled { color } else { 235 };
                out.push_str(&format!("\x1b[1;97;48;5;{bg}m│{RESET}"));
            }
            Cell::Empty => out.push_str(&format!("\x1b[38;5;{TRACK}m░")),
            Cell::Full => out.push_str(&format!("\x1b[38;5;{color}m█")),
            Cell::Partial(ch) => {
                out.push_str(&format!("\x1b[38;5;{color};48;5;{TRACK}m{ch}{RESET}"))
            }
        }
    }
    out.push_str(RESET);
    out
}

fn get_usage_info(hook: &HookData, codex: bool) -> UsageInfo {
    let mut usage = UsageInfo {
        model: hook.model_display.clone(),
        session_cwd: hook.cwd.clone(),
        context_percent: hook.context_percent,
        effort_level: hook.effort_level.clone(),
        worktree_name: hook.worktree_name.clone(),
        ..UsageInfo::default()
    };

    if codex {
        usage.model = hook
            .model_id
            .clone()
            .or_else(|| env::var("ANTHROPIC_MODEL").ok())
            .or(usage.model);
        return usage;
    }

    usage.session_cost_usd = hook.cost_total_usd;
    usage.week_used_percent = hook.rate_7d_used_pct;
    usage.week_remaining_minutes = hook.rate_7d_resets_at.and_then(minutes_until);

    if let Some(pct_used) = hook.rate_5h_used_pct {
        usage.window_used_percent = Some(pct_used);
        usage.window_remaining_minutes = hook.rate_5h_resets_at.and_then(minutes_until);
        return usage;
    }

    let projects_dirs = claude_projects_dirs();
    let session_file = resolve_session_file(hook, &projects_dirs);

    if usage.session_cost_usd.is_none() {
        usage.session_cost_usd = session_file
            .as_deref()
            .and_then(sum_session_cost_from_jsonl)
            .or(Some(0.0));
    }

    if usage.context_percent.is_none() {
        usage.context_percent = session_file
            .as_deref()
            .and_then(last_context_percent_from_transcript);
    }

    if usage.model.is_none() {
        usage.model = session_file.as_deref().and_then(last_model_from_transcript);
    }

    if let Some(active_block) = active_5h_block_from_logs(&projects_dirs) {
        let now = Utc::now();
        usage.window_remaining_minutes = Some((active_block.end - now).num_minutes().max(0));

        let tokens_used =
            active_block.total_output_tokens + active_block.total_cache_creation_tokens;
        usage.window_tokens_used = Some(tokens_used);

        if let Some(budget) = env::var("CC_5H_TOKEN_BUDGET")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            && budget > 0.0
        {
            let pct_used = (tokens_used / budget * 100.0).clamp(0.0, 100.0);
            usage.window_used_percent = Some(pct_used);
        }
    }

    usage
}

fn read_input() -> Option<Value> {
    if io::stdin().is_terminal() {
        return None;
    }

    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).ok()? == 0 {
        return None;
    }

    serde_json::from_str(input.trim()).ok()
}

fn parse_hook(json: Value) -> HookData {
    let (rate_5h_used_pct, rate_5h_resets_at) = rate_limit(json.get("rate_limits"), "five_hour");
    let (rate_7d_used_pct, rate_7d_resets_at) = rate_limit(json.get("rate_limits"), "seven_day");
    HookData {
        session_id: json["session_id"]
            .as_str()
            .or_else(|| json["sessionId"].as_str())
            .map(str::to_owned),
        transcript_path: json["transcript_path"]
            .as_str()
            .or_else(|| json["transcriptPath"].as_str())
            .map(PathBuf::from),
        cwd: json["cwd"]
            .as_str()
            .or_else(|| json["workspace"]["current_dir"].as_str())
            .map(PathBuf::from),
        model_id: json["model"]["id"].as_str().map(str::to_owned),
        model_display: json["model"]["display_name"]
            .as_str()
            .or_else(|| json["model"].as_str())
            .map(str::to_owned),
        cost_total_usd: json["cost"]["total_cost_usd"].as_f64(),
        context_percent: json["context_window"]["used_percentage"]
            .as_f64()
            .map(|v| v.clamp(0.0, 100.0)),
        rate_5h_used_pct,
        rate_5h_resets_at,
        rate_7d_used_pct,
        rate_7d_resets_at,
        effort_level: json["effort"]["level"].as_str().map(str::to_owned),
        worktree_name: json["worktree"]["name"].as_str().map(str::to_owned),
    }
}

fn rate_limit(rate_limits: Option<&Value>, key: &str) -> (Option<f64>, Option<i64>) {
    let window = rate_limits.and_then(|r| r.get(key));
    let used = window
        .and_then(|w| w.get("used_percentage"))
        .and_then(Value::as_f64)
        .map(|v| v.clamp(0.0, 100.0));
    let resets_at = window
        .and_then(|w| w.get("resets_at"))
        .and_then(Value::as_f64)
        .map(|v| v as i64);
    (used, resets_at)
}

fn minutes_until(epoch_secs: i64) -> Option<i64> {
    let remaining = epoch_secs.checked_sub(Utc::now().timestamp())?;
    (remaining > 0).then_some(remaining / 60)
}

fn claude_projects_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    if let Ok(config_dirs) = env::var("CLAUDE_CONFIG_DIR") {
        for base in config_dirs
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let p = PathBuf::from(base).join("projects");
            if p.is_dir() {
                dirs.push(p);
            }
        }
        if !dirs.is_empty() {
            return dirs;
        }
    }

    if let Ok(home) = env::var("HOME") {
        let p1 = PathBuf::from(&home).join(".config/claude/projects");
        if p1.is_dir() {
            dirs.push(p1);
        }
        let p2 = PathBuf::from(home).join(".claude/projects");
        if p2.is_dir() {
            dirs.push(p2);
        }
    }

    dirs
}

fn resolve_session_file(hook: &HookData, project_dirs: &[PathBuf]) -> Option<PathBuf> {
    if let Some(path) = &hook.transcript_path
        && path.is_file()
    {
        return Some(path.clone());
    }

    if let Some(session_id) = &hook.session_id
        && let Some(path) = find_jsonl_by_session_id(project_dirs, session_id)
    {
        return Some(path);
    }

    let cwd = hook
        .cwd
        .clone()
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let project_slug = cwd_to_project_slug(&cwd);
    find_latest_jsonl_in_project(project_dirs, &project_slug)
}

fn cwd_to_project_slug(cwd: &Path) -> String {
    let s = cwd.to_string_lossy().to_string();
    if s.starts_with('/') {
        format!("-{}", s.trim_start_matches('/').replace('/', "-"))
    } else {
        s.replace('/', "-")
    }
}

fn find_jsonl_by_session_id(project_dirs: &[PathBuf], session_id: &str) -> Option<PathBuf> {
    for root in project_dirs {
        for entry in WalkDir::new(root)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
        {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                continue;
            }
            if path.file_name().and_then(|s| s.to_str()) == Some(&format!("{}.jsonl", session_id)) {
                return Some(path.to_path_buf());
            }
        }
    }
    None
}

fn find_latest_jsonl_in_project(project_dirs: &[PathBuf], project_slug: &str) -> Option<PathBuf> {
    let mut best: Option<(PathBuf, std::time::SystemTime)> = None;

    for root in project_dirs {
        let project_dir = root.join(project_slug);
        if !project_dir.is_dir() {
            continue;
        }

        for entry in WalkDir::new(project_dir)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
        {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                continue;
            }
            let Ok(meta) = fs::metadata(path) else {
                continue;
            };
            let Ok(modified) = meta.modified() else {
                continue;
            };

            match &best {
                Some((_, current)) if modified <= *current => {}
                _ => best = Some((path.to_path_buf(), modified)),
            }
        }
    }

    best.map(|(p, _)| p)
}

fn sum_session_cost_from_jsonl(path: &Path) -> Option<f64> {
    let content = fs::read_to_string(path).ok()?;
    let mut total = 0.0;
    let mut seen = false;

    for line in content.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(c) = v.get("costUSD").and_then(Value::as_f64) {
            total += c;
            seen = true;
        }
    }

    if seen { Some(total) } else { Some(0.0) }
}

fn last_model_from_transcript(path: &Path) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    for line in content.lines().rev() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(model) = v
            .get("message")
            .and_then(|m| m.get("model"))
            .and_then(Value::as_str)
        {
            return Some(model.to_string());
        }
    }
    None
}

fn last_context_percent_from_transcript(_path: &Path) -> Option<f64> {
    // Transcript usage data can't reliably match Claude Code's compact threshold.
    // Only trust hook-provided context_percent.
    None
}

fn active_5h_block_from_logs(project_dirs: &[PathBuf]) -> Option<SessionBlock> {
    let max_file_age_hours = env::var("CC_LOG_SCAN_HOURS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(48);
    let recent_threshold = std::time::SystemTime::now().checked_sub(
        std::time::Duration::from_secs((max_file_age_hours.max(1) as u64) * 3600),
    )?;

    let mut entries = Vec::new();

    for root in project_dirs {
        for entry in WalkDir::new(root)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
        {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                continue;
            }

            let Ok(meta) = fs::metadata(path) else {
                continue;
            };
            let Ok(modified) = meta.modified() else {
                continue;
            };
            if modified < recent_threshold {
                continue;
            }

            collect_usage_entries(path, &mut entries);
        }
    }

    if entries.is_empty() {
        return None;
    }

    entries.sort_by_key(|e| e.timestamp);
    identify_active_block(entries)
}

fn collect_usage_entries(path: &Path, out: &mut Vec<UsageEntry>) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };

    for line in content.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };

        let Some(usage) = v.get("message").and_then(|m| m.get("usage")) else {
            continue;
        };

        let Some(ts) = v.get("timestamp").and_then(Value::as_str) else {
            continue;
        };
        let Ok(parsed) = DateTime::parse_from_rfc3339(ts) else {
            continue;
        };

        let output_tokens = usage
            .get("output_tokens")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let cache_creation_tokens = usage
            .get("cache_creation_input_tokens")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);

        out.push(UsageEntry {
            timestamp: parsed.with_timezone(&Utc),
            output_tokens,
            cache_creation_tokens,
        });
    }
}

fn floor_to_hour_utc(ts: DateTime<Utc>) -> DateTime<Utc> {
    ts.with_minute(0)
        .and_then(|t| t.with_second(0))
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(ts)
}

fn identify_active_block(entries: Vec<UsageEntry>) -> Option<SessionBlock> {
    let session_duration = Duration::hours(5);
    if entries.is_empty() {
        return None;
    }

    let mut blocks = Vec::new();
    let now = Utc::now();

    let mut current_start = floor_to_hour_utc(entries[0].timestamp);
    let mut current: Vec<UsageEntry> = Vec::new();

    for entry in entries {
        if current.is_empty() {
            current.push(entry);
            continue;
        }

        let last_time = current
            .last()
            .map(|e| e.timestamp)
            .unwrap_or(entry.timestamp);
        let since_block_start = entry.timestamp - current_start;
        let since_last = entry.timestamp - last_time;

        if since_block_start > session_duration || since_last > session_duration {
            blocks.push(build_block(&current, current_start));
            current_start = floor_to_hour_utc(entry.timestamp);
            current = vec![entry];
        } else {
            current.push(entry);
        }
    }

    if !current.is_empty() {
        blocks.push(build_block(&current, current_start));
    }

    blocks.into_iter().find(|b| {
        let recent = now - b.actual_end < session_duration;
        recent && now < b.end
    })
}

fn build_block(entries: &[UsageEntry], start: DateTime<Utc>) -> SessionBlock {
    let end = start + Duration::hours(5);
    let actual_end = entries.last().map(|e| e.timestamp).unwrap_or(start);
    let total_output_tokens: f64 = entries.iter().map(|e| e.output_tokens).sum();
    let total_cache_creation_tokens: f64 = entries.iter().map(|e| e.cache_creation_tokens).sum();

    SessionBlock {
        end,
        actual_end,
        total_output_tokens,
        total_cache_creation_tokens,
    }
}

fn format_usd(v: f64) -> String {
    format!("${:.2}", v)
}

fn condense_model(model: &str) -> String {
    let parts: Vec<&str> = model.split_whitespace().collect();
    if parts.is_empty() {
        return model.to_string();
    }
    let family = parts[0]
        .chars()
        .next()
        .map(|c| c.to_ascii_uppercase().to_string())
        .unwrap_or_default();
    let version: String = parts
        .get(1)
        .map(|v| v.chars().filter(|c| c.is_ascii_digit()).collect())
        .unwrap_or_default();
    if version.is_empty() {
        family
    } else {
        format!("{}{}", family, version)
    }
}

fn condense_effort(level: Option<&str>) -> &'static str {
    match level.unwrap_or("").to_ascii_lowercase().as_str() {
        "low" => "L",
        "medium" | "med" => "M",
        "high" => "H",
        "xhigh" => "xH",
        "max" => "!",
        _ => "",
    }
}

fn format_tokens(tokens: f64) -> String {
    if tokens >= 1_000_000.0 {
        format!("{:.1}M", tokens / 1_000_000.0)
    } else if tokens >= 1_000.0 {
        format!("{:.0}k", tokens / 1_000.0)
    } else {
        format!("{:.0}", tokens)
    }
}

fn fish_like_path(session_cwd: Option<&Path>) -> String {
    let cwd = session_cwd
        .map(Path::to_path_buf)
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| Path::new(".").to_path_buf());
    let home = env::var("HOME").ok();
    let cwd_str = cwd.to_string_lossy();

    let mut parts: Vec<String> = vec![];
    let prefixed_home = if let Some(h) = home {
        if cwd_str.starts_with(&h) {
            parts.push("~".to_string());
            cwd_str
                .trim_start_matches(&h)
                .trim_start_matches('/')
                .to_string()
        } else {
            cwd_str.to_string()
        }
    } else {
        cwd_str.to_string()
    };

    let segs: Vec<&str> = prefixed_home.split('/').filter(|s| !s.is_empty()).collect();
    if segs.is_empty() {
        return "/".to_string();
    }

    let last = segs.len() - 1;
    for (i, seg) in segs.iter().enumerate() {
        if i == last || *seg == "~" {
            parts.push((*seg).to_string());
        } else {
            parts.push(seg.chars().next().unwrap_or('?').to_string());
        }
    }

    parts.join("/")
}

fn git_label(cwd: Option<&Path>) -> Option<String> {
    let (branch, uncommitted, ahead) = collect_git_info(cwd);
    branch.map(|branch| {
        let mut text = format!("⎇ {branch}");
        if let Some(n) = uncommitted.filter(|&n| n > 0) {
            text.push_str(&format!(" ±{n}"));
        }
        if let Some(n) = ahead.filter(|&n| n > 0) {
            text.push_str(&format!(" ⇡{n}"));
        }
        text
    })
}

fn collect_git_info(session_cwd: Option<&Path>) -> (Option<String>, Option<usize>, Option<usize>) {
    let Some(cwd) = session_cwd else {
        return (None, None, None);
    };
    let cwd_branch = cwd.to_path_buf();
    let cwd_status = cwd.to_path_buf();
    let cwd_ahead = cwd.to_path_buf();

    let t_branch = thread::spawn(move || git_branch_from_head(&cwd_branch));
    let t_status = thread::spawn(move || git_uncommitted_count(&cwd_status));
    let t_ahead = thread::spawn(move || git_ahead_count(&cwd_ahead));

    (
        t_branch.join().ok().flatten(),
        t_status.join().ok().flatten(),
        t_ahead.join().ok().flatten(),
    )
}

fn git_branch_from_head(cwd: &Path) -> Option<String> {
    let head_path = resolve_git_dir(cwd)?.join("HEAD");
    let content = fs::read_to_string(head_path).ok()?;
    let trimmed = content.trim();
    if let Some(rest) = trimmed.strip_prefix("ref:") {
        rest.trim()
            .rsplit('/')
            .next()
            .map(ToString::to_string)
            .filter(|s| !s.is_empty())
    } else if !trimmed.is_empty() {
        Some(trimmed.chars().take(7).collect())
    } else {
        None
    }
}

fn resolve_git_dir(cwd: &Path) -> Option<PathBuf> {
    let mut current = cwd.to_path_buf();
    loop {
        let candidate = current.join(".git");
        if candidate.is_dir() {
            return Some(candidate);
        }
        if candidate.is_file() {
            let content = fs::read_to_string(&candidate).ok()?;
            let gitdir = content.trim().strip_prefix("gitdir:")?.trim();
            let path = PathBuf::from(gitdir);
            return Some(if path.is_absolute() {
                path
            } else {
                current.join(path)
            });
        }
        if !current.pop() {
            return None;
        }
    }
}

fn git_uncommitted_count(cwd: &Path) -> Option<usize> {
    let output = Command::new("git")
        .current_dir(cwd)
        .args(["--no-optional-locks", "status", "--porcelain", "."])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(
        output
            .stdout
            .split(|&b| b == b'\n')
            .filter(|l| !l.is_empty())
            .count(),
    )
}

fn git_ahead_count(cwd: &Path) -> Option<usize> {
    let output = Command::new("git")
        .current_dir(cwd)
        .args(["rev-list", "--count", "@{upstream}..HEAD"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

fn format_left_minutes(left: i64) -> String {
    let total = left.max(0);
    let d = total / (24 * 60);
    let h = total / 60;
    let m = total % 60;
    if d > 0 {
        match h % 24 {
            0 => format!("{d}d"),
            rest => format!("{d}d{rest}h"),
        }
    } else if h > 0 {
        format!("{h}h{m:02}")
    } else {
        format!("{m}m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_model_labels() {
        for (model, expected) in [
            ("gpt-6.3-astra", "A63H"),
            ("Astra 6.3", "A63H"),
            ("gpt-6.3-astra-fast", "A63FH"),
            ("GPT-6.2-Sol", "S62H"),
            ("Sol 6.2", "S62H"),
            ("GPT-6.1 Terra", "T61H"),
            ("gpt-6-luna", "L6H"),
            ("gpt-5.6-sol", "S56H"),
            ("gpt-6-astra", "A6H"),
            ("gpt-reserve", "gpt-reserve H"),
            ("Custom Fast", "Custom Fast H"),
        ] {
            assert_eq!(codex::model_name(model, "H"), expected, "{model}");
        }
        assert_eq!(codex::model_name("Astra 6.3", ""), "A63");
        assert_eq!(codex::model_name("Codex", ""), "Codex");
    }

    #[test]
    fn codex_ignores_claude_billing_but_keeps_session_metadata() {
        let hook = HookData {
            model_id: Some("gpt-6.2-sol".into()),
            effort_level: Some("high".into()),
            model_display: Some("Opus 4.6".into()),
            rate_5h_used_pct: Some(31.0),
            rate_7d_used_pct: Some(75.0),
            cost_total_usd: Some(5.5),
            context_percent: Some(42.0),
            ..HookData::default()
        };
        let usage = get_usage_info(&hook, true);
        assert_eq!(
            header(&usage, Source::CodexHook)[0],
            ("status-model", "S62H".into())
        );
        assert_eq!(usage.context_percent, Some(42.0));
        assert_eq!(usage.session_cost_usd, None);
        assert_eq!(usage.window_used_percent, None);
        assert_eq!(usage.week_used_percent, None);

        let claude = get_usage_info(&hook, false);
        assert_eq!(claude.model.as_deref(), Some("Opus 4.6"));
        assert_eq!(claude.session_cost_usd, Some(5.5));
        assert_eq!(claude.window_used_percent, Some(31.0));
        assert_eq!(claude.week_used_percent, Some(75.0));
    }
}
