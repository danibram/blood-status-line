use super::{FIVE_HOURS_MIN, SEVEN_DAYS_MIN, meter, minutes_until};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;
use std::{env, fs, thread};

const BUNDLED: &str = "/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex";

pub fn model_name(model: &str, effort: &str) -> String {
    let normalized = model.to_ascii_lowercase().replace(' ', "-");
    let (base, fast) = match normalized.strip_suffix("-fast") {
        Some(base) => (base, "F"),
        None => (normalized.as_str(), ""),
    };
    let parts = match base.strip_prefix("gpt-") {
        Some(rest) => rest.split_once('-').map(|(version, name)| (name, version)),
        None => base.split_once('-'),
    };
    if let Some((name @ ("astra" | "sol" | "terra" | "luna"), version)) = parts
        && version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        let initial = name[..1].to_ascii_uppercase();
        let digits = version.replace('.', "");
        return format!("{initial}{digits}{fast}{effort}");
    }
    format!("{model} {effort}").trim_end().to_owned()
}

pub fn limits_text() -> String {
    let path = env::var_os("CODEX_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")))
        .map(|dir| dir.join("cc-status-line.json"));
    let windows = path.as_deref().and_then(cached).unwrap_or_else(|| {
        let limits = fetch().unwrap_or_default();
        let windows = parse_windows(&limits);
        if let Some(path) = path {
            let tmp = path.with_extension(format!("{}.tmp", process::id()));
            if fs::write(&tmp, serde_json::json!(windows).to_string()).is_ok() {
                let _ = fs::rename(tmp, path);
            }
        }
        windows
    });
    render(&windows)
}

type Window = (i64, f64, Option<i64>);

fn parse_windows(limits: &Value) -> Vec<Window> {
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|key| {
            let window = &limits[key];
            let duration = window["windowDurationMins"].as_i64()?;
            if !matches!(duration, FIVE_HOURS_MIN | SEVEN_DAYS_MIN) {
                return None;
            }
            Some((
                duration,
                window["usedPercent"].as_f64()?,
                window["resetsAt"].as_i64(),
            ))
        })
        .collect()
}

fn cached(path: &Path) -> Option<Vec<Window>> {
    let age = path.metadata().ok()?.modified().ok()?.elapsed().ok()?;
    if age >= Duration::from_secs(60) {
        return None;
    }
    let windows: Vec<Window> = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let now = chrono::Utc::now().timestamp();
    if windows
        .iter()
        .any(|(_, _, reset)| reset.is_some_and(|t| t <= now))
    {
        return None;
    }
    Some(windows)
}

fn render(windows: &[Window]) -> String {
    let mut parts = vec!["Codex".to_owned()];
    for (duration, label) in [(FIVE_HOURS_MIN, "5h"), (SEVEN_DAYS_MIN, "7d")] {
        if let Some(&(_, used, reset)) = windows.iter().find(|w| w.0 == duration) {
            let left = reset.and_then(minutes_until);
            if reset.is_none() || left.is_some() {
                parts.push(meter(label, used, left, Some(duration)));
            }
        }
    }
    if parts.len() == 1 {
        return "Codex --".into();
    }
    parts.join(" ")
}

fn fetch() -> Option<Value> {
    let executable = if Path::new(BUNDLED).is_file() {
        BUNDLED
    } else {
        "codex"
    };
    let mut child = Command::new(executable)
        .arg("app-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let (tx, rx) = mpsc::channel();
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    thread::spawn(move || {
        let requests = br#"{"id":1,"method":"initialize","params":{"clientInfo":{"name":"cc-status-line","version":"1.0"}}}
{"method":"initialized"}
{"id":2,"method":"account/rateLimits/read","params":{}}
"#;
        if input.write_all(requests).is_ok() {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(response) = serde_json::from_str::<Value>(&line)
                    && response["id"] == 2
                {
                    let _ = tx.send(response["result"]["rateLimits"].clone());
                    break;
                }
            }
        }
    });
    let result = rx.recv_timeout(Duration::from_secs(2)).ok();
    let _ = child.kill();
    let _ = child.wait();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn weekly_only_plan() {
        let text = render(&parse_windows(&json!({
            "primary": {"usedPercent": 32, "windowDurationMins": 10080},
            "secondary": null
        })));
        assert!(text.contains("Codex") && text.contains("7d") && text.contains("32%"));
        assert!(!text.contains("5h"));
    }

    #[test]
    fn duration_selects_meter_even_in_reverse_order() {
        let text = render(&parse_windows(&json!({
            "primary": {"usedPercent": 45, "windowDurationMins": 10080},
            "secondary": {"usedPercent": 19, "windowDurationMins": 300, "resetsAt": chrono::Utc::now().timestamp() + 7200}
        })));
        let (short, week) = text.split_once("7d").unwrap();
        assert!(short.contains("5h") && short.contains("19%") && short.contains("↻"));
        assert!(week.contains("45%"));
    }

    #[test]
    fn unknown_and_expired_windows_are_hidden() {
        let windows = parse_windows(&json!({
            "primary": {"usedPercent": 76, "windowDurationMins": 1440},
            "secondary": {"usedPercent": 95, "windowDurationMins": 300, "resetsAt": 1}
        }));
        assert_eq!(render(&windows), "Codex --");
    }
}
