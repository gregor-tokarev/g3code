use super::*;

const COLORS: [&str; 18] = [
    "gray", "red", "orange", "amber", "yellow", "lime", "green", "emerald", "teal", "cyan", "sky",
    "blue", "indigo", "violet", "purple", "fuchsia", "pink", "rose",
];

pub(super) fn schema() -> Value {
    json!({
        "type":"object",
        "required":["id","name"],
        "additionalProperties":false,
        "properties":{
            "id":{"type":"string","format":"uuid"},
            "name":{"type":"string","minLength":1,"maxLength":80},
            "icon":{"type":"object","properties":{
                "kind":{"enum":["lucide","emoji","monogram"]},
                "name":{"type":"string"},
                "color":{"enum":COLORS},
                "emoji":{"type":"string"},
                "text":{"type":"string"}
            },"required":["kind"],"additionalProperties":false}
        }
    })
}

pub(super) fn metadata(group: &ThreadGroup) -> Value {
    let mut out = json!({"id":group.id,"name":group.name});
    let color = |n: usize| COLORS[n % COLORS.len()];
    if let Some(icon) = &group.icon {
        out["icon"] = match icon {
            GroupIcon::Lucide(name, c) => json!({"kind":"lucide","name":name,"color":color(*c)}),
            GroupIcon::Emoji(emoji) => json!({"kind":"emoji","emoji":emoji}),
            GroupIcon::Monogram(text, c) => {
                json!({"kind":"monogram","text":text,"color":color(*c)})
            }
        };
    }
    out
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    id: Id,
    name: String,
    icon: Option<Icon>,
}

#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Icon {
    Lucide { name: String, color: String },
    Emoji { emoji: String },
    Monogram { text: String, color: String },
}

pub(super) fn change(thread: &Thread, args: &Value) -> Result<Option<ThreadGroup>> {
    if args["action"] == "ungroup" {
        return Ok(None);
    }
    let Group { id, name, icon } = serde_json::from_value(args["group"].clone())
        .context("Provide a group with an id and a name.")?;
    ensure!(
        thread.group.as_ref().is_none_or(|g| g.id == id),
        "This thread belongs to a different group. Ungroup it first."
    );
    let color = |value: &str| {
        COLORS
            .iter()
            .position(|&c| c == value)
            .context("Unknown icon color")
    };
    let icon = match icon {
        Some(Icon::Lucide { name, color: c }) => Some(GroupIcon::Lucide(name, color(&c)?)),
        Some(Icon::Emoji { emoji }) => Some(GroupIcon::Emoji(emoji)),
        Some(Icon::Monogram { text, color: c }) => Some(GroupIcon::Monogram(text, color(&c)?)),
        None => thread.group.as_ref().and_then(|g| g.icon.clone()),
    };
    Ok(Some(ThreadGroup { id, name, icon }))
}
