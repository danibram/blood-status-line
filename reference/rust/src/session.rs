use serde_json::{Value, json};
use std::env;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub(super) fn snapshot() -> Option<Value> {
    let home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")))?;
    let cwd = env::current_dir().ok()?;
    let id = env::var("CODEX_THREAD_ID").ok().filter(|id| !id.is_empty());
    let suffix = id.as_ref().map(|id| format!("-{id}.jsonl"));
    let mut files = WalkDir::new(home.join("sessions"))
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter(|e| {
            let name = e.file_name().to_string_lossy();
            name.starts_with("rollout-") && name.ends_with(suffix.as_deref().unwrap_or(".jsonl"))
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.into_path())))
        .collect::<Vec<_>>();
    files.sort_unstable_by_key(|(time, _)| std::cmp::Reverse(*time));
    files.into_iter().find_map(|(_, file)| {
        let reader = BufReader::new(File::open(file).ok()?);
        read_session(reader, &cwd, id.as_deref())
    })
}

fn read_session(reader: impl BufRead, cwd: &Path, id: Option<&str>) -> Option<Value> {
    let mut lines = reader.lines();
    let header: Value = serde_json::from_str(&lines.next()?.ok()?).ok()?;
    let meta = &header["payload"];
    if header["type"] != "session_meta"
        || match id {
            Some(id) => meta["id"] != id,
            None => {
                Path::new(meta["cwd"].as_str()?) != cwd || meta["source"].get("subagent").is_some()
            }
        }
    {
        return None;
    }
    let mut model = Value::Null;
    let mut context = Value::Null;
    let mut limits = Value::Null;
    for line in lines.map_while(Result::ok) {
        if !line.contains("\"turn_context\"") && !line.contains("\"token_count\"") {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let payload = &event["payload"];
        match event["type"].as_str() {
            Some("turn_context") => {
                model =
                    json!({"display_name": payload["model"], "reasoning_level":payload["effort"]});
            }
            Some("event_msg") if payload["type"] == "token_count" => {
                let info = &payload["info"];
                if !info.is_null() {
                    context = json!({"used_tokens":info["last_token_usage"]["total_tokens"],
                                     "context_window_size":info["model_context_window"]});
                }
                let rate = &payload["rate_limits"];
                if rate["limit_id"] == "codex" {
                    limits = json!([{"limit_id":"codex","primary_limit":rate["primary"],
                                     "secondary_limit":rate["secondary"]}]);
                }
            }
            _ => {}
        }
    }
    Some(
        json!({"thread":{"model":model, "workspace":{"cwd":meta["cwd"]},
        "usage":{"context":context}}, "account":{"rate_limits":limits}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_requested_thread_or_project_supplies_usage() {
        let log = br#"{"type":"session_meta","payload":{"id":"a","cwd":"/repo"}}
{"type":"turn_context","payload":{"model":"gpt-6","effort":"high"}}
{"type":"event_msg","payload":{"type":"token_count","info":{"model_context_window":250,"last_token_usage":{"total_tokens":100}},"rate_limits":{"limit_id":"codex","primary":{"window_minutes":10080,"used_percent":70}}}}
{"type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":null}}
{"type":"event_msg""#;
        let load = |cwd: &str, id| read_session(&log[..], Path::new(cwd), id);
        assert!(load("/elsewhere", None).is_none());
        assert!(load("/repo", Some("b")).is_none());
        let state = load("/repo", None).unwrap();
        assert_eq!(load("/elsewhere", Some("a")).unwrap(), state);
        let usage = crate::footer::usage_from_state(&state);
        assert_eq!(usage.model.as_deref(), Some("gpt-6"));
        assert_eq!(usage.context_percent, Some(40.0));
        assert_eq!(usage.week_used_percent, Some(70.0));
        assert_eq!(usage.window_used_percent, None);
    }
}
