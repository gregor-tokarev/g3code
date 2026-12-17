use super::*;
use std::io::{Read, Write};

const LIMIT: usize = 256 * 1024;
const TOO_LARGE: &str = "Theme files must be 256 KB or smaller.";

fn overrides(value: &Value, base: &mut Colors) -> Result<(), String> {
    let map = value.as_object().ok_or("Theme colors must be objects.")?;
    if map.is_empty() {
        return Err("Add at least one color role to the theme file.".into());
    }
    for (key, value) in map {
        let Some(dst) = base.get_mut(key) else {
            return Err(format!("\"{key}\" is not a supported theme color role."));
        };
        *dst = value.as_str().and_then(parse_css).ok_or_else(|| {
            format!(
                "The color for \"{key}\" must be a literal CSS color such as oklch(0.62 0.2 280)."
            )
        })?;
    }
    Ok(())
}

// VS Code themes may include comments and trailing commas. Preserve strings,
// including URLs, and never load includes or embedded resources.
pub(super) fn jsonc(source: &str) -> String {
    let mut chars = source.chars().peekable();
    let mut out = String::with_capacity(source.len());
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if quoted && ch == '\\' {
            out.push(ch);
            if let Some(next) = chars.next() {
                out.push(next);
            }
            continue;
        }
        if ch == '"' {
            quoted = !quoted;
        }
        if !quoted {
            if ch == '/' && chars.peek() == Some(&'/') {
                for next in chars.by_ref() {
                    if next == '\n' {
                        out.push('\n');
                        break;
                    }
                }
                continue;
            }
            if ch == '/' && chars.peek() == Some(&'*') {
                chars.next();
                while let Some(next) = chars.next() {
                    if next == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                continue;
            }
            if matches!(ch, ']' | '}') && out.trim_end().ends_with(',') {
                out.truncate(out.trim_end().len() - 1);
            }
        }
        out.push(ch);
    }
    out
}

pub(super) fn vscode(root: &Value, id: Option<String>) -> Result<Saved, String> {
    let colors = &root["colors"];
    let read = |role: &str| colors[role].as_str().and_then(parse_css);
    let canvas = read("editor.background").unwrap_or(0x1e1e1e);
    let light = match root["type"].as_str() {
        Some("light" | "hc-light") => true,
        Some("dark" | "hc-black") => false,
        _ => {
            let c = rgb(canvas);
            c.r * 0.2126 + c.g * 0.7152 + c.b * 0.0722 > 0.46
        }
    };
    let mode = usize::from(!light);
    let accent = read("focusBorder")
        .or_else(|| read("button.background"))
        .unwrap_or(0x007acc);
    let mut palette = derived(mode, canvas, accent);
    for (role, vscode) in [
        ("text", "editor.foreground"),
        ("mutedForeground", "descriptionForeground"),
        ("accent", "button.background"),
        ("surface", "editorWidget.background"),
        ("surfaceRaised", "dropdown.background"),
        ("surfaceOverlay", "menu.background"),
        ("sidebar", "sideBar.background"),
        ("sidebarRowSelected", "list.activeSelectionBackground"),
        ("messageSurface", "editor.selectionBackground"),
        ("border", "panel.border"),
        ("input", "input.background"),
        ("terminalBackground", "terminal.background"),
        ("terminalForeground", "terminal.foreground"),
        ("warning", "editorWarning.foreground"),
        ("error", "editorError.foreground"),
        (
            "searchMatchBackground",
            "editor.findMatchHighlightBackground",
        ),
        ("searchMatchActiveBackground", "editor.findMatchBackground"),
    ] {
        if let Some(value) = read(vscode) {
            palette.insert(role.into(), value);
        }
    }
    let name = root["displayName"]
        .as_str()
        .or_else(|| root["name"].as_str())
        .unwrap_or("VS Code theme")
        .trim()
        .chars()
        .take(48)
        .collect::<String>();
    let id = id.unwrap_or_else(|| slug(&name));
    validate_name(&name, &id)?;
    let mut palettes = [None, None];
    palettes[mode] = Some(palette);
    Ok(Saved {
        collection: None,
        orbs: Default::default(),
        id,
        name,
        palettes,
        managed: false,
        css: String::new(),
        syntax: None,
    })
}

pub(super) fn parse(source: &str) -> Result<Saved, String> {
    if source.len() > LIMIT {
        return Err(TOO_LARGE.into());
    }
    let root: Value = serde_json::from_str(source)
        .or_else(|_| serde_json::from_str(&jsonc(source)))
        .map_err(|_| "That theme file is not valid JSON.")?;
    if !root.is_object() {
        return Err("Theme files must contain a JSON object.".into());
    }
    if root["version"] != 1 {
        if root["tokenColors"].is_array()
            || root["colors"]
                .as_object()
                .is_some_and(|m| m.keys().any(|k| k.contains('.')))
        {
            return vscode(&root, None);
        }
        return Err("This theme file uses an unsupported version. Expected 1.".into());
    }
    let name = root["name"].as_str().unwrap_or("").trim().to_string();
    let id = root["id"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| slug(&name));
    validate_name(&name, &id)?;
    let mode = match root["appearance"].as_str() {
        Some("light") => 0,
        Some("dark") => 1,
        _ => return Err("Theme files need an appearance of \"light\" or \"dark\".".into()),
    };
    if !root["colors"].is_object() {
        return Err("Theme files need a colors object.".into());
    }
    let mut palettes = [None, None];
    let mut base = match (
        root["canvas"].as_str().and_then(parse_css),
        root["accent"].as_str().and_then(parse_css),
    ) {
        (Some(c), Some(a)) => derived(mode, c, a),
        _ => builtin(1, mode),
    };
    overrides(&root["colors"], &mut base)?;
    palettes[mode] = Some(base);
    if let Some(variants) = root.get("variants") {
        for (appearance, colors) in variants
            .as_object()
            .ok_or("Theme variants must be an object.")?
        {
            let index = match appearance.as_str() {
                "light" => 0,
                "dark" => 1,
                _ => return Err("Theme variants may only be named \"light\" or \"dark\".".into()),
            };
            if mode == index {
                return Err(format!(
                    "Theme variants must not repeat the base appearance \"{appearance}\"."
                ));
            }
            let mut other = builtin(1, index);
            overrides(colors, &mut other)?;
            palettes[index] = Some(other);
        }
    }
    let css = root["css"].as_str().unwrap_or("").to_string();
    if css.encode_utf16().count() > 100_000 || root.get("css").is_some_and(|s| !s.is_string()) {
        return Err("Theme CSS must be text of 100000 characters or fewer.".into());
    }
    Ok(Saved {
        collection: None,
        orbs: Default::default(),
        id,
        name,
        palettes,
        managed: root["managed"] == true,
        css,
        syntax: root.get("syntax").cloned(),
    })
}

impl Workspace {
    pub(super) fn choose_theme_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose files".into()),
        });
        cx.spawn_in(w, async move |weak, cx| {
            let result = paths.await;
            let _ = weak.update_in(cx, |s, w, cx| {
                match result {
                    Ok(Ok(Some(paths))) => s.read_theme_files(paths, w, cx),
                    Ok(Ok(None)) => {}
                    _ => {
                        if let Some(f) = &mut s.preferences.themes.import {
                            f.error = Some(
                                "Could not open the file picker. Paste the JSON below instead."
                                    .into(),
                            );
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn read_theme_files(
        &mut self,
        paths: Vec<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self
            .preferences
            .themes
            .import
            .as_ref()
            .map(|s| s.json.clone())
        else {
            return;
        };
        cx.spawn_in(w,async move|weak,cx|{
            let files=cx.background_executor().spawn(async move{
                paths.into_iter().map(|p|{
                    let name=p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let mut text=String::new();
                    let result=if !p.is_file(){Err("Could not read that file. Paste the JSON below instead.")}
                    else{std::fs::File::open(p).and_then(|file|file.take((LIMIT+1) as u64).read_to_string(&mut text))
                        .map_err(|_|"Could not read that file. Paste the JSON below instead.").and_then(|n|if n>LIMIT{Err(TOO_LARGE)}else{Ok(text)})};
                    (name,result)
                }).collect::<Vec<_>>()
            }).await;
            let _=weak.update_in(cx,|s,w,cx|{
                let Some(form)=s.preferences.themes.import.as_mut().filter(|f|f.json==session)else{return;};
                if files.len()==1{
                    let (name,source)=files.into_iter().next().unwrap();
                    match source{
                        Ok(text)=>{form.file=Some(name);form.error=None;form.json.update(cx,|i,cx|i.set_value(text,w,cx));}
                        Err(e)=>form.error=Some(e.into()),
                    }
                }else{
                    let mut saved=vec![];let mut errors=vec![];
                    for (name,result) in files {
                        match result.map_err(str::to_owned).and_then(|text|parse(&text)){
                            Ok(theme)=>saved.push(theme), Err(e)=>errors.push(format!("{name}: {e}")),
                        }
                    }
                    s.import_themes(saved,errors,None,w,cx);
                }
                cx.notify();
            });
        }).detach();
    }

    pub(in crate::ui::settings) fn export_theme(
        &mut self,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.saved_themes().iter().find(|t| t.id == id).cloned() else {
            return;
        };
        let dest = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let path = cx.prompt_for_new_path(&dest, Some(&format!("{}.json", item.id)));
        cx.spawn_in(w, async move |weak, cx| {
            let failure = match path.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            std::fs::File::create_new(path)
                                .and_then(|mut file| file.write_all(item.export().as_bytes()))
                                .err()
                                .map(|e| e.to_string())
                        })
                        .await
                }
                Ok(Ok(None)) => None,
                _ => Some("Could not open a save dialog.".into()),
            };
            if let Some(error) = failure {
                let _ = weak.update(cx, |s, cx| {
                    s.toast = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
