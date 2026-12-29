use super::{
    Cell, FIVE_HOURS_MIN, SEVEN_DAYS_MIN, UsageInfo, cells, format_left_minutes, header,
    level_color, minutes_until,
};
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

const URI: &str = "ui://cc-status-line/footer";
const NAME: &str = "cc-status-line";
const TOOL: &str = "statusline";

pub fn serve() {
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().split(b'\n') {
        let Ok(line) = line else { break };
        let Some(reply) = reply(&line) else { continue };
        if writeln!(stdout, "{reply}")
            .and_then(|_| stdout.flush())
            .is_err()
        {
            break;
        }
    }
}

fn reply(line: &[u8]) -> Option<Value> {
    let mut response = json!({"jsonrpc":"2.0", "id":null});
    let result = match serde_json::from_slice::<Value>(line) {
        Err(_) => Err((-32700, "Parse error")),
        Ok(request) => match request["method"].as_str() {
            None => Err((-32600, "Invalid request")),
            Some(method) => {
                response["id"] = request.get("id")?.clone();
                respond(method, &request["params"])
            }
        },
    };
    match result {
        Ok(value) => response["result"] = value,
        Err((code, message)) => response["error"] = json!({"code":code,"message":message}),
    }
    Some(response)
}

fn respond(method: &str, params: &Value) -> Result<Value, (i32, &'static str)> {
    Ok(match method {
        "initialize" => json!({
            "protocolVersion":"2025-06-18",
            "capabilities":{"tools":{}, "resources":{}},
            "serverInfo":{"name":NAME, "version":env!("CARGO_PKG_VERSION")}
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools":[{
            "name":TOOL, "title":NAME,
            "description":"Show the current model, workspace and usage in the Codex footer.",
            "inputSchema":{"type":"object", "properties":{}},
            "_meta":{"openai/ui":{"entrypoints":[{"type":"statusline", "resourceUri":URI}]}}
        }]}),
        "tools/call" if params["name"] == TOOL => json!({
            "content":[{"type":"text", "text":format!("The statusline resource is {URI}.")}]
        }),
        "resources/list" => json!({"resources":[{
            "name":"footer", "uri":URI, "mimeType":"application/json"
        }]}),
        "resources/templates/list" => json!({"resourceTemplates":[]}),
        "resources/read" if params["uri"] == URI => {
            let state = &params["_meta"]["com.openai/codex-statusline-state"];
            json!({"contents":[{
                "uri":URI, "mimeType":"application/json", "text":render(state).to_string()
            }]})
        }
        "tools/call" | "resources/read" => return Err((-32602, "Invalid parameters")),
        _ => return Err((-32601, "Method not found")),
    })
}

fn text(color: &str, label: &str) -> Value {
    json!({"type":"text", "props":{"color":color}, "children":[label.replace(char::is_control, "")]})
}

fn meter(label: &str, pct: f64, left: Option<i64>, window: Option<i64>) -> Value {
    let color = level_color(pct, ["green", "yellow", "red"]);
    let mut parts = vec![text("status-metadata", &format!("{label} "))];
    for cell in cells(pct.clamp(0.0, 100.0), left, window) {
        parts.push(match cell {
            Cell::Marker { .. } => text("accent", "│"),
            Cell::Empty => text("status-metadata", "░"),
            Cell::Full => text(color, "█"),
            Cell::Partial(ch) => text(color, &ch.to_string()),
        });
    }
    parts.push(text(color, &format!(" {pct:.0}%")));
    if let Some(left) = left {
        parts.push(text(
            "status-metadata",
            &format!(" ↻{}", format_left_minutes(left)),
        ));
    }
    json!({"type":"text", "props":{"preserveWhitespace":true}, "children":parts})
}

pub fn usage_from_state(state: &Value) -> UsageInfo {
    let thread = &state["thread"];
    let model = &thread["model"];
    let context = &thread["usage"]["context"];
    let context_percent = context["used_percentage"].as_f64().or_else(|| {
        let size = context["context_window_size"].as_f64()?;
        let used = context["used_tokens"].as_f64()?;
        (size > 0.0).then(|| used / size * 100.0)
    });

    let limits = state["account"]["rate_limits"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let selected = limits
        .iter()
        .find(|l| l["limit_id"] == "codex")
        .or_else(|| limits.iter().find(|l| l["limit_id"].is_null()));
    let window = |minutes: i64| {
        let window = selected.and_then(|limit| {
            [&limit["primary_limit"], &limit["secondary_limit"]]
                .into_iter()
                .find(|w| w["window_minutes"] == minutes)
        });
        let Some(window) = window else {
            return (None, None);
        };
        let reset = window["resets_at"].as_i64();
        let left = reset.and_then(minutes_until);
        if reset.is_some() && left.is_none() {
            return (None, None);
        }
        (window["used_percent"].as_f64(), left)
    };
    let (window_used_percent, window_remaining_minutes) = window(FIVE_HOURS_MIN);
    let (week_used_percent, week_remaining_minutes) = window(SEVEN_DAYS_MIN);
    UsageInfo {
        model: model["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| model["display_name"].as_str().filter(|s| !s.is_empty()))
            .map(|s| s.replace(char::is_control, "")),
        effort_level: model["reasoning_level"].as_str().map(str::to_owned),
        session_cwd: thread["workspace"]["cwd"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(Into::into),
        session_cost_usd: thread["usage"]["cost"]["total_cost_usd"].as_f64(),
        context_percent,
        window_used_percent,
        window_remaining_minutes,
        week_used_percent,
        week_remaining_minutes,
        ..UsageInfo::default()
    }
}

fn render(state: &Value) -> Value {
    let usage = usage_from_state(state);
    let mut fields: Vec<_> = header(&usage, super::Source::Codex)
        .into_iter()
        .map(|(color, label)| text(color, &label))
        .collect();
    if usage.context_percent.is_some()
        || usage.window_used_percent.is_some()
        || usage.week_used_percent.is_some()
    {
        fields.push(text("status-metadata", "·"));
    }
    if let Some(pct) = usage.context_percent {
        fields.push(meter("ctx", pct, None, None));
    }
    if let Some(pct) = usage.window_used_percent {
        fields.push(meter(
            "5h",
            pct,
            usage.window_remaining_minutes,
            Some(FIVE_HOURS_MIN),
        ));
    }
    if let Some(pct) = usage.week_used_percent {
        fields.push(meter(
            "7d",
            pct,
            usage.week_remaining_minutes,
            Some(SEVEN_DAYS_MIN),
        ));
    }
    json!({"type":"row", "props":{"gap":1,"rowGap":0,"wrap":"wrap"}, "children":fields})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn footer(state: Value) -> String {
        let request = json!({"method":"resources/read", "id":4, "params":{
            "uri":"ui://cc-status-line/footer",
            "_meta":{"com.openai/codex-statusline-state":state}
        }});
        let response = reply(request.to_string().as_bytes()).unwrap();
        let resource = &response["result"]["contents"][0];
        assert_eq!(resource["mimeType"], "application/json");
        let row: Value = serde_json::from_str(resource["text"].as_str().unwrap()).unwrap();
        assert_eq!(row["type"], "row");
        assert_eq!(row["props"]["rowGap"], 0);
        fn visible(node: &Value) -> String {
            if let Some(s) = node.as_str() {
                return s.to_owned();
            }
            let gap = if node["type"] == "row" { " " } else { "" };
            node["children"]
                .as_array()
                .unwrap()
                .iter()
                .map(visible)
                .collect::<Vec<_>>()
                .join(gap)
        }
        visible(&row)
    }

    #[test]
    fn primary_can_be_weekly_without_a_five_hour_limit() {
        let state = json!({
            "thread":{"model":{"display_name":"GPT-6.3-Astra", "reasoning_level":"high"}},
            "account":{"rate_limits":[
                {"limit_id":"other","primary_limit":{"window_minutes":300,"used_percent":10}},
                {"limit_id":"codex","primary_limit":{"window_minutes":10080,"used_percent":50},"secondary_limit":null}
            ]}
        });
        assert_eq!(footer(state), "A63H · 7d ███░░░ 50%");
        assert_eq!(footer(json!({})), "Codex");
    }

    #[test]
    fn expired_limits_do_not_survive_the_reset() {
        let state = json!({"account":{"rate_limits":[{"limit_id":"codex","primary_limit":{
            "window_minutes":10080,"used_percent":100,"resets_at":1
        }}]}});
        assert_eq!(footer(state), "Codex");
    }

    #[test]
    fn context_cost_and_reset_follow_the_current_snapshot() {
        let state = json!({
            "thread":{"usage":{"cost":{"total_cost_usd":1.5},"context":{"used_tokens":25,"context_window_size":100}}},
            "account":{"rate_limits":[{"limit_id":"codex","primary_limit":{
                "window_minutes":300,"used_percent":110,"resets_at":chrono::Utc::now().timestamp()+7200
            }}]}
        });
        assert!(footer(state).starts_with("Codex $1.50 · ctx █▌░░░░ 25% 5h ███│██ 110% ↻"));
    }

    #[test]
    fn notifications_are_silent_and_invalid_requests_return_errors() {
        assert!(reply(br#"{"method":"notifications/initialized"}"#).is_none());
        assert_eq!(reply(b"{").unwrap()["error"]["code"], -32700);
        let invalid =
            reply(br#"{"id":"a","method":"resources/read","params":{"uri":"wrong"}}"#).unwrap();
        assert_eq!(invalid["id"], "a");
        assert_eq!(invalid["error"]["code"], -32602);
    }
}
