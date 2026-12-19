use super::*;
use g3_server::gateway::{Change, Entry, Field, Found, Problem, Registration, Status, Variable};
use serde_json::Value;
mod editor;
use editor::{Editor, Mode};

fn read_agent_file(path: PathBuf) -> Option<String> {
    let info = path.symlink_metadata().ok()?;
    if !info.is_file() || info.len() > 4 * 1024 * 1024 {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn looks_like_secret(key: &str, value: &str, http: bool) -> bool {
    if value.is_empty() {
        return false;
    }
    const SECRET_PREFIXES: &[&str] = &[
        "sk-",
        "sk_",
        "pk_live_",
        "rk_live_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "xoxs-",
        "AKIA",
        "ASIA",
        "AIza",
        "npm_",
        "hf_",
        "Bearer ",
        "Basic ",
        "Token ",
        "-----BEGIN ",
    ];
    if SECRET_PREFIXES.iter().any(|p| value.starts_with(p)) {
        return true;
    }
    // JWT token shape (header.payload.signature).
    if value.len() >= 40
        && value.starts_with("eyJ")
        && let Some((_, rest)) = value.split_once('.')
        && rest.starts_with("eyJ")
        && rest.contains('.')
    {
        return true;
    }
    // URL containing embedded user:password@ credentials.
    if let Some((_, after)) = value.split_once("://") {
        let authority = after.split('/').next().unwrap_or("");
        if let Some((userinfo, _)) = authority.split_once('@')
            && userinfo.contains(':')
        {
            return true;
        }
    }
    let lower = key.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if http {
        if matches!(
            lower.as_str(),
            "authorization"
                | "proxy-authorization"
                | "cookie"
                | "set-cookie"
                | "x-api-key"
                | "api-key"
                | "x-auth-token"
        ) {
            return true;
        }
        return words.iter().any(|w| {
            matches!(
                *w,
                "secret"
                    | "secrets"
                    | "token"
                    | "tokens"
                    | "password"
                    | "passwd"
                    | "credential"
                    | "credentials"
                    | "bearer"
                    | "cookie"
                    | "cookies"
                    | "auth"
                    | "apikey"
                    | "private"
                    | "key"
            )
        });
    }
    let last = words.last().copied().unwrap_or("");
    let is_path_or_flag = matches!(
        last,
        "path"
            | "file"
            | "dir"
            | "folder"
            | "home"
            | "mode"
            | "type"
            | "name"
            | "url"
            | "host"
            | "port"
            | "enabled"
            | "disable"
            | "disabled"
    );
    if words.iter().any(|w| {
        matches!(
            *w,
            "secret"
                | "secrets"
                | "token"
                | "tokens"
                | "password"
                | "passwd"
                | "credential"
                | "credentials"
                | "bearer"
                | "cookie"
                | "cookies"
                | "apikey"
                | "passphrase"
                | "private"
                | "pat"
                | "jwt"
        )
    }) {
        return !is_path_or_flag;
    }
    if words.iter().any(|w| matches!(*w, "key" | "keys" | "auth")) && !is_path_or_flag {
        return true;
    }
    false
}

// Lightweight TOML extractor for Codex `[mcp_servers.<name>.env]` / `http_headers`
// (both subtable sections, dotted keys, and inline tables).
struct TomlCursor<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> TomlCursor<'a> {
    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }
    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }
    fn advance_char(&mut self) {
        if let Some(ch) = self.rest().chars().next() {
            self.pos += ch.len_utf8();
        }
    }
    fn skip_ws(&mut self, newlines: bool) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t') || (newlines && matches!(b, b'\n' | b'\r')) {
                self.pos += 1;
            } else if b == b'#' {
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    if c == b'\n' {
                        break;
                    }
                }
                if !newlines {
                    break;
                }
            } else {
                break;
            }
        }
    }
    fn parse_basic_string(&mut self, multiline: bool) -> Option<String> {
        self.pos += if multiline { 3 } else { 1 };
        if multiline {
            if self.rest().starts_with("\r\n") {
                self.pos += 2;
            } else if self.peek() == Some(b'\n') {
                self.pos += 1;
            }
        }
        let mut out = String::new();
        while self.pos < self.src.len() {
            if multiline && self.rest().starts_with("\"\"\"") {
                self.pos += 3;
                return Some(out);
            }
            let ch = self.rest().chars().next()?;
            self.pos += ch.len_utf8();
            if !multiline && ch == '"' {
                return Some(out);
            }
            if ch == '\\' {
                let esc = self.rest().chars().next()?;
                self.pos += esc.len_utf8();
                match esc {
                    'b' => out.push('\u{0008}'),
                    't' => out.push('\t'),
                    'n' => out.push('\n'),
                    'f' => out.push('\u{000c}'),
                    'r' => out.push('\r'),
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'u' | 'U' => {
                        let digits = if esc == 'u' { 4 } else { 8 };
                        let hex = self.rest().get(..digits)?;
                        self.pos += digits;
                        out.push(char::from_u32(u32::from_str_radix(hex, 16).ok()?)?);
                    }
                    '\n' | '\r' | ' ' | '\t' if multiline => {
                        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                            self.pos += 1;
                        }
                    }
                    other => out.push(other),
                }
            } else {
                out.push(ch);
            }
        }
        None
    }
    fn parse_literal_string(&mut self, multiline: bool) -> Option<String> {
        self.pos += if multiline { 3 } else { 1 };
        if multiline {
            if self.rest().starts_with("\r\n") {
                self.pos += 2;
            } else if self.peek() == Some(b'\n') {
                self.pos += 1;
            }
        }
        let end_marker = if multiline { "'''" } else { "'" };
        let offset = self.rest().find(end_marker)?;
        let out = self.rest()[..offset].to_owned();
        self.pos += offset + end_marker.len();
        Some(out)
    }
    fn parse_string(&mut self) -> Option<String> {
        if self.rest().starts_with("\"\"\"") {
            self.parse_basic_string(true)
        } else if self.rest().starts_with("'''") {
            self.parse_literal_string(true)
        } else if self.peek() == Some(b'"') {
            self.parse_basic_string(false)
        } else if self.peek() == Some(b'\'') {
            self.parse_literal_string(false)
        } else {
            None
        }
    }
    fn parse_key_part(&mut self) -> Option<String> {
        self.skip_ws(false);
        if matches!(self.peek(), Some(b'"' | b'\'')) {
            return self.parse_string();
        }
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-') {
                self.pos += 1;
            } else {
                break;
            }
        }
        (self.pos > start).then(|| self.src[start..self.pos].to_owned())
    }
    fn parse_key_path(&mut self) -> Option<Vec<String>> {
        let mut path = vec![self.parse_key_part()?];
        loop {
            self.skip_ws(false);
            if self.peek() == Some(b'.') {
                self.pos += 1;
                path.push(self.parse_key_part()?);
            } else {
                break;
            }
        }
        Some(path)
    }
    fn skip_value(&mut self) {
        self.skip_ws(false);
        match self.peek() {
            Some(b'"' | b'\'') => {
                let _ = self.parse_string();
            }
            Some(b'[') => {
                self.pos += 1;
                let mut depth = 1usize;
                while depth > 0 && self.pos < self.src.len() {
                    self.skip_ws(true);
                    match self.peek() {
                        Some(b'"' | b'\'') => {
                            let _ = self.parse_string();
                        }
                        Some(b'[') => {
                            depth += 1;
                            self.pos += 1;
                        }
                        Some(b']') => {
                            depth -= 1;
                            self.pos += 1;
                        }
                        Some(_) => self.advance_char(),
                        None => break,
                    }
                }
            }
            Some(b'{') => {
                self.pos += 1;
                let mut depth = 1usize;
                while depth > 0 && self.pos < self.src.len() {
                    self.skip_ws(true);
                    match self.peek() {
                        Some(b'"' | b'\'') => {
                            let _ = self.parse_string();
                        }
                        Some(b'{') => {
                            depth += 1;
                            self.pos += 1;
                        }
                        Some(b'}') => {
                            depth -= 1;
                            self.pos += 1;
                        }
                        Some(_) => self.advance_char(),
                        None => break,
                    }
                }
            }
            _ => {
                while let Some(b) = self.peek() {
                    if matches!(b, b'\n' | b'\r' | b'#' | b',' | b'}' | b']') {
                        break;
                    }
                    self.advance_char();
                }
            }
        }
    }
    fn parse_value(
        &mut self,
        prefix: &[String],
        out: &mut HashMap<(String, bool), HashMap<String, String>>,
    ) {
        self.skip_ws(false);
        if matches!(self.peek(), Some(b'"' | b'\'')) {
            if let Some(value) = self.parse_string() {
                record_toml_var(prefix, value, out);
            }
        } else if self.peek() == Some(b'{') {
            self.pos += 1;
            loop {
                self.skip_ws(true);
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    break;
                }
                let Some(key) = self.parse_key_path() else {
                    break;
                };
                self.skip_ws(true);
                if self.peek() != Some(b'=') {
                    break;
                }
                self.pos += 1;
                let mut full = prefix.to_vec();
                full.extend(key);
                self.parse_value(&full, out);
                self.skip_ws(true);
                if self.peek() == Some(b',') {
                    self.pos += 1;
                } else if self.peek() == Some(b'}') {
                    self.pos += 1;
                    break;
                } else {
                    break;
                }
            }
        } else {
            self.skip_value();
        }
    }
}

fn record_toml_var(
    path: &[String],
    value: String,
    out: &mut HashMap<(String, bool), HashMap<String, String>>,
) {
    if path.len() == 4 && path[0] == "mcp_servers" {
        let http = match path[2].as_str() {
            "env" => false,
            "http_headers" => true,
            _ => return,
        };
        out.entry((path[1].clone(), http))
            .or_default()
            .insert(path[3].clone(), value);
    }
}

fn parse_codex_toml_vars(text: &str) -> HashMap<(String, bool), HashMap<String, String>> {
    let mut out = HashMap::new();
    let mut cursor = TomlCursor { src: text, pos: 0 };
    let mut section: Vec<String> = Vec::new();
    while cursor.pos < cursor.src.len() {
        cursor.skip_ws(true);
        let Some(b) = cursor.peek() else {
            break;
        };
        if b == b'[' {
            let array = cursor.rest().starts_with("[[");
            cursor.pos += if array { 2 } else { 1 };
            if let Some(path) = cursor.parse_key_path() {
                section = path;
            }
            while let Some(c) = cursor.peek() {
                cursor.pos += 1;
                if c == b'\n' {
                    break;
                }
            }
            continue;
        }
        let before = cursor.pos;
        if let Some(key) = cursor.parse_key_path() {
            cursor.skip_ws(false);
            if cursor.peek() == Some(b'=') {
                cursor.pos += 1;
                let mut full = section.clone();
                full.extend(key);
                cursor.parse_value(&full, &mut out);
                continue;
            }
        }
        if cursor.pos == before {
            cursor.advance_char();
        }
        while let Some(c) = cursor.peek() {
            cursor.advance_char();
            if c == b'\n' {
                break;
            }
        }
    }
    out
}

fn parse_json_agent_vars(
    agent: &str,
    text: &str,
) -> HashMap<(String, bool), HashMap<String, String>> {
    let mut out = HashMap::new();
    let Ok(data) = serde_json::from_str::<Value>(text) else {
        return out;
    };
    let mut scopes = vec![&data];
    if agent == "Claude"
        && let Some(projects) = data["projects"].as_object()
    {
        scopes.extend(projects.values());
    }
    for scope in scopes {
        for (name, def) in scope["mcpServers"].as_object().into_iter().flatten() {
            let http = def["command"].as_str().is_none();
            let field = if http { "headers" } else { "env" };
            for (k, v) in def[field].as_object().into_iter().flatten() {
                if let Some(s) = v.as_str() {
                    out.entry((name.clone(), http))
                        .or_default()
                        .entry(k.clone())
                        .or_insert_with(|| s.to_owned());
                }
            }
        }
    }
    out
}

// Preserve non-secret literal env var / header values from local agent configs
// so importing discovered servers (e.g. Codex's `node_repl`) does not wipe
// plain paths and flags into required blank secrets.
fn hydrate_found_vars(found: &mut [Found]) {
    if !found
        .iter()
        .any(|f| f.entry.variables.iter().any(|v| v.value.is_empty() && v.saved.is_none()))
    {
        return;
    }
    let Some(home) = std::env::home_dir() else {
        return;
    };
    let dir = |key: &str, default: &str| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(default))
    };
    let paths: [(&str, PathBuf); 6] = [
        ("Claude", dir("CLAUDE_CONFIG_DIR", "").join(".claude.json")),
        ("Codex", dir("CODEX_HOME", ".codex").join("config.toml")),
        ("Cursor", dir("CURSOR_CONFIG_DIR", ".cursor").join("mcp.json")),
        ("Kiro", home.join(".kiro/settings/mcp.json")),
        (
            "Antigravity",
            home.join(".gemini/antigravity/mcp_config.json"),
        ),
        ("fx", dir("FX_HOME", ".fx").join("mcp.json")),
    ];
    let mut loaded: HashMap<&str, HashMap<(String, bool), HashMap<String, String>>> =
        HashMap::new();
    for item in found {
        let http = item.entry.http;
        for var in &mut item.entry.variables {
            if !var.value.is_empty() || var.saved.is_some() {
                continue;
            }
            let literal = item.sources.iter().find_map(|&source| {
                let vars = loaded.entry(source).or_insert_with(|| {
                    let Some((_, path)) = paths.iter().find(|(agent, _)| *agent == source) else {
                        return HashMap::new();
                    };
                    let Some(text) = read_agent_file(path.clone()) else {
                        return HashMap::new();
                    };
                    if source == "Codex" {
                        parse_codex_toml_vars(&text)
                    } else {
                        parse_json_agent_vars(source, &text)
                    }
                });
                let table = vars.get(&(item.entry.name.clone(), http))?;
                if http {
                    table
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(&var.name))
                        .map(|(_, v)| v.clone())
                } else {
                    table.get(&var.name).cloned()
                }
            });
            if let Some(value) = literal
                && !looks_like_secret(&var.name, &value, http)
            {
                var.value = value;
                var.secret = false;
            }
        }
    }
}

#[derive(Default)]
pub(in crate::ui::settings) struct GatewayState {
    menu: Option<String>,
    editor: Option<Editor>,
    scan: Option<Id>,
    found: Vec<Found>,
    checks: HashMap<String, (Id, Option<Status>)>,
}

impl Workspace {
    pub(in crate::ui) fn gateway_enabled(&self) -> bool {
        self.client
            .local
            .as_ref()
            .is_some_and(|s| s.gateway_enabled())
    }
    pub(super) fn gateway_row(&self, cx: &Context<Self>) -> Div {
        let disabled = self.client.local.is_none() || self.preferences.scope.is_some();
        let on = self.gateway_enabled();
        self.settings_row("MCP gateway",
            "Agents reach HTTP MCP servers through G3 Code, which keeps their credentials out of the agent's config. Open threads switch over when their agent restarts. Manage servers in Tools.",
            self.lab_switch("mcp-gateway",on,!disabled,cx,move|this,_|{
                let Some(server)=&this.client.local else{return;};
                let view=server.gateway_view();
                if view.enabled==on && let Err(Problem(_,message))=server.update_gateway(view.revision,Change::Enable(!on)){
                    this.toast=Some(message.into());
                }
            }).aria_label("MCP gateway"))
    }
    fn scan_gateway(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.client.local.clone() else {
            return;
        };
        if self.preferences.gateway.scan.is_some() {
            return;
        }
        let id = Id::new_v4();
        self.preferences.gateway.scan = Some(id);
        let task = cx.background_spawn(async move {
            let mut found = server.agent_mcp_servers();
            hydrate_found_vars(&mut found);
            found
        });
        cx.spawn(async move |weak, cx| {
            let found = task.await;
            let _ = weak.update(cx, |this, cx| {
                if this.preferences.gateway.scan == Some(id) {
                    this.preferences.gateway.found = found;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn check_gateway(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(server) = self.client.local.clone() else {
            return;
        };
        let id = Id::new_v4();
        self.preferences
            .gateway
            .checks
            .insert(name.clone(), (id, None));
        let revision = server.gateway_view().revision;
        let entry = name.clone();
        let job = tokio::spawn(async move { server.check_gateway(revision, &entry).await });
        cx.spawn(async move |weak, cx| {
            let result = job.await.unwrap_or(Status::Unreachable);
            let _ = weak.update(cx, |this, cx| {
                if let Some((current, status)) = this.preferences.gateway.checks.get_mut(&name)
                    && *current == id
                {
                    *status = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn server_actions(&self, e: &Entry, cx: &Context<Self>) -> Stateful<Div> {
        let name = e.name.clone();
        let disabled = self.preferences.scope.is_some();
        let trigger = self
            .settings_click(format!("gateway-actions-{name}"), cx, move |this, _, _| {
                if !disabled {
                    let menu = &mut this.preferences.gateway.menu;
                    if menu.take().as_ref() != Some(&name) {
                        *menu = Some(name.clone());
                    }
                }
            })
            .size(px(28.))
            .relative()
            .aria_label(format!("More for {}", e.name))
            .when(disabled, |s| s.cursor_default().opacity(0.5))
            .child(icon("ellipsis").size(px(16.)));
        if disabled || self.preferences.gateway.menu.as_ref() != Some(&e.name) {
            return trigger;
        }
        let mut menu = col()
            .id("gateway-menu")
            .occlude()
            .rounded(px(10.))
            .p(px(4.))
            .w(px(144.))
            .bg(self.surface())
            .border_1()
            .border_color(self.edge())
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.preferences.gateway.menu = None;
                cx.notify();
            }));
        for (label, mode) in [("Edit", Mode::Edit), ("Remove", Mode::Remove)] {
            let entry = e.clone();
            menu = menu.child(
                self.settings_click(label, cx, move |this, w, cx| {
                    this.open_server(mode, entry.clone(), w, cx)
                })
                .justify_start()
                .px(px(8.))
                .font_weight(FontWeight::NORMAL)
                .when(mode == Mode::Remove, |s| s.text_color(rgb(0xff6467)))
                .child(label),
            );
        }
        trigger.child(
            deferred(
                div().absolute().right_0().top(px(32.)).child(
                    anchored()
                        .anchor(Anchor::TopRight)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                ),
            )
            .priority(5),
        )
    }
    pub(in crate::ui::settings) fn gateway_preferences(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        if !self.gateway_enabled() {
            return vec![
                self.settings_row(
                    "MCP gateway",
                    "Turn on the MCP gateway in Labs to manage your MCP servers.",
                    self.border_button("back-labs", Act::Settings("Labs"), cx)
                        .child("Open Labs"),
                ),
            ];
        }
        self.scan_gateway(cx);
        let entries = self.client.local.as_ref().unwrap().gateway_view().entries;
        let disabled = self.preferences.scope.is_some();
        let header = self.settings_heading("MCP servers").child(spacer()).child(
            self.settings_button("new-server", cx, move |this, w, cx| {
                if !disabled {
                    this.open_server(Mode::Add, Entry::default(), w, cx);
                }
            })
            .when(disabled, |s| s.opacity(0.5).cursor_default())
            .child(icon("plus").size(px(14.)))
            .child("Add server"),
        );
        let mut rows = Vec::new();
        if disabled {
            rows.push(small().px(px(16.)).py(px(8.)).text_color(self.dim()).child(
                "MCP servers apply to the whole environment. Select All projects to change them.",
            ));
        }
        if entries.is_empty() {
            rows.push(
                self.settings_row(
                    "No MCP servers",
                    "Add one here, or from the servers your agents use below.",
                    div(),
                )
                .gap_0(),
            );
        } else {
            rows.push(
                row()
                    .h(px(32.))
                    .px(px(16.))
                    .gap(px(12.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .child(div().w(relative(0.32)).child("Server"))
                    .child("Address or command"),
            );
        }
        for e in &entries {
            let check = self
                .preferences
                .gateway
                .checks
                .get(&e.name)
                .map(|(_, v)| *v);
            let (note, retry) = match check {
                Some(None) => ("Checking…", false),
                Some(Some(Status::Available)) => ("", false),
                Some(Some(Status::Unauthorized)) => ("Authentication required", true),
                Some(Some(Status::MissingVariable)) => ("Check variables", true),
                Some(Some(Status::Unreachable)) => ("Unreachable", true),
                None => ("", true),
            };
            let name = e.name.clone();
            let address = e
                .address
                .split(['?', '#'])
                .next()
                .unwrap_or_default()
                .to_owned();
            rows.push(
                row()
                    .min_h(px(42.))
                    .px(px(16.))
                    .gap(px(12.))
                    .child(
                        row()
                            .w(relative(0.32))
                            .gap(px(8.))
                            .child(
                                icon(if e.http { "globe" } else { "terminal" })
                                    .size(px(16.))
                                    .text_color(self.dim()),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(weight())
                                    .child(e.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(self.dim())
                            .text_size(px(12.))
                            .font_family("monospace")
                            .child(address),
                    )
                    .when(!note.is_empty(), |s| {
                        s.child(small().text_color(self.dim()).child(note))
                    })
                    .when(retry, |s| {
                        s.child(
                            self.settings_button(
                                format!("check-server-{name}"),
                                cx,
                                move |this, _, cx| this.check_gateway(name.clone(), cx),
                            )
                            .child(if check.is_none() {
                                "Check"
                            } else {
                                "Check again"
                            }),
                        )
                    })
                    .child(self.server_actions(e, cx)),
            );
        }
        let mut found = Vec::new();
        for (i, f) in self.preferences.gateway.found.iter().enumerate() {
            let existing = entries.iter().any(|e| e.name == f.entry.name);
            let blocked = disabled || existing || f.unsupported;
            let item = f.clone();
            let mut detail = item.sources.join(", ");
            if item.reenter_args {
                detail.push_str(" · Re-enter arguments to import.");
            }
            found.push(
                self.settings_row(
                    f.entry.name.clone(),
                    detail,
                    self.settings_button(format!("import-mcp-{i}"), cx, move |this, w, cx| {
                        if !blocked {
                            this.open_server(Mode::Import, item.entry.clone(), w, cx);
                        }
                    })
                    .when(blocked, |s| s.cursor_default().opacity(0.5))
                    .child(if f.unsupported {
                        "SSE only"
                    } else if existing {
                        "Added"
                    } else {
                        "Add"
                    }),
                ),
            );
        }
        if found.is_empty() {
            found.push(self.settings_row("No MCP servers found","None of Claude, Codex, Cursor, Kiro, Antigravity or fx names one in its config.",div()).gap_0());
        }
        vec![self.scope_row(true,cx),col().flex_none().gap(px(10.)).child(header).child(self.group(rows)),
            col().flex_none().gap(px(8.)).child(self.settings_heading("Found in your agents"))
              .child(small().line_height(px(18.)).mt(px(-6.)).px(px(16.)).text_color(self.dim()).child("Servers from your agents' own configs. Adding one copies it to G3 Code without changing their files."))
              .child(self.group(found))]
    }
}
