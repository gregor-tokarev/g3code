use super::*;

// Only Codex owns session approvals. Do not cache them here or opt into a
// persistent execpolicy or network amendment offered alongside a decision.
const APPROVAL_DECISIONS: [(&str, &str); 4] = [
    ("Allow once", "accept"),
    ("Decline", "decline"),
    ("Cancel", "cancel"),
    ("Always allow this session", "acceptForSession"),
];

pub(super) async fn approval(
    session: &mut Session,
    params: &Value,
    detail: String,
) -> Result<Value> {
    // Older command requests and file-change requests omit this optional list.
    let allowed = |decision: &str| match &params["availableDecisions"] {
        Value::Null => true,
        // T3 also lets the user refuse an individual command when Codex
        // lists only Accept and Cancel. Cancel would abandon the entire turn.
        Value::Array(choices) => {
            decision == "decline" || choices.iter().any(|v| v.as_str() == Some(decision))
        }
        _ => false,
    };
    let choices: Vec<_> = APPROVAL_DECISIONS
        .iter()
        .filter(|(_, decision)| allowed(decision))
        .map(|(label, _)| (*label).to_owned())
        .collect();
    if choices.is_empty() {
        bail!("Codex offered no supported approval decisions");
    }
    let answer = session.ask(detail, choices).await?;
    let (_, decision) = APPROVAL_DECISIONS
        .iter()
        .find(|(label, decision)| answer == *label && allowed(decision))
        .context("Unsupported approval response")?;
    Ok(json!({"decision":decision}))
}

fn permission_lines(profile: &Value) -> Vec<String> {
    let mut lines = std::collections::BTreeSet::new();
    if profile["network"]["enabled"] == true {
        lines.insert("Network access".to_owned());
    }
    let fs = &profile["fileSystem"];
    for access in ["read", "write"] {
        for path in fs[access].as_array().into_iter().flatten() {
            lines.insert(format!("{access} {path}"));
        }
    }
    for entry in fs["entries"].as_array().into_iter().flatten() {
        let path = &entry["path"];
        let label = match s(&path["type"]) {
            "path" => path["path"].to_string(),
            "glob_pattern" => format!("pattern {}", path["pattern"]),
            "special" => path["value"].to_string(),
            _ => path.to_string(),
        };
        lines.insert(format!("{} {label}", s(&entry["access"])));
    }
    lines.into_iter().collect()
}

pub(super) async fn permissions(session: &mut Session, p: &Value, origin: &str) -> Result<Value> {
    let profile = &p["permissions"];
    let lines = permission_lines(profile);
    let mut choices = vec!["Allow for this turn".into(), "Decline".into()];
    if !session.prompt.selection.plan {
        choices.push("Always allow this session".into());
    }
    // The same profile is returned verbatim. Never infer broader grants from
    // working directories, or approve an extension we couldn't display.
    let supported = |v: &Value, keys: &[&str]| {
        v.is_null()
            || v.as_object()
                .is_some_and(|v| v.keys().all(|k| keys.contains(&k.as_str())))
    };
    if lines.is_empty()
        || !supported(profile, &["network", "fileSystem"])
        || !supported(&profile["network"], &["enabled"])
        || !supported(
            &profile["fileSystem"],
            &["entries", "read", "write", "globScanMaxDepth"],
        )
    {
        session
            .notice(&format!(
                "{origin}Codex requested permissions G3 couldn't display. No access was granted."
            ))
            .await?;
        return Ok(json!({"permissions":{}, "scope":"turn"}));
    }
    let detail = format!(
        "{origin}Extra access for this turn\n{}\n{}\n{}",
        lines.join("\n"),
        s(&p["reason"]),
        s(&p["cwd"])
    );
    Ok(match session.ask(detail, choices).await?.as_str() {
        "Allow for this turn" => json!({"permissions":profile,"scope":"turn"}),
        "Always allow this session" => json!({"permissions":profile,"scope":"session"}),
        _ => json!({"permissions":{},"scope":"turn"}),
    })
}

fn options(schema: &Value) -> Vec<(String, String)> {
    if schema["type"] == "boolean" {
        return vec![("Yes".into(), "true".into()), ("No".into(), "false".into())];
    }
    let spec = if schema["type"] == "array" {
        &schema["items"]
    } else {
        schema
    };
    let entries = spec["enum"]
        .as_array()
        .or_else(|| spec["oneOf"].as_array())
        .or_else(|| spec["anyOf"].as_array());
    entries
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, entry)| {
            let value = entry.as_str().or_else(|| entry["const"].as_str())?;
            let title = entry["title"]
                .as_str()
                .or_else(|| spec["enumNames"][i].as_str());
            let label = match title {
                Some(label) if label != value && !label.is_empty() => format!("{label} ({value})"),
                _ => value.to_owned(),
            };
            Some((format!("{}. {label}", i + 1), value.to_owned()))
        })
        .collect()
}

// A full-access turn can confirm a tool call, but it cannot fill in an
// arbitrary form, opt into persistent approval, or verify a device.
fn one_time_value(key: &str, field: &Value) -> Option<Value> {
    if field["type"] == "boolean" {
        return matches!(
            key.to_ascii_lowercase().as_str(),
            "persist"
                | "remember"
                | "always"
                | "session"
                | "allowpersistentapproval"
                | "alwaysallow"
        )
        .then_some(Value::Bool(false));
    }
    if !field["type"].is_null() && field["type"] != "string" {
        return None;
    }
    options(field)
        .into_iter()
        .map(|(_, value)| value)
        .find(|value| {
            matches!(
                value
                    .trim()
                    .to_ascii_lowercase()
                    .replace(['_', '-', ' '], "")
                    .as_str(),
                "once"
                    | "accept"
                    | "allow"
                    | "approve"
                    | "allowonce"
                    | "acceptonce"
                    | "approveonce"
                    | "allowthistime"
                    | "acceptthistime"
                    | "approvethistime"
                    | "allowonceonly"
                    | "acceptonceonly"
                    | "approveonceonly"
            )
        })
        .map(Value::String)
}

enum Field {
    Value(Value),
    Omit,
    Decline,
    Cancel,
}

// All form values stay out of the transcript, including free text. Keep
// control labels distinct from a server-supplied option with the same name.
async fn ask_field(
    session: &mut Session,
    detail: &str,
    key: &str,
    field: &Value,
    required: bool,
) -> Result<Field> {
    let mut values = options(field);
    let kind = field["type"].as_str().unwrap_or("string");
    let free = values.is_empty() && matches!(kind, "string" | "integer" | "number");
    if !free && values.is_empty() {
        if !required {
            return Ok(Field::Omit);
        }
        session.notice("This MCP form needs an unsupported field. G3 cancelled it without submitting answers.").await?;
        return Ok(Field::Cancel);
    }
    let title = field["title"].as_str().unwrap_or(key);
    let prompt = format!(
        "{detail}\n{title} ({key}, {kind})\n{}",
        s(&field["description"])
    );
    let mut selected = Vec::new();
    let mut hint = String::new();
    loop {
        let mut choices = values
            .iter()
            .map(|(label, _)| label.clone())
            .collect::<Vec<_>>();
        if kind == "array" && selected.len() as u64 >= field["minItems"].as_u64().unwrap_or(0) {
            choices.push("Done".into());
        }
        if !required {
            choices.push("Skip field".into());
        }
        choices.extend(["Decline".into(), "Cancel".into()]);
        let input = if free {
            QuestionInput::Private
        } else {
            QuestionInput::Choice
        };
        let reply = session
            .ask_with(format!("{prompt}{hint}"), choices, input)
            .await?;
        let answer = reply.text;
        if !reply.literal {
            match answer.as_str() {
                "Cancel" => return Ok(Field::Cancel),
                "Decline" => return Ok(Field::Decline),
                "Skip field" if !required => return Ok(Field::Omit),
                "Done" if kind == "array" => return Ok(Field::Value(Value::Array(selected))),
                _ => (),
            }
        }
        if let Some(i) = values.iter().position(|(label, _)| label == &answer) {
            let (_, value) = values.remove(i);
            if kind == "array" {
                selected.push(json!(value));
                if values.is_empty()
                    || selected.len() as u64 >= field["maxItems"].as_u64().unwrap_or(u64::MAX)
                {
                    return Ok(Field::Value(Value::Array(selected)));
                }
                hint = format!("\n{} selected. Choose another or finish.", selected.len());
                continue;
            }
            return Ok(Field::Value(if kind == "boolean" {
                json!(value == "true")
            } else {
                json!(value)
            }));
        }
        if kind == "string" {
            let n = answer.chars().count() as u64;
            let min = field["minLength"].as_u64().unwrap_or(0);
            let max = field["maxLength"].as_u64().unwrap_or(u64::MAX);
            if (min..=max).contains(&n) {
                return Ok(Field::Value(Value::String(answer)));
            }
            hint = format!(
                "\nEnter {} characters.",
                if n < min {
                    format!("at least {min}")
                } else {
                    format!("at most {max}")
                }
            );
        } else {
            if let Ok(value) = serde_json::from_str::<serde_json::Number>(&answer)
                && (kind == "number" || value.is_i64() || value.is_u64())
                && let Some(n) = value.as_f64()
                && field["minimum"].as_f64().is_none_or(|min| n >= min)
                && field["maximum"].as_f64().is_none_or(|max| n <= max)
            {
                return Ok(Field::Value(Value::Number(value)));
            }
            hint = format!("\nEnter a valid {kind}.");
        }
    }
}

pub(super) async fn mcp(session: &mut Session, p: &Value, origin: &str) -> Result<Value> {
    let server = s(&p["serverName"]);
    let detail = format!("{origin}MCP · {server}\n{}", s(&p["message"]));
    let cancel = json!({"action":"cancel"});
    let decline = json!({"action":"decline"});
    if p["mode"] == "url" {
        let prompt = format!(
            "{detail}\n{}\nOnly confirm after completing the request at this address.",
            s(&p["url"])
        );
        return Ok(
            match session
                .ask(
                    prompt,
                    vec!["Completed".into(), "Decline".into(), "Cancel".into()],
                )
                .await?
                .as_str()
            {
                "Completed" => json!({"action":"accept"}),
                "Decline" => decline,
                _ => cancel,
            },
        );
    }
    let schema = &p["requestedSchema"];
    let fields = schema["properties"].as_object();
    let required = schema["required"].as_array();
    if !matches!(s(&p["mode"]), "form" | "openai/form" | "openaiForm")
        || !schema.is_object()
        || (!schema["properties"].is_null() && fields.is_none())
        || (!schema["required"].is_null() && required.is_none())
        || required
            .into_iter()
            .flatten()
            .any(|k| !fields.is_some_and(|f| f.contains_key(s(k))))
    {
        let mode = s(&p["mode"]);
        session.notice(&format!("{origin}MCP · {server} requested {mode}. G3 cannot complete this verification and cancelled the request.")).await?;
        return Ok(cancel);
    }
    let mut content = json!({});
    let mut interactive = Vec::new();
    for (key, field) in fields.into_iter().flatten() {
        if let Some(value) = one_time_value(key, field) {
            content[key] = value;
        } else {
            interactive.push((key, field));
        }
    }
    let selection = &session.prompt.selection;
    if !interactive.is_empty()
        || !origin.is_empty()
        || selection.permission != Permission::FullAccess
        || selection.plan
    {
        match session
            .ask(
                detail.clone(),
                vec!["Allow once".into(), "Decline".into(), "Cancel".into()],
            )
            .await?
            .as_str()
        {
            "Allow once" => (),
            "Decline" => return Ok(decline),
            _ => return Ok(cancel),
        }
    }
    for (key, field) in interactive {
        let needed = required.is_some_and(|v| v.iter().any(|k| k == key));
        match ask_field(session, &detail, key, field, needed).await? {
            Field::Value(value) => content[key] = value,
            Field::Omit => (),
            Field::Decline => return Ok(decline),
            Field::Cancel => return Ok(cancel),
        }
    }
    Ok(json!({"action":"accept","content":content}))
}
