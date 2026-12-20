//! A local desktop can edit keybindings.json with its normal file handler.
//! Paths are derived from the embedded profile, never supplied by a server.
use super::*;
use anyhow::{Context as _, Result, ensure};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{ErrorKind, Read, Write},
    path::Path,
    time::{Duration, Instant, SystemTime},
};

mod rules;

const MAX_BYTES: u64 = 256 * 1024;
const IDLE_POLL_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(in crate::ui) struct BindingFile {
    // Only a successful parse or write advances the writable version.
    accepted: Option<Vec<u8>>,
    preview: Option<Preview>,
    error: Option<String>,
    hide_at: i64,
    legacy: BTreeMap<String, String>,
    rules: Vec<ShortcutRule>,
    last_meta: Option<(u64, Option<SystemTime>)>,
    last_poll: Option<Instant>,
}

struct Preview {
    bytes: Vec<u8>,
    valid: Vec<ShortcutRule>,
    warning: String,
}

fn apply(options: &mut Options, rules: &[ShortcutRule]) {
    options.keybindings.retain(|id, _| !rules::editable(id));
    options
        .shortcut_rules
        .retain(|rule| !rules::editable(&rule.command));
    options.shortcut_rules.extend_from_slice(rules);
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    let mut open = File::options();
    open.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match open.open(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    let info = file.metadata()?;
    ensure!(info.is_file(), "Expected a regular file.");
    let mut text = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut text)?;
    ensure!(
        text.len() as u64 <= MAX_BYTES,
        "File is larger than 256 KiB."
    );
    Ok(Some(text))
}

impl BindingFile {
    fn remember(&mut self, options: &Options) {
        self.legacy = options
            .keybindings
            .iter()
            .filter(|(id, _)| rules::editable(id))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        self.rules = options
            .shortcut_rules
            .iter()
            .filter(|rule| rules::editable(&rule.command))
            .cloned()
            .collect();
    }

    fn restore(&self, options: &mut Options) {
        // Only restore keybindings managed by keybindings.json; preserve
        // project-action.* and non-editable bindings from the live snapshot.
        options.keybindings.retain(|id, _| !rules::editable(id));
        options
            .keybindings
            .extend(self.legacy.iter().map(|(k, v)| (k.clone(), v.clone())));
        options
            .shortcut_rules
            .retain(|rule| !rules::editable(&rule.command));
        options.shortcut_rules.extend(self.rules.iter().cloned());
    }

    fn display(&self, options: &mut Options) {
        self.restore(options);
        if let Some(preview) = &self.preview {
            apply(options, &preview.valid);
        }
    }

    // Invalid entries temporarily fall back to built-ins. A settings save
    // elsewhere in the app must not persist that temporary fallback.
    pub(in crate::ui) fn for_server(&self, options: &Options) -> Options {
        let mut out = options.clone();
        if self.preview.is_some() {
            self.restore(&mut out);
        }
        out
    }

    fn write(&mut self, path: &Path, options: &Options) -> Result<()> {
        self.write_bytes(path, rules::encode(options, self)?)?;
        self.remember(options);
        Ok(())
    }

    fn write_bytes(&mut self, path: &Path, bytes: Vec<u8>) -> Result<()> {
        ensure!(self.preview.is_none(), "Repair the file before saving.");
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().context("Missing profile")?)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        // The embedded server holds an exclusive profile lock. Also check
        // external edits immediately before replacing this exact version.
        ensure!(
            read(path)? == self.accepted,
            "The file changed outside the app. Reload it before saving."
        );
        if self.accepted.is_some() {
            tmp.persist(path)?;
        } else {
            tmp.persist_noclobber(path)?;
        }
        self.accepted = Some(bytes);
        self.error = None;
        self.last_meta = None;
        Ok(())
    }
}

impl Workspace {
    fn keybindings_path(&self) -> Option<PathBuf> {
        if self.client.remote || self.client.local.is_none() {
            return None;
        }
        Some(self.client.recovery_dir.parent()?.join("keybindings.json"))
    }

    pub(in crate::ui) fn keybindings_snapshot(&mut self) {
        if self.keybindings_path().is_none() {
            return;
        }
        if !self.loaded {
            self.binding_file.remember(&self.state.options);
            self.poll_keybindings();
        } else if self.binding_file.accepted.is_some() || self.binding_file.preview.is_some() {
            // An unrelated settings reply can predate an external edit.
            self.binding_file.display(&mut self.state.options);
        } else {
            self.binding_file.remember(&self.state.options);
        }
    }

    fn load_keybindings(&mut self, path: &Path) -> Result<bool> {
        let next = read(path)?;
        if next == self.binding_file.accepted {
            if self.binding_file.preview.take().is_some() {
                self.refresh_changed_rows(&self.binding_file.rules.clone());
                self.binding_file.restore(&mut self.state.options);
                return Ok(true);
            }
            return Ok(false);
        }
        let bytes = next.context("File missing. Your current shortcuts are still active.")?;
        if let Some(preview) = &self.binding_file.preview
            && preview.bytes == bytes
        {
            anyhow::bail!("{}", preview.warning);
        }
        let (parsed, warning) = match rules::decode(&bytes) {
            Ok((rows, false)) => (rows, None),
            Ok((rows, true)) => (rows, Some("SchemaError: Invalid keybinding rule".into())),
            Err(e) => (Vec::new(), Some(e.to_string())),
        };
        self.refresh_changed_rows(&parsed);
        let options = &mut self.state.options;
        apply(options, &parsed);
        if let Some(warning) = warning {
            self.binding_file.preview = Some(Preview {
                bytes,
                valid: parsed,
                warning: warning.clone(),
            });
            anyhow::bail!("{warning}");
        }
        self.binding_file.preview = None;
        self.binding_file.accepted = Some(bytes);
        self.binding_file.remember(options);
        Ok(true)
    }

    // The editor row is replaced when its rule changes. Keep recordings for
    // other commands alive, including changes made in the same editor session.
    fn refresh_changed_rows(&mut self, next: &[ShortcutRule]) {
        let current = &self.state.options.shortcut_rules;
        let mut changed: HashSet<_> = current
            .iter()
            .filter(|r| !next.contains(r))
            .chain(next.iter().filter(|r| !current.contains(r)))
            .filter_map(BindingId::of)
            .collect();
        for &(id, _, _) in COMMANDS {
            if self.state.options.keybindings.contains_key(id) {
                changed.insert(BindingId::primary(id));
            }
        }
        self.preferences.keys.reload_rows(&changed);
        if self.recording.is_some_and(|id| changed.contains(&id)) {
            self.recording = None;
        }
    }

    fn dismiss_expired_keybindings_toast(&mut self) -> bool {
        if self.binding_file.error.is_some()
            && self.toast == self.binding_file.error
            && now() >= self.binding_file.hide_at
        {
            self.toast = None;
            return true;
        }
        false
    }

    pub(in crate::ui) fn poll_keybindings(&mut self) -> bool {
        let Some(path) = self.keybindings_path() else {
            return false;
        };
        let expired = self.dismiss_expired_keybindings_toast();
        if self.settings != Some("Keybindings")
            && self
                .binding_file
                .last_poll
                .is_some_and(|at| at.elapsed() < IDLE_POLL_INTERVAL)
        {
            return expired;
        }
        self.binding_file.last_poll = Some(Instant::now());
        let current_meta = match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                self.binding_file.last_meta = None;
                if self.binding_file.accepted.is_none()
                    && self.binding_file.preview.is_none()
                    && self.binding_file.error.is_none()
                {
                    return expired;
                }
                None
            }
            Ok(info) if info.is_file() => {
                let meta = (info.len(), info.modified().ok());
                if self.binding_file.last_meta == Some(meta) {
                    return expired;
                }
                Some(meta)
            }
            _ => {
                self.binding_file.last_meta = None;
                None
            }
        };
        let result = self.load_keybindings(&path);
        self.binding_file.last_meta = current_meta.filter(|(len, _)| {
            result.is_ok() || self.binding_file.preview.is_some() || *len > MAX_BYTES
        });
        let error = result.as_ref().err().map(ToString::to_string);
        if error == self.binding_file.error {
            return expired || result.unwrap_or(false);
        }
        if error.is_some() || self.toast == self.binding_file.error {
            self.toast.clone_from(&error);
        }
        self.binding_file.error = error;
        self.binding_file.hide_at = now() + 5;
        true
    }

    pub(in crate::ui) fn write_keybindings(&mut self) -> bool {
        let Some(path) = self.keybindings_path() else {
            return true;
        };
        if let Err(e) = self.binding_file.write(&path, &self.state.options) {
            self.binding_file.display(&mut self.state.options);
            self.toast = Some(format!("Unable to save keybindings.json. {e}"));
            return false;
        }
        if let Some(server) = &self.client.local {
            server.desktop_feature(g3_server::DesktopFeature::Keybinding);
        }
        true
    }

    pub(super) fn remove_custom_binding(&mut self, id: BindingId, reset: bool) -> bool {
        let result = rules::remove_custom(self, id, reset).and_then(|(bytes, parsed)| {
            if let Some(path) = self.keybindings_path() {
                self.binding_file.write_bytes(&path, bytes)?;
            }
            Ok(parsed)
        });
        let parsed = match result {
            Ok(parsed) => parsed,
            Err(e) => {
                self.toast = Some(format!("Unable to save keybindings.json. {e}"));
                return false;
            }
        };
        self.refresh_changed_rows(&parsed);
        apply(&mut self.state.options, &parsed);
        self.binding_file.remember(&self.state.options);
        true
    }

    pub(in crate::ui) fn keybindings_warning(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let detail = self
            .binding_file
            .error
            .as_ref()
            .filter(|s| self.toast.as_ref() == Some(s))?;
        Some(
            col()
                .id("keybindings-warning")
                .occlude()
                .absolute()
                .right(px(32.))
                .top(px(84.))
                .w(px(360.))
                .p(px(12.))
                .px(px(14.))
                .rounded(px(8.))
                .bg(self.surface())
                .border_1()
                .border_color(self.fg().opacity(0.1))
                .shadow_xl()
                .text_size(px(14.))
                .line_height(px(20.))
                .child(
                    row()
                        .gap(px(8.))
                        .font_weight(weight())
                        .child(icon("triangle-alert").text_color(rgb(0xffb500)))
                        .child("Invalid keybindings configuration"),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .text_color(self.dim())
                        .child(detail.clone()),
                )
                .child(
                    row().mt(px(8.)).justify_end().child(
                        row()
                            .id("repair-bindings")
                            .cursor_pointer()
                            .px(px(7.))
                            .h(px(24.))
                            .rounded(px(7.))
                            .bg(self.fg().opacity(0.035))
                            .border_1()
                            .border_color(self.fg().opacity(0.17))
                            .text_size(px(12.))
                            .font_weight(weight())
                            .child("Open keybindings.json")
                            .on_click(cx.listener(|this, _, _, cx| this.open_keybindings(cx))),
                    ),
                )
                .child(
                    self.tool("x", Act::Dismiss, cx)
                        .absolute()
                        .top(px(-6.))
                        .right(px(-6.))
                        .size(px(24.))
                        .bg(self.surface())
                        .border_1()
                        .border_color(self.fg().opacity(0.08))
                        .rounded_full(),
                ),
        )
    }

    pub(in crate::ui) fn open_keybindings(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.keybindings_path() else {
            return;
        };
        // Existing malformed files must still open so they can be repaired.
        self.binding_file.last_meta = None;
        self.binding_file.last_poll = None;
        let result = read(&path).and_then(|data| {
            if data.is_none() {
                self.binding_file.accepted = None;
                if self.binding_file.preview.take().is_some() {
                    self.binding_file.restore(&mut self.state.options);
                }
                self.binding_file.write(&path, &self.state.options)?;
            }
            Ok(path.canonicalize()?)
        });
        match result {
            Err(e) => self.toast = Some(format!("Unable to open keybindings file. {e}")),
            Ok(path) => cx
                .spawn(async move |weak, cx| {
                    let opened = cx
                        .background_executor()
                        .spawn(async move { open::that_detached(path) })
                        .await;
                    if let Err(e) = opened {
                        let _ = weak.update(cx, |this, cx| {
                            this.toast = Some(format!("Unable to open keybindings file. {e}"));
                            cx.notify();
                        });
                    }
                })
                .detach(),
        }
    }
}
