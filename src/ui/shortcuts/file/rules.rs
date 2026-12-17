use super::*;
use condition::{Condition, default_condition};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Rule {
    key: String,
    command: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    when: String,
}

pub(super) fn editable(id: &str) -> bool {
    !matches!(id, "settings.open" | "thread.rename") && COMMANDS.iter().any(|c| c.0 == id)
}

fn key_name(token: &str) -> String {
    match token {
        "arrowleft" => "Left".into(),
        "arrowright" => "Right".into(),
        "arrowup" => "Up".into(),
        "arrowdown" => "Down".into(),
        "esc" => "Escape".into(),
        _ => {
            let mut key = token.to_owned();
            if let Some(first) = key.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            key
        }
    }
}

fn shortcut(text: &str) -> Option<String> {
    let lower = text.trim().to_lowercase();
    let mut tokens = lower.split('+').map(str::trim).collect::<Vec<_>>();
    if tokens.ends_with(&["", ""]) {
        tokens.truncate(tokens.len() - 2);
        tokens.push("+");
    }
    let mut key = None;
    let mut parts = [false; 5];
    for token in tokens {
        match token {
            "mod" => parts[0] = true,
            "cmd" | "meta" => parts[1] = true,
            "ctrl" | "control" => parts[2] = true,
            "alt" | "option" => parts[3] = true,
            "shift" => parts[4] = true,
            "" => return None,
            _ if key.is_none() && !token.contains(char::is_whitespace) => {
                key = Some(key_name(token));
            }
            _ => return None,
        }
    }
    let mut out = String::new();
    for (label, active) in ["Mod+", "Cmd+", "Ctrl+", "Alt+", "Shift+"]
        .into_iter()
        .zip(parts)
    {
        if active {
            out.push_str(label);
        }
    }
    out.push_str(&key?);
    Some(out)
}

fn add(rows: &mut Vec<Rule>, id: &'static str, key: &str, when: &str, default: &str) {
    let (key, when) = if key.is_empty() {
        (default, "false")
    } else {
        (key, when)
    };
    if key.is_empty() {
        return;
    }
    let key = key
        .split('+')
        .map(|t| match t {
            "Super" => "meta".into(),
            "Up" | "Right" | "Down" | "Left" => format!("arrow{t}").to_lowercase(),
            _ => t.to_lowercase(),
        })
        .collect::<Vec<_>>()
        .join("+");
    rows.push(Rule {
        key,
        command: external_command(id).into(),
        when: when.into(),
    });
}

fn effective(legacy: &BTreeMap<String, String>, rules: &[ShortcutRule]) -> Vec<Rule> {
    let mut rows = Vec::new();
    for &(id, _, default) in COMMANDS {
        if !editable(id) || rules.iter().any(|r| r.slot == 0 && r.command == id) {
            continue;
        }
        let key = legacy.get(id).map_or(default, String::as_str);
        // The condition editor displays explicit grouping for these rules.
        // T3 writes the defaults without the redundant parentheses.
        let when = match id {
            "composer.sendAndNextThread" => "composerFocus && !draftThreadRoute && !turnRunning",
            "thread.steerQueuedMessageAlternate" => {
                "!terminalFocus && (!editableFocus || composerFocus) && (isMac || !composerFocus || composerEmpty)"
            }
            _ => default_condition(id),
        };
        add(&mut rows, id, key, when, default);
    }
    // Overrides stay last so the same shortcut wins after a restart.
    for entry in rules {
        if let Some(&(id, _, default)) = COMMANDS.iter().find(|c| c.0 == entry.command)
            && editable(id)
        {
            add(&mut rows, id, &entry.key, &entry.when, default);
        }
    }
    rows
}

pub(super) fn encode(options: &Options, previous: &BindingFile) -> Result<Vec<u8>> {
    let mut rows = effective(&options.keybindings, &options.shortcut_rules);
    if let Some(raw) = &previous.accepted {
        // A user can store just the overrides. Keep untouched rows in place
        // and append the edited shortcut, without expanding unrelated defaults.
        let old = effective(&previous.legacy, &previous.rules);
        let changed: HashSet<_> = rows
            .iter()
            .chain(old.iter())
            .filter(|item| {
                let same = |r: &&Rule| r.command == item.command;
                !rows.iter().filter(same).eq(old.iter().filter(same))
            })
            .map(|r| r.command.clone())
            .collect();
        rows.retain(|r| changed.contains(&r.command));
        let mut retained = Vec::new();
        for value in entries(raw)? {
            let saved: Rule = serde_json::from_value(value)?;
            if changed.contains(&saved.command) {
                let Some(i) = rows.iter().position(|r| {
                    r.command == saved.command
                        && shortcut(&r.key) == shortcut(&saved.key)
                        && Condition::parse(&r.when) == Condition::parse(&saved.when)
                }) else {
                    continue;
                };
                rows.remove(i);
            }
            retained.push(saved);
        }
        retained.extend(rows);
        rows = retained;
    }
    let mut bytes = serde_json::to_vec_pretty(&rows)?;
    bytes.push(b'\n');
    let (_, invalid) = decode(&bytes)?;
    ensure!(!invalid, "Invalid keybinding rule.");
    Ok(bytes)
}

// Removing a custom rule restores inherited defaults only when this was the
// last rule for that command. Reset replaces the row with the chosen default,
// deduplicating it and moving it last for shortcut precedence.
pub(super) fn remove_custom(
    workspace: &Workspace,
    id: BindingId,
    reset: bool,
) -> Result<(Vec<u8>, Vec<ShortcutRule>)> {
    let options = &workspace.state.options;
    let mut rows = match &workspace.binding_file.accepted {
        Some(bytes) => entries(bytes)?
            .into_iter()
            .map(serde_json::from_value)
            .collect::<Result<Vec<Rule>, _>>()?,
        None => effective(&options.keybindings, &options.shortcut_rules),
    };
    let key = workspace.key_for(id);
    let (key, when) = if key.is_empty() {
        (
            workspace
                .binding_default(id)
                .context("Missing default shortcut.")?
                .1,
            "false",
        )
    } else {
        (key, workspace.when_for(id))
    };
    let command = external_command(id.command);
    let mut remove = |key: &str, when: &str| {
        let condition = Condition::parse(when);
        rows.retain(|row| {
            row.command != command
                || shortcut(&row.key).as_deref() != Some(key)
                || Condition::parse(&row.when) != condition
        });
    };
    remove(key, when);
    if reset {
        let (name, key) = workspace
            .binding_default(id)
            .context("Missing default shortcut.")?;
        let when = default_condition(name);
        remove(key, when);
        add(&mut rows, name, key, when, key);
    }
    let mut bytes = serde_json::to_vec_pretty(&rows)?;
    bytes.push(b'\n');
    let (parsed, invalid) = decode(&bytes)?;
    ensure!(!invalid, "Invalid keybinding rule.");
    Ok((bytes, parsed))
}

fn entries(bytes: &[u8]) -> Result<Vec<serde_json::Value>> {
    let mut rows = read_entries(bytes)?;
    // Previous versions exported this command even in the default shortcut
    // file. Ignore it on load and omit it the next time the user saves.
    rows.retain(|row| row.get("command").and_then(|v| v.as_str()) != Some("composer.dictation"));
    Ok(rows)
}

fn read_entries(bytes: &[u8]) -> Result<Vec<serde_json::Value>> {
    let text = std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}');
    if let Ok(rows) = serde_json::from_str(text) {
        return Ok(rows);
    }
    // Like T3, allow comments and trailing commas. Match quoted strings
    // first to leave e.g. slash and quote key tokens alone.
    let comments = regex::Regex::new(r#"("(?:[^"\\]|\\.)*")|//[^\r\n]*|/\*(?s:.*?)\*/"#)?;
    let text = comments.replace_all(text, |c: &regex::Captures| {
        c.get(1).map_or(" ", |s| s.as_str()).to_owned()
    });
    let commas = regex::Regex::new(r#"("(?:[^"\\]|\\.)*"|[\[\{]\s*,)|,(\s*[\}\]])"#)?;
    let rows = serde_json::from_str(&commas.replace_all(&text, "$1$2"))?;
    Ok(rows)
}

fn parse(value: serde_json::Value) -> Option<Rule> {
    let mut row: Rule = serde_json::from_value(value).ok()?;
    if row.key.chars().count() > 64
        || row.when.chars().count() > 256
        || !COMMANDS
            .iter()
            .any(|c| external_command(c.0) == row.command && editable(c.0))
    {
        return None;
    }
    row.key = shortcut(&row.key)?;
    row.when = Condition::parse(&row.when)
        .ok()?
        .map(|c| c.to_string())
        .unwrap_or_default();
    Some(row)
}

pub(super) fn decode(bytes: &[u8]) -> Result<(Vec<ShortcutRule>, bool)> {
    let raw = entries(bytes)
        .context("expected JSON array (SchemaError: Expected a valid JSON string)")?;
    let count = raw.len();
    ensure!(count <= 256, "At most 256 shortcuts are supported.");
    let rows: Vec<_> = raw.into_iter().filter_map(parse).collect();
    let invalid = rows.len() != count;
    let mut exact = HashSet::new();
    for row in &rows {
        if let Some(&(id, _, _)) = COMMANDS
            .iter()
            .find(|c| external_command(c.0) == row.command && c.2 == row.key)
        {
            exact.insert(id);
        }
    }
    let mut used = HashSet::new();
    let mut rules = Vec::new();
    for (i, row) in rows.into_iter().enumerate() {
        // A single T3 command can name multiple built-in rows. Reserve exact
        // shortcuts before matching edited siblings by condition and order.
        let &(id, _, default) = COMMANDS
            .iter()
            .filter(|c| external_command(c.0) == row.command)
            .min_by_key(|&&(id, _, key)| {
                (
                    used.contains(id),
                    key != row.key,
                    exact.contains(id),
                    default_condition(id) != row.when,
                )
            })
            .context("Unknown command.")?;
        let primary = used.insert(id);
        let condition = default_condition(id);
        if primary
            && row.key == default
            && Condition::parse(condition) == Condition::parse(&row.when)
        {
            continue;
        }
        let disabled = primary && row.key == default && row.when == "false";
        rules.push(ShortcutRule {
            command: id.into(),
            key: if disabled { String::new() } else { row.key },
            when: if disabled { condition.into() } else { row.when },
            slot: if primary { 0 } else { i as u64 + 1 },
        });
    }
    // Defining any row for a command replaces all inherited shortcuts for it.
    for &(id, _, default) in COMMANDS {
        if !default.is_empty()
            && !used.contains(id)
            && used
                .iter()
                .any(|&s| external_command(s) == external_command(id))
        {
            rules.push(ShortcutRule {
                command: id.into(),
                slot: 0,
                key: String::new(),
                when: default_condition(id).into(),
            });
        }
    }
    Ok((rules, invalid))
}
