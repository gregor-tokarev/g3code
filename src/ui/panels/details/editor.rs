use super::*;
use kit::component::scroll::{Scrollbar, ScrollbarMode};
use serde::{Deserialize, Serialize};

const ICONS: [(&str, &str); 6] = [
    ("play", "Play"),
    ("flask-conical", "Test"),
    ("list-checks", "Lint"),
    ("wrench", "Configure"),
    ("hammer", "Build"),
    ("bug", "Debug"),
];

// The upstream dialog uses Tailwind's ease-in-out (0.4, 0, 0.2, 1).
// Map elapsed time to the Bezier parameter before evaluating opacity.
fn dialog_progress(time: f32) -> f32 {
    if time <= 0. || time >= 1. {
        return time;
    }
    let (mut low, mut high) = (0., 1.);
    for _ in 0..12 {
        let t = (low + high) * 0.5;
        let x = ((1.6 * t - 1.8) * t + 1.2) * t;
        if x < time {
            low = t;
        } else {
            high = t;
        }
    }
    let t = (low + high) * 0.5;
    t * t * (3. - 2. * t)
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(in crate::ui) struct ProjectAction {
    id: Id,
    #[serde(skip)]
    source: String,
    pub(in crate::ui) name: String,
    pub(in crate::ui) command: String,
    icon: usize,
    preview: String,
    #[serde(default)]
    open_preview: bool,
    #[serde(default)]
    pub(super) hooks: api::ActionHooks,
    #[serde(skip)]
    pub(in crate::ui) chord: String,
}
impl ProjectAction {
    pub(in crate::ui) fn icon_name(&self) -> &'static str {
        ICONS.get(self.icon).unwrap_or(&ICONS[0]).0
    }
    pub(super) fn menu_label(&self) -> String {
        let suffix = match (self.hooks.on_create, self.hooks.on_settle) {
            (true, true) => " (setup, on settle)",
            (true, false) => " (setup)",
            (false, true) => " (on settle)",
            (false, false) => "",
        };
        format!("{}{suffix}", self.name)
    }
    pub(in crate::ui) fn badges(&self) -> impl Iterator<Item = &'static str> {
        [
            self.hooks.on_create.then_some("setup"),
            self.hooks.on_settle.then_some("on settle"),
            (!self.preview.is_empty()).then_some("preview · desktop only"),
        ]
        .into_iter()
        .flatten()
    }
    fn binding(&self) -> String {
        format!("project-action.{}", self.id)
    }
    fn legacy_binding(&self) -> String {
        format!("project-action.{}", self.name.to_lowercase())
    }
}

pub(super) struct ActionEditor {
    source: String,
    inherited_from: Option<String>,
    settings: bool,
    original: Option<ProjectAction>,
    name: Entity<InputState>,
    key: FocusHandle,
    chord: String,
    command: Entity<TextareaState>,
    command_height: Option<f32>,
    resize_command: Option<f32>,
    preview: Entity<InputState>,
    open_preview: bool,
    hooks: api::ActionHooks,
    scroll: ScrollHandle,
    viewport: FocusHandle,
    icon: usize,
    picker: bool,
    choose_icon: FocusHandle,
    icons: [FocusHandle; ICONS.len()],
    options: [FocusHandle; 5],
    close: FocusHandle,
    deleting: bool,
    delete: FocusHandle,
    cancel: FocusHandle,
    save: FocusHandle,
    keep: FocusHandle,
    remove: FocusHandle,
    error: Option<String>,
}

impl ActionEditor {
    fn command_height(&self, cx: &App) -> f32 {
        self.command_height.unwrap_or_else(|| {
            let lines = self.command.read(cx).value().split('\n').take(13).count();
            (lines as f32 * 20. + 12.).clamp(72., 258.)
        })
    }

    fn enabled(&self, i: usize, cx: &App) -> bool {
        match i {
            1 => self.hooks.on_create,
            4 => !self.preview.read(cx).value().trim().is_empty(),
            _ => true,
        }
    }

    fn toggle(&mut self, i: usize, cx: &App) {
        if self.enabled(i, cx) {
            let value = match i {
                0 => &mut self.hooks.on_create,
                1 => &mut self.hooks.wait_for_setup,
                2 => &mut self.hooks.on_settle,
                3 => &mut self.hooks.stop_on_settle,
                _ => &mut self.open_preview,
            };
            *value = !*value;
        }
    }

    fn icon_picker(&mut self, open: bool, window: &mut Window, cx: &mut App) {
        self.picker = open;
        if open {
            self.icons[0].focus(window, cx);
        } else {
            self.choose_icon.focus(window, cx);
        }
    }

    fn tab(&self, backwards: bool, window: &mut Window, cx: &mut App) {
        let name = self.name.read(cx).focus_handle(cx);
        let preview = self.preview.read(cx).focus_handle(cx);
        let mut inputs = vec![
            (self.choose_icon.clone(), Some(0)),
            (name.clone(), Some(0)),
            (self.key.clone(), Some(3)),
            (self.command.read(cx).focus_handle(cx), Some(6)),
            (preview.clone(), Some(8)),
        ];
        // The ten children preceding the switches are the field rows, labels and hints.
        for (i, switch) in self.options.iter().enumerate() {
            if self.enabled(i, cx) {
                inputs.push((switch.clone(), Some(10 + i)));
            }
        }
        if self.original.is_some() {
            inputs.push((self.delete.clone(), None));
        }
        inputs.extend([
            (self.cancel.clone(), None),
            (self.save.clone(), None),
            (self.close.clone(), None),
        ]);
        if self.scroll.max_offset().y > px(0.) {
            inputs.push((self.viewport.clone(), None));
        }
        let i = inputs
            .iter()
            .position(|(handle, _)| handle.is_focused(window))
            .unwrap_or(0);
        let n = inputs.len();
        let (target, row) = &inputs[(i + if backwards { n - 1 } else { 1 }) % n];
        target.focus(window, cx);
        if let Some(i) = row {
            if *i >= 13 {
                self.scroll.scroll_to_bottom();
            } else {
                self.scroll.scroll_to_item(*i);
            }
        }
        if name.is_focused(window) || preview.is_focused(window) {
            let field = if name.is_focused(window) {
                &self.name
            } else {
                &self.preview
            };
            field.update(cx, |input, cx| input.select_all(window, cx));
        }
    }
}

impl Workspace {
    fn actions_key(&self) -> Option<String> {
        self.current().map(|t| match t.project {
            Some(id) => format!("project-scripts.{id}"),
            None => format!("scratch-scripts.{}", t.id),
        })
    }
    fn actions_for(&self, key: &str) -> Vec<ProjectAction> {
        let mut actions: Vec<ProjectAction> = self
            .state
            .options
            .preferences
            .get(key)
            .and_then(|json| serde_json::from_str(json).ok())
            .unwrap_or_default();
        for script in &mut actions {
            script.source = key.to_string();
            let id_key = script.binding();
            script.chord = if let Some(chord) = self.state.options.keybindings.get(&id_key) {
                chord.clone()
            } else {
                self.state
                    .options
                    .keybindings
                    .get(&script.legacy_binding())
                    .cloned()
                    .unwrap_or_default()
            };
        }
        actions
    }

    pub(super) fn project_actions(&self) -> Vec<ProjectAction> {
        let Some(key) = self.actions_key() else {
            return Vec::new();
        };
        let mut actions = self.actions_for(&key);
        if self.current().is_some_and(|t| t.project.is_some()) {
            if actions.is_empty() {
                actions = self.actions_for("project-scripts.all");
            }
        } else {
            actions.extend(self.actions_for("scratch-scripts.group"));
        }
        actions
    }

    pub(in crate::ui) fn action_preview(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let actions = self.project_actions();
        let Some(script) = actions.get(index).filter(|s| s.open_preview) else {
            return;
        };
        if !self
            .scripts
            .get(index)
            .is_some_and(|(name, cmd)| name == &script.name && cmd == &script.command)
        {
            return;
        }
        self.open_action_preview(script, window, cx);
    }

    pub(in crate::ui) fn stop_action_on_settle(&self, index: usize) -> bool {
        self.project_actions().get(index).is_some_and(|script| {
            script.hooks.stop_on_settle
                && self
                    .scripts
                    .get(index)
                    .is_some_and(|(name, cmd)| name == &script.name && cmd == &script.command)
        })
    }

    pub(in crate::ui) fn started_action_preview(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(script) = self
            .project_actions()
            .iter()
            .find(|s| s.id == id && s.open_preview)
        {
            self.open_action_preview(script, window, cx);
        }
    }

    fn open_action_preview(
        &mut self,
        script: &ProjectAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(url) = crate::ui::panels::browser::parse_address(&script.preview) {
            if self.panel != Some(Panel::Browser) {
                self.open_panel(Panel::Browser);
            }
            if let Some(t) = self.current() {
                self.panel_state.set_owner((t.id, t.cwd.clone()));
            }
            self.navigate_preview(url, window, cx);
        }
    }

    pub(in crate::ui) fn settings_actions(&self, source: &str) -> Vec<ProjectAction> {
        self.actions_for(source)
    }

    pub(in crate::ui) fn settings_action_open(&self) -> bool {
        self.settings == Some("Projects")
            && self
                .panel_state
                .details
                .editor
                .as_ref()
                .is_some_and(|form| form.settings)
    }

    pub(in crate::ui) fn action_dialog_open(&self) -> bool {
        self.panel_state.details.editor.is_some() || self.panel_state.details.publish.is_some()
    }

    pub(in crate::ui) fn action_confirmation_open(&self) -> bool {
        self.panel_state
            .details
            .editor
            .as_ref()
            .is_some_and(|e| e.deleting)
    }

    pub(in crate::ui) fn settings_action_dialog(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let form = self
            .panel_state
            .details
            .editor
            .as_ref()
            .filter(|form| form.settings)?;
        Some(self.action_dialog(form, window, cx))
    }

    pub(in crate::ui) fn edit_settings_action(
        &mut self,
        source: String,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let original = index.and_then(|i| self.actions_for(&source).get(i).cloned());
        self.open_action(source, None, original, true, window, cx);
    }

    pub(super) fn start_action(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let original = index.and_then(|i| self.project_actions().get(i).cloned());
        let Some(target) = self.actions_key() else {
            return;
        };
        let (source, inherited_from) = match original.as_ref() {
            Some(action)
                if action.source == "project-scripts.all"
                    && target.starts_with("project-scripts.")
                    && target != "project-scripts.all" =>
            {
                (target, Some(action.source.clone()))
            }
            Some(action) => (action.source.clone(), None),
            None => (target, None),
        };
        self.open_action(source, inherited_from, original, false, window, cx);
    }

    fn open_action(
        &mut self,
        source: String,
        inherited_from: Option<String>,
        original: Option<ProjectAction>,
        settings: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = original.clone().unwrap_or_default();
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Test")
                .default_value(data.name)
        });
        let command = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("bun test")
                .default_value(data.command)
        });
        let preview = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("http://localhost:5173")
                .default_value(data.preview)
        });
        cx.subscribe(&preview, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        cx.subscribe(&command, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        name.update(cx, |n, cx| n.focus(window, cx));
        self.panel_state.details.menu = None;
        self.panel_state.details.editor = Some(ActionEditor {
            source,
            inherited_from,
            settings,
            original,
            name,
            command,
            command_height: None,
            resize_command: None,
            preview,
            open_preview: data.open_preview,
            hooks: data.hooks,
            key: cx.focus_handle(),
            chord: data.chord,
            icon: data.icon,
            scroll: ScrollHandle::new(),
            viewport: cx.focus_handle(),
            picker: false,
            choose_icon: cx.focus_handle(),
            icons: std::array::from_fn(|_| cx.focus_handle()),
            options: std::array::from_fn(|_| cx.focus_handle()),
            close: cx.focus_handle(),
            deleting: false,
            delete: cx.focus_handle(),
            cancel: cx.focus_handle(),
            save: cx.focus_handle(),
            keep: cx.focus_handle(),
            remove: cx.focus_handle(),
            error: None,
        });
        cx.notify();
    }

    fn finish_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_state.details.editor = None;
        self.focus_composer(window, cx);
        cx.notify();
    }

    fn confirm_action_delete(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.panel_state.details.editor
            && editor.original.is_some()
        {
            editor.deleting = open;
            let target = if open { &editor.keep } else { &editor.delete };
            target.focus(window, cx);
            cx.notify();
        }
    }

    fn save_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.update_action(cx) {
            Err(message) => {
                if let Some(editor) = &mut self.panel_state.details.editor {
                    editor.error = Some(message);
                    editor.deleting = false;
                    self.focus.focus(window, cx);
                    editor.scroll.scroll_to_bottom();
                    cx.notify();
                }
            }
            Ok(deleted) => {
                self.finish_action(window, cx);
                if let Some(name) = deleted {
                    self.temporary_notice(format!("Deleted action \"{name}\""), cx);
                }
            }
        }
    }

    fn prune_orphaned_action_keybindings(&mut self) {
        let mut valid_keys = HashSet::new();
        for (pref_key, json) in &self.state.options.preferences {
            if !pref_key.starts_with("project-scripts.")
                && !pref_key.starts_with("scratch-scripts.")
            {
                continue;
            }
            let Ok(list) = serde_json::from_str::<Vec<ProjectAction>>(json) else {
                continue;
            };
            for action in list {
                let id_key = action.binding();
                if !action.id.is_nil() {
                    valid_keys.insert(id_key.clone());
                }
                if !self.state.options.keybindings.contains_key(&id_key) {
                    valid_keys.insert(action.legacy_binding());
                }
            }
        }
        self.state
            .options
            .keybindings
            .retain(|k, v| !k.starts_with("project-action.") || (!v.is_empty() && valid_keys.contains(k)));
    }

    fn update_action(&mut self, cx: &App) -> Result<Option<String>, String> {
        let Some(editor) = &self.panel_state.details.editor else {
            return Ok(None);
        };
        if self.disconnected {
            return Err("Reconnect before changing project actions.".into());
        }
        let key = editor.source.clone();
        let inherited_from = editor.inherited_from.clone();
        if let Some(project) = key
            .strip_prefix("project-scripts.")
            .and_then(|s| s.split('.').next())
            .and_then(|s| s.parse::<Id>().ok())
            && !self.state.projects.iter().any(|p| p.id == project)
        {
            return Err("Project not found.".into());
        }
        let count = self.project_actions().len();
        let own = self.actions_for(&key);
        let forked = inherited_from.is_some() && own.is_empty();
        let mut actions = if let Some(base_key) = inherited_from.as_deref().filter(|_| own.is_empty())
        {
            self.actions_for(base_key)
        } else {
            own
        };
        let mut index = actions.len();
        let mut deleted_name = None;
        if let Some(original) = &editor.original {
            index = actions
                .iter()
                .position(|s| s == original)
                .ok_or("Action changed or removed. Reopen the editor.")?;
            let removed = actions.remove(index);
            if editor.deleting {
                if !forked {
                    self.state.options.keybindings.remove(&removed.binding());
                }
                deleted_name = Some(removed.name);
            }
        }
        if !editor.deleting {
            let script = ProjectAction {
                source: key.clone(),
                id: if forked {
                    Id::new_v4()
                } else {
                    editor
                        .original
                        .as_ref()
                        .filter(|s| !s.id.is_nil())
                        .map_or_else(Id::new_v4, |s| s.id)
                },
                name: editor.name.read(cx).value().trim().to_owned(),
                command: editor.command.read(cx).value().trim().to_owned(),
                preview: editor.preview.read(cx).value().trim().to_owned(),
                open_preview: editor.open_preview
                    && !editor.preview.read(cx).value().trim().is_empty(),
                hooks: api::ActionHooks {
                    wait_for_setup: editor.hooks.on_create && editor.hooks.wait_for_setup,
                    ..editor.hooks
                },
                icon: editor.icon,
                chord: editor.chord.clone(),
            };
            if script.name.is_empty() {
                return Err("Name is required.".into());
            }
            if !script.preview.is_empty()
                && crate::ui::panels::browser::parse_address(&script.preview).is_none()
            {
                return Err("Enter a valid preview URL.".into());
            }
            if script.command.is_empty() {
                return Err("Command is required.".into());
            }
            if actions
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&script.name))
            {
                return Err("An action with this name already exists.".into());
            }
            if !script.chord.is_empty()
                && (actions.iter().any(|s| s.chord == script.chord)
                    || shortcuts::COMMANDS
                        .iter()
                        .any(|c| self.binding(c.0) == script.chord))
            {
                return Err("This shortcut is already in use.".into());
            }
            if forked {
                for other in &mut actions {
                    other.source = key.clone();
                    other.id = Id::new_v4();
                    if !other.chord.is_empty() {
                        self.state
                            .options
                            .keybindings
                            .insert(other.binding(), other.chord.clone());
                    }
                }
            }
            if script.chord.is_empty() {
                if !forked {
                    self.state.options.keybindings.remove(&script.binding());
                }
            } else {
                self.state
                    .options
                    .keybindings
                    .insert(script.binding(), script.chord.clone());
            }
            // The provider runs one setup action and one settle action.
            // Selecting a new one transfers that role in this same scope.
            for other in &mut actions {
                if script.hooks.on_create {
                    other.hooks.on_create = false;
                    other.hooks.wait_for_setup = false;
                }
                if script.hooks.on_settle {
                    other.hooks.on_settle = false;
                }
            }
            actions.insert(index, script);
        } else if forked {
            for other in &mut actions {
                other.source = key.clone();
                other.id = Id::new_v4();
                if !other.chord.is_empty() {
                    self.state
                        .options
                        .keybindings
                        .insert(other.binding(), other.chord.clone());
                }
            }
        }
        let json = serde_json::to_string(&actions).map_err(|e| e.to_string())?;
        self.client
            .send(Request::SetActions {
                previous: self.state.options.preferences.get(&key).cloned(),
                key: key.clone(),
                actions: json.clone(),
            })
            .map_err(|e| e.to_string())?;
        self.state.options.preferences.insert(key, json);
        self.prune_orphaned_action_keybindings();
        // Keep BindingFile's snapshot in sync when keybindings.json already exists
        // so the subsequent server Snapshot does not revert project-action shortcuts.
        if !self.client.remote
            && self.client.local.is_some()
            && self
                .client
                .recovery_dir
                .parent()
                .is_some_and(|dir| dir.join("keybindings.json").is_file())
        {
            let _ = self.write_keybindings();
        }
        let server = self.scripts.iter().skip(count).cloned().collect();
        self.load_project_actions(server);
        self.save_settings();
        Ok(deleted_name)
    }

    pub(in crate::ui) fn editor_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = &mut self.panel_state.details.editor else {
            return false;
        };
        if k.key == "escape" {
            if editor.deleting {
                self.confirm_action_delete(false, window, cx);
            } else if editor.picker {
                editor.icon_picker(false, window, cx);
                cx.notify();
            } else {
                self.finish_action(window, cx);
            }
            return true;
        }
        let press = matches!(k.key.as_str(), "enter" | "space") && !k.modifiers.modified();
        if editor.deleting {
            let remove = editor.remove.is_focused(window);
            if k.key == "tab" {
                let target = if remove { &editor.keep } else { &editor.remove };
                target.focus(window, cx);
                cx.notify();
            } else if press && remove {
                self.save_action(window, cx);
            } else if press && editor.keep.is_focused(window) {
                self.confirm_action_delete(false, window, cx);
            }
            return true;
        }
        if editor.picker {
            let i = editor
                .icons
                .iter()
                .position(|h| h.is_focused(window))
                .unwrap_or(0);
            if k.key == "tab" {
                match i.checked_add_signed(if k.modifiers.shift { -1 } else { 1 }) {
                    Some(index) if index < ICONS.len() => editor.icons[index].focus(window, cx),
                    _ => {
                        editor.icon_picker(false, window, cx);
                        if !k.modifiers.shift {
                            editor.tab(false, window, cx);
                        }
                    }
                }
            } else if press {
                editor.icon = i;
                editor.icon_picker(false, window, cx);
            }
            cx.notify();
            return true;
        }
        if k.key == "tab" {
            editor.tab(k.modifiers.shift, window, cx);
            cx.notify();
            return true;
        }
        if editor.viewport.is_focused(window) {
            let current = editor.scroll.offset().y;
            let page = editor.scroll.bounds().size.height;
            let bottom = -editor.scroll.max_offset().y;
            let y = match k.key.as_str() {
                "up" => current + px(40.),
                "down" => current - px(40.),
                "pageup" => current + page,
                "space" if k.modifiers.shift => current + page,
                "pagedown" | "space" => current - page,
                "home" => px(0.),
                "end" => bottom,
                _ => return false,
            };
            editor
                .scroll
                .set_offset(point(px(0.), y.clamp(bottom, px(0.))));
            cx.notify();
            return true;
        }
        if press && editor.choose_icon.is_focused(window) {
            editor.icon_picker(true, window, cx);
            cx.notify();
            return true;
        }
        if press && let Some(i) = editor.options.iter().position(|h| h.is_focused(window)) {
            editor.toggle(i, cx);
            cx.notify();
            return true;
        }
        if press && editor.delete.is_focused(window) {
            self.confirm_action_delete(true, window, cx);
            return true;
        }
        if press && (editor.cancel.is_focused(window) || editor.close.is_focused(window)) {
            self.finish_action(window, cx);
            return true;
        }
        if press && editor.save.is_focused(window) {
            self.save_action(window, cx);
            return true;
        }
        if editor.key.is_focused(window) {
            let has_modifier = k.modifiers.control
                || k.modifiers.platform
                || k.modifiers.alt
                || k.modifiers.shift;
            if matches!(k.key.as_str(), "backspace" | "delete") && !k.modifiers.modified() {
                editor.chord.clear();
            } else if has_modifier
                && (k.key.chars().count() == 1
                    || matches!(
                        k.key.as_str(),
                        "enter"
                            | "space"
                            | "left"
                            | "right"
                            | "up"
                            | "down"
                            | "backspace"
                            | "delete"
                            | "home"
                            | "end"
                            | "pageup"
                            | "pagedown"
                    )
                    || k.key.strip_prefix('f').is_some_and(|n| {
                        (1..=2).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())
                    }))
            {
                let chord = shortcuts::chord(k);
                if !matches!(
                    chord.as_str(),
                    "Mod+Q"
                        | "Mod+W"
                        | "Mod+C"
                        | "Mod+X"
                        | "Mod+V"
                        | "Mod+A"
                        | "Mod+S"
                        | "Mod+Z"
                        | "Mod+Y"
                        | "Mod+`"
                        | "Mod+Shift+`"
                ) {
                    editor.chord = chord;
                }
            }
            cx.notify();
            return true;
        }
        if k.key == "enter"
            && (!editor.command.read(cx).focus_handle(cx).is_focused(window)
                || k.modifiers.control
                || k.modifiers.platform)
        {
            self.save_action(window, cx);
            return true;
        }
        false
    }

    pub(super) fn script_button(
        &self,
        id: &'static str,
        label: &'static str,
        color: Option<Rgba>,
    ) -> Stateful<Div> {
        let over = color.unwrap_or(self.over());
        row()
            .id(id)
            .h(px(32.))
            .flex_none()
            .cursor_pointer()
            .justify_center()
            .px(px(11.))
            .font_weight(weight())
            .rounded(px(8.))
            .border_1()
            .border_color(color.unwrap_or(rgba(0x98989842)))
            .bg(color.unwrap_or(rgba(0x88888811)))
            .hover(move |s| s.bg(over))
            .when(color.is_some(), |s| s.text_color(rgb(0xffffff)))
            .child(label)
    }

    fn script_icons(&self, editor: &ActionEditor, cx: &Context<Self>) -> Div {
        let mut panel = col()
            .absolute()
            .occlude()
            .left(px(24.))
            .top(px(179.) + editor.scroll.offset().y)
            .w(px(273.))
            .p(px(16.))
            .gap(px(8.))
            .bg(self.surface())
            .rounded(px(8.))
            .shadow_xl()
            .border_1()
            .border_color(rgba(0x98989842));
        for start in [0, 3] {
            let mut line = row().gap(px(8.));
            for (i, &(glyph, title)) in ICONS.iter().enumerate().skip(start).take(3) {
                line = line.child(
                    col()
                        .id(("script-icon", i))
                        .aria_label(title)
                        .track_focus(&editor.icons[i])
                        .focus(|s| s.border_2().border_color(rgb(0x3265f5)))
                        .flex_1()
                        .h(px(58.))
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .cursor_pointer()
                        .rounded(px(6.))
                        .bg(rgba(0x88888811))
                        .hover(|s| s.bg(rgba(0x88888828)))
                        .when(i == editor.icon, |s| {
                            s.bg(rgba(0x356df428))
                                .border_1()
                                .border_color(rgba(0x356df458))
                        })
                        .child(icon(glyph).text_color(self.fg()))
                        .child(small().child(title))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(form) = &mut this.panel_state.details.editor {
                                form.icon = i;
                                form.icon_picker(false, window, cx);
                                cx.notify();
                            }
                        })),
                );
            }
            panel = panel.child(line);
        }
        panel
    }

    fn action_button(
        &self,
        id: &'static str,
        label: &'static str,
        color: Option<Rgba>,
        focus: &FocusHandle,
        window: &Window,
    ) -> Stateful<Div> {
        self.script_button(id, label, color)
            .track_focus(focus)
            .when(
                focus.is_focused(window) && window.last_input_was_keyboard(),
                |s| s.border_2().border_color(rgb(0x3975e9)),
            )
    }

    fn script_delete_dialog(
        &self,
        editor: &ActionEditor,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        col()
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .justify_center()
            .children(self.backdrop.confirmation())
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(self.dialog_tint(true, 0x000000c0)),
            )
            .child(
                col()
                    .relative()
                    .w(px(512.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(self.edge())
                    .bg(self.bg())
                    .overflow_hidden()
                    .child(
                        col()
                            .p(px(24.))
                            .gap(px(8.))
                            .child(
                                title(format!(
                                    "Delete action \"{}\"?",
                                    editor.original.as_ref().map_or("", |s| s.name.as_str())
                                ))
                                .text_size(px(20.))
                                .line_height(px(28.)),
                            )
                            .child(
                                div()
                                    .text_color(self.dim())
                                    .child("This action cannot be undone."),
                            ),
                    )
                    .child(
                        row()
                            .justify_end()
                            .gap(px(8.))
                            .py(px(16.))
                            .px(px(24.))
                            .bg(rgba(0x8888880b))
                            .border_t_1()
                            .border_color(self.edge())
                            .child(
                                self.action_button(
                                    "keep-action",
                                    "Cancel",
                                    None,
                                    &editor.keep,
                                    window,
                                )
                                .on_click(cx.listener(
                                    |this, _, w, cx| this.confirm_action_delete(false, w, cx),
                                )),
                            )
                            .child(
                                self.action_button(
                                    "remove-action",
                                    "Delete action",
                                    Some(rgb(0xff4149)),
                                    &editor.remove,
                                    window,
                                )
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.save_action(window, cx)),
                                ),
                            ),
                    ),
            )
    }

    pub(super) fn action_dialog(
        &self,
        editor: &ActionEditor,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let editing = editor.original.is_some();
        let command_height = editor.command_height(cx);
        let height = (unscale_px(window.viewport_size().height) - 32.).min(848.);
        let label = |text: &'static str| {
            div()
                .font_weight(weight())
                .h(px(20.))
                .mb(px(4.))
                .flex_none()
                .child(text)
        };
        let hint = |text: &'static str| {
            small()
                .text_color(self.dim())
                .line_height(px(17.))
                .mt(px(5.))
                .flex_none()
                .child(text)
        };
        let field = |focus: bool| {
            row()
                .bg(rgba(0x88888812))
                .h(px(32.))
                .rounded(px(8.))
                .border_1()
                .border_color(if focus {
                    rgb(0x3975e9)
                } else {
                    rgba(0x95959542)
                })
                .relative()
                .overflow_hidden()
                .when(focus, |s| {
                    s.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(7.))
                            .border_2()
                            .border_color(rgba(0x3265f53d)),
                    )
                })
        };
        let input = |state: &Entity<InputState>| {
            field(state.read(cx).focus_handle(cx).is_focused(window) && !editor.picker)
                .flex_1()
                .child(
                    Input::new(state)
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .text_size(px(14.)),
                )
        };
        let mut body=col().id("action-scroll").min_h_0().h_full().track_scroll(&editor.scroll).overflow_y_scroll().px(px(24.))
            .child(label("Name"))
            .child(row().gap(px(8.)).mb(px(19.)).flex_none()
                .child(field(false).id("action-picker").w(px(36.)).cursor_pointer().justify_center()
                    .track_focus(&editor.choose_icon)
                    .aria_label("Choose action icon")
                    .focus_visible(|s|s.border_2().border_color(rgb(0x3265f5)))
                    .child(icon(ICONS.get(editor.icon).unwrap_or(&ICONS[0]).0).size(px(18.)))
                    .on_click(cx.listener(|this,_,window,cx|{
                        if let Some(form) = &mut this.panel_state.details.editor {form.icon_picker(true,window,cx);cx.notify();}
                    })))
                .child(input(&editor.name)))
            .child(label("Keybinding"))
            .child(field(editor.key.is_focused(window)).id("action-key").track_focus(&editor.key)
                .flex_none().px(px(11.)).cursor_text().when(editor.chord.is_empty(),|s|s.text_color(self.dim()))
                .child(if editor.chord.is_empty() {"Press shortcut".to_owned()} else {editor.chord.to_lowercase()})
                .on_click(cx.listener(|this,_,window,cx|{
                    if let Some(form) = &this.panel_state.details.editor {form.key.focus(window,cx);cx.notify();}
                })))
            .child(hint("Press a shortcut with a modifier key. Use Backspace to clear.").mb(px(19.)))
            .child(label("Command"))
            .child(field(editor.command.read(cx).focus_handle(cx).is_focused(window)).relative().h(px(command_height)).flex_none().mb(px(19.))
                .child(Textarea::new(&editor.command).appearance(false).bordered(false).aria_label("Command").h(px(command_height - 2.)).w_full().text_size(px(14.)))
                .child(row().id("resize-command").occlude().aria_label("Resize command field")
                    .cursor_row_resize().absolute().right_0().bottom_0().size(px(14.))
                    .justify_center().child(canvas(|_,_,_| (), |bounds,_,window,_| {
                        let corner = bounds.bottom_right();
                        let mut lines = PathBuilder::stroke(px(1.));
                        for length in [5., 9.] {
                            lines.move_to(corner - point(px(length), px(1.)));
                            lines.line_to(corner - point(px(1.), px(length)));
                        }
                        if let Ok(path) = lines.build() {
                            window.paint_path(path, rgba(0x969696c0));
                        }
                    }).absolute().inset_0())
                    .on_mouse_down(MouseButton::Left,cx.listener(|this,event:&MouseDownEvent,_,cx|{
                        if let Some(editor) = &mut this.panel_state.details.editor {
                            if event.click_count == 2 {
                                editor.command_height = None;
                            } else {
                                editor.resize_command = Some(unscale_px(event.position.y) - editor.command_height(cx));
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))))
            .child(label("Preview URL (optional)"))
            .child(row().flex_none().child(input(&editor.preview)))
            .child(hint("Open this URL in the in-app preview when this action runs."));
        for (i, text) in [
            "Run automatically on worktree creation",
            "Wait for it to finish before the agent starts",
            "Run in the thread's worktree when the thread settles",
            "Stop this action when the thread settles",
            "Open preview automatically when this action runs",
        ]
        .into_iter()
        .enumerate()
        {
            let toggle = editor.enabled(i, cx);
            let checked = match i {
                0 => editor.hooks.on_create,
                1 => editor.hooks.wait_for_setup,
                2 => editor.hooks.on_settle,
                3 => editor.hooks.stop_on_settle,
                _ => editor.open_preview,
            };
            body = body.child(
                row()
                    .id(("action-options", i))
                    .track_focus(&editor.options[i])
                    .aria_label(text)
                    .flex_none()
                    .h(px(38.))
                    .mt(px(16.))
                    .px(px(13.))
                    .rounded(px(6.))
                    .bg(rgba(0x88888810))
                    .when(!toggle, |s| s.opacity(0.6))
                    .child(text)
                    .child(spacer())
                    .child(
                        self.toggle_track(checked)
                            .relative()
                            .when(
                                editor.options[i].is_focused(window)
                                    && window.last_input_was_keyboard(),
                                |s| {
                                    s.child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .rounded_full()
                                            .border_2()
                                            .border_color(rgb(0x3265f5)),
                                    )
                                },
                            )
                            .when(!toggle, |s| s.opacity(0.64)),
                    )
                    .when(toggle, |s| {
                        s.cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(form) = &mut this.panel_state.details.editor {
                                    form.options[i].focus(window, cx);
                                    form.toggle(i, cx);
                                    cx.notify();
                                }
                            }))
                    })
                    .when(!toggle, |s| {
                        s.tooltip(move |window, cx| {
                            Tooltip::new(if i == 4 {
                                "Enter a preview URL first"
                            } else {
                                "Enable Run automatically on worktree creation first"
                            })
                            .build(window, cx)
                        })
                    }),
            );
        }
        if let Some(error) = &editor.error {
            body = body.child(
                div()
                    .mt(px(16.))
                    .text_color(rgb(0xff4149))
                    .child(error.clone()),
            );
        }
        let mut dialog = col().relative().occlude().w(px(512.)).h(px(height)).rounded(px(16.)).border_1()
            .border_color(self.edge()).bg(self.bg()).shadow_xl()
            .child(col().pt(px(24.)).pb(px(19.)).px(px(24.)).gap(px(8.)).flex_none()
                .child(title(if editing {"Edit Action"}else{"Add Action"}).text_size(px(20.)).line_height(px(28.)).h(px(28.)))
                .child(div().text_color(self.dim()).child("Actions are project-scoped commands you can run from thread details or keybindings.")))
            .child(row().id("close-action").cursor_pointer().absolute().top(px(10.)).right(px(10.)).size(px(28.)).justify_center()
                .aria_label("Close").track_focus(&editor.close).rounded(px(6.))
                .focus_visible(|s|s.border_2().border_color(rgb(0x3265f5)))
                .child(icon("x")).on_click(cx.listener(|this,_,window,cx|this.finish_action(window,cx))))
            .child(div().id("action-viewport").track_focus(&editor.viewport).relative().flex_1().min_h_0()
                .child(body).child(Scrollbar::vertical(&editor.scroll).mode(ScrollbarMode::Scrolling))
                .when(editor.viewport.is_focused(window) && window.last_input_was_keyboard(), |s| {
                    s.child(div().absolute().inset_0().border_2().rounded(px(12.)).border_color(rgb(0x3265f5)))
                }))
            .child(row().h(px(68.)).flex_none().gap(px(8.)).pt(px(4.)).px(px(24.))
                .when(editing, |s| {
                    s.child(
                        self.action_button("delete-action", "Delete", None, &editor.delete, window)
                            .text_color(rgb(0xff4149))
                            .on_click(cx.listener(|this, _, w, cx| this.confirm_action_delete(true, w, cx))),
                    )
                })
                .child(spacer())
                .child(
                    self.action_button("cancel-action", "Cancel", None, &editor.cancel, window)
                        .on_click(cx.listener(|this, _, w, cx| this.finish_action(w, cx))),
                )
                .child(
                    self.action_button("save-action", if editing {"Save changes"} else {"Save action"},
                        Some(rgb(0x346bf1)), &editor.save, window)
                        .on_click(cx.listener(|this, _, w, cx| this.save_action(w, cx))),
                ));
        if editor.picker {
            dialog = dialog
                .child(div().absolute().inset_0().occlude().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        if let Some(form) = &mut this.panel_state.details.editor {
                            form.icon_picker(false, window, cx);
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }),
                ))
                .child(self.script_icons(editor, cx));
        }
        let editor_nested = editor.settings;
        let mut overlay = col()
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .justify_center()
            .children(self.backdrop.layer(true))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(self.dialog_tint(true, 0x000000c0)),
            )
            .child(dialog.relative().with_animation(
                "action-dialog-open",
                Animation::new(std::time::Duration::from_millis(200)).with_easing(dialog_progress),
                move |dialog, t| {
                    let offset = if editor_nested { 32. * (1. - t) } else { 0. };
                    let scale = 0.98 + t * 0.02;
                    dialog
                        .w(px(512. * scale))
                        .h(px(height * scale))
                        .top(px(offset))
                        .opacity(t)
                },
            ));
        if editor.resize_command.is_some() {
            overlay = overlay.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor_row_resize()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if let Some(editor) = &mut this.panel_state.details.editor
                            && let Some(start) = editor.resize_command
                        {
                            if event.dragging() {
                                editor.command_height =
                                    Some((unscale_px(event.position.y) - start).clamp(72., 258.));
                                cx.notify();
                            } else {
                                editor.resize_command = None;
                                cx.notify();
                            }
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if let Some(editor) = &mut this.panel_state.details.editor {
                                editor.resize_command = None;
                                cx.notify();
                            }
                        }),
                    ),
            );
        }
        if editor.deleting {
            overlay = overlay.child(self.script_delete_dialog(editor, window, cx));
        }
        if cfg!(target_os = "linux") {
            overlay = overlay.child(
                row()
                    .id("action-window-buttons")
                    .absolute()
                    .top(px(14.))
                    .right_0()
                    .occlude()
                    .child(self.controls(cx)),
            );
        }
        overlay
    }
}
