use super::search::normalized;
use super::*;
use shortcuts::{
    BindingId,
    condition::{Condition, VARIABLES},
};
mod add;
mod when;

impl Workspace {
    // An unassigned row still has its original shortcut in the JSON file.
    // T3 uses that key for sorting and filtering even while it is disabled.
    fn listed_shortcut(&self, id: BindingId) -> &str {
        let key = self.key_for(id);
        if key.is_empty() && id.slot == 0 {
            shortcuts::COMMANDS
                .iter()
                .find(|c| c.0 == id.command)
                .map_or("", |c| c.2)
        } else {
            key
        }
    }

    fn keybinding_ring(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.settings_accent().opacity(0.24).into(),
            spread_radius: px(3.),
            offset: Point::default(),
            blur_radius: px(0.),
            inset: true,
        }]
    }

    fn when_valid(&self, id: BindingId) -> bool {
        if self.preferences.keys.has_invalid_when(id) {
            return false;
        }
        let when = self
            .preferences
            .keys
            .expression(id)
            .unwrap_or_else(|| self.when_for(id));
        Condition::parse(when).is_ok()
    }

    pub(in crate::ui) fn keybindings_find_key(
        &mut self,
        k: &Keystroke,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings != Some("Keybindings")
            || !primary
            || k.modifiers.alt
            || k.modifiers.shift
            || !k.key.eq_ignore_ascii_case("f")
            || self.preferences.dialog.is_some()
            || self.preferences.picker.is_some()
            || self.theme_editor_open()
            || self.preferences.keys.open()
        {
            return false;
        }
        let Some(field) = self.preferences.inputs.get("key-search").cloned() else {
            return false;
        };
        let search_focused = field.read(cx).focus_handle(cx).is_focused(window);
        if !search_focused
            && (self.preferences.input_focused(window, cx)
                || self
                    .settings_search
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window))
        {
            return false;
        }
        field.update(cx, |q, cx| {
            q.focus(window, cx);
            q.select_all(window, cx);
        });
        cx.notify();
        true
    }

    pub(in crate::ui) fn settings_global_shortcut(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings.is_none()
            || self.preferences.dialog_visible()
            || self.preferences.picker.is_some()
            || self.preferences.keys.open()
            || self.theme_editor_open()
            || self.recording.is_some()
        {
            return false;
        }
        match self.bound_command(&shortcuts::chord(k), window, cx) {
            Some("palette.open") => {
                self.act(Act::Menu(Menu::Palette), window, cx);
                true
            }
            Some("navigation.back") => {
                self.dismiss_settings(window, cx);
                true
            }
            _ => false,
        }
    }

    fn binding_save(&self, id: BindingId, enabled: bool, cx: &Context<Self>) -> Stateful<Div> {
        let enabled = enabled && self.when_valid(id);
        let phone = self.preferences.phone;
        let accent = self.settings_accent();
        self.settings_control(format!("key-save-{id}"), cx, move |this, _, _| {
            if enabled {
                let key = this
                    .preferences
                    .keys
                    .keys
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| this.key_for(id).to_owned());
                this.set_binding(id, key);
            }
        })
        .w(px(if phone { 57. } else { 53. }))
        .h(px(if phone { 32. } else { 28. }))
        .when(phone, |s| s.text_size(px(16.)))
        .bg(accent)
        .text_color(rgb(0xffffff))
        .child("Save")
        .when(enabled, |s| {
            s.tab_index(0)
                .border_1()
                .border_color(accent)
                .hover(|s| s.bg(accent.opacity(0.9)))
                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
        })
        // GPUI applies opacity to the border and fill separately. The two
        // layers would otherwise leave a bright outline on a disabled button.
        .when(!enabled, |s| s.opacity(0.64).cursor_default())
    }

    pub(super) fn open_binding_result(
        &mut self,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !shortcuts::COMMANDS
            .iter()
            .any(|&(id, name, _)| shortcuts::binding_label(id, name) == label)
        {
            return;
        }
        if let Some(field) = self.preferences.inputs.get("key-search") {
            field.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    pub(super) fn keybindings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let state = self.settings_input("key-search", "Search keybindings", window, cx);
        let query = normalized(&state.read(cx).value());
        let focused = state.read(cx).focus_handle(cx).is_focused(window);
        let can_open = self.client.local.is_some() && !self.client.remote;
        let phone = self.preferences.phone;
        let size = px(if phone { 36. } else { 32. });
        let file = self
            .flat_settings_button("open-bindings", cx, |this, _, cx| this.open_keybindings(cx))
            .when(self.state.options.light, |s| s.bg(self.outline_fill()))
            .aria_label("Open keybindings.json")
            .when(can_open, |s| {
                s.track_focus(&self.area_focus.navigation["open-bindings"])
                    .tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            })
            .when(!can_open, |s| s.opacity(0.5).cursor_default())
            .when(can_open, |s| {
                s.hover(|s| {
                    s.bg(if self.state.options.light {
                        self.over()
                    } else {
                        self.scheme_color("over", rgb(0x181818))
                    })
                })
            })
            .size(size)
            .p_0()
            .child(icon("file-braces").size(px(16.)).text_color(self.dim()));
        let advanced = self.preferences.keys.adding;
        let controls = vec![
            row()
                .h(px(if phone { 106. } else { 58. }))
                .px(px(if phone { 12. } else { 16. }))
                .when(phone, |s| s.flex_wrap().py(px(12.)).text_size(px(16.)))
                .gap(px(8.))
                .child(
                    row()
                        .when(!phone, |s| s.flex_1())
                        .when(phone, |s| s.w_full().flex_none())
                        .min_w_0()
                        .h(px(if phone { 38. } else { 34. }))
                        .border_1()
                        .border_color(self.fg().opacity(0.17))
                        .when(focused, |s| {
                            s.border_color(self.settings_accent())
                                .shadow(self.keybinding_ring())
                        })
                        .rounded(px(8.))
                        .bg(self.surface())
                        .px(px(9.))
                        .child(icon("search").size(px(14.)).text_color(self.dim()))
                        .child(
                            Input::new(&state)
                                .pl(px(4.))
                                .appearance(false)
                                .bordered(false)
                                .flex_1(),
                        ),
                )
                .child(
                    self.settings_button("add-binding", cx, move |this, win, cx| {
                        if !advanced {
                            this.preferences.keys.adding = true;
                            this.open_command_list(win, cx);
                        }
                    })
                    .when(advanced, |s| s.opacity(0.6).cursor_default())
                    .when(!advanced, |s| {
                        s.tab_index(0)
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                    })
                    .w(px(if phone { 163. } else { 148. }))
                    .h(size)
                    .child(icon("plus").size(px(16.)))
                    .child("Add keybinding"),
                )
                .child(self.with_hint(
                    file,
                    "open-bindings",
                    "Open keybindings.json".into(),
                    true,
                    cx,
                )),
        ];
        let mut pages = vec![
            self.scope_row(false, cx),
            self.section("Keybindings", controls),
        ];
        if advanced {
            let new_row = self.new_binding_row(window, cx);
            pages.push(self.group(vec![new_row]));
        }
        let mut groups = std::collections::BTreeMap::new();
        let mut commands = Vec::new();
        for &(id, name, default) in shortcuts::COMMANDS {
            if matches!(id, "settings.open" | "thread.rename") {
                continue;
            }
            let primary = BindingId::primary(id);
            if !default.is_empty()
                || self.binding_rule(primary).is_some()
                || self.state.options.keybindings.contains_key(id)
            {
                commands.push((primary, name));
            }
            commands.extend(
                self.state
                    .options
                    .shortcut_rules
                    .iter()
                    .filter(|r| r.command == id && r.slot != 0)
                    .map(|r| {
                        (
                            BindingId {
                                command: id,
                                slot: r.slot,
                            },
                            name,
                        )
                    }),
            );
        }
        commands.sort_by_cached_key(|(row, _)| {
            (
                command_order(row.command, shortcuts::external_command(row.command)),
                shortcut_input(self.listed_shortcut(*row)),
            )
        });
        for (row_id, name) in commands {
            let id = shortcuts::external_command(row_id.command);
            let label = shortcuts::binding_label(row_id.command, name);
            let key = shortcut_label(self.listed_shortcut(row_id));
            let expression = if self.key_for(row_id).is_empty() {
                "false"
            } else {
                self.when_for(row_id)
            };
            let raw = shortcut_input(self.listed_shortcut(row_id));
            let source = if self.binding_rule(row_id).is_some()
                || self.state.options.keybindings.contains_key(row_id.command)
            {
                "Custom"
            } else {
                "Default"
            };
            if !query.is_empty()
                && ![label, &key, id, &raw, expression, source]
                    .iter()
                    .any(|value| normalized(value).contains(&query))
            {
                continue;
            }
            let group = match id.split('.').next().unwrap_or_default() {
                "terminal" => "Terminal",
                "chat" | "thread" | "pullRequest" => "Threads",
                "composer" | "modelPicker" => "Composer",
                "theme" | "themeEditor" | "appearance" => "Appearance",
                "diff" | "preview" => "Preview & diff",
                "navigation" | "sidebar" | "rightPanel" | "commandPalette" | "filePicker"
                | "projectSearch" | "editor" => "Navigation",
                _ => "Other",
            };
            let cell = self.binding_row(row_id, label, window, cx);
            groups
                .entry(group)
                .or_insert_with(Vec::new)
                .push(self.settings_destination(cell, label));
        }
        for group in [
            "Navigation",
            "Threads",
            "Composer",
            "Terminal",
            "Preview & diff",
            "Appearance",
            "Other",
        ] {
            if let Some(rows) = groups.remove(group) {
                pages.push(self.section(group, rows));
            }
        }
        if pages.len() == 2 + usize::from(advanced) {
            pages.push(self.group(vec![
                div().px(px(16.)).py(px(48.)).text_size(px(14.)).line_height(px(20.))
                    .text_center().text_color(self.dim()).child("No keybindings match your search.")
            ]));
        }
        pages
    }
}

#[derive(Default)]
pub(in crate::ui) struct KeyEditor {
    keys: HashMap<BindingId, String>,
    // Refocusing the capture field starts listening for a replacement, but
    // Save still commits the last recorded chord until another is typed.
    pub(in crate::ui) refocused: Option<BindingId>,
    pub(in crate::ui) cancelled_new: bool,
    expressions: HashMap<BindingId, String>,
    pub(super) invalid_when: HashSet<BindingId>,
    targets: HashMap<BindingId, FocusHandle>,
    focus_handlers: Vec<Subscription>,
    conditions: HashMap<BindingId, (FocusHandle, std::rc::Rc<std::cell::Cell<Pixels>>)>,
    menu: Option<BindingId>,
    cursor: Option<usize>,
    adding: bool,
    pub(in crate::ui) command: Option<&'static str>,
    command_target: Option<FocusHandle>,
    command_list: Option<add::CommandList>,
    condition: Option<when::Editor>,
}

impl KeyEditor {
    pub(in crate::ui) fn reload_rows(&mut self, changed: &HashSet<BindingId>) {
        self.keys.retain(|id, _| !changed.contains(id));
        self.expressions.retain(|id, _| !changed.contains(id));
        self.invalid_when.retain(|id| !changed.contains(id));
        if self.menu.is_some_and(|id| changed.contains(&id))
            || self
                .condition
                .as_ref()
                .is_some_and(|edit| changed.contains(&edit.id))
        {
            self.close();
        }
    }

    pub(in crate::ui) fn restore_focus(&self, id: BindingId, window: &mut Window, cx: &mut App) {
        if let Some(target) = self.targets.get(&id) {
            target.focus(window, cx);
        }
    }
    pub(super) fn open(&self) -> bool {
        self.menu.is_some() || self.command_list.is_some() || self.condition.is_some()
    }
    pub(super) fn close(&mut self) {
        self.menu = None;
        self.cursor = None;
        self.command_list = None;
        if let Some(edit) = self.condition.take() {
            self.invalid_when.remove(&edit.id);
        }
    }
    pub(in crate::ui) fn reset_row(&mut self, id: BindingId) {
        self.close();
        self.cancel_key(id);
        self.expressions.remove(&id);
        self.invalid_when.remove(&id);
        if id == BindingId::NEW {
            self.cancelled_new = false;
            self.adding = false;
            self.command = None;
        }
    }
    pub(in crate::ui) fn has_invalid_when(&self, id: BindingId) -> bool {
        self.invalid_when.contains(&id)
    }
    pub(in crate::ui) fn cancel_key(&mut self, id: BindingId) {
        self.refocused = None;
        self.keys.remove(&id);
    }
    pub(in crate::ui) fn draft(&mut self, id: BindingId, key: String) {
        self.refocused = None;
        self.cancelled_new = false;
        self.keys.insert(id, key);
    }
    pub(in crate::ui) fn expression(&self, id: BindingId) -> Option<&str> {
        self.expressions.get(&id).map(String::as_str)
    }
}
const MONO: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "DejaVu Sans Mono"
};

fn command_order<'a>(id: &str, name: &'a str) -> (&'a str, usize) {
    let rank = match id {
        "usage.open" => 0,
        "usage.cost" => 1,
        "usage.tokens" => 2,
        "usage.limits" => 3,
        "usage.period.day" => 4,
        "usage.period.week" => 5,
        "usage.period.month" | "usage.period.monthMac" => 6,
        "usage.period.quarter" | "usage.period.quarterMac" => 7,
        _ => return (name, 0),
    };
    (
        if name.starts_with("Usage:") {
            "Usage: Cost"
        } else {
            "usage.cost"
        },
        rank,
    )
}

fn shortcut_input(key: &str) -> String {
    key.split('+')
        .map(|part| match part {
            "Up" | "Down" | "Right" | "Left" => format!("arrow{part}").to_lowercase(),
            "Cmd" | "Super" => "meta".into(),
            "Escape" => "esc".into(),
            _ => part.to_lowercase(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

pub(in crate::ui) fn shortcut_parts(key: &str) -> Vec<&str> {
    let mac = cfg!(target_os = "macos");
    let mut parts = Vec::new();
    let mut base = key;
    let mut primary = false;
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut meta = false;
    while let Some((token, next)) = base.split_once('+') {
        match token {
            "Mod" => primary = true,
            "Ctrl" => ctrl = true,
            "Cmd" | "Super" => meta = true,
            "Alt" => alt = true,
            "Shift" => shift = true,
            _ => break,
        }
        base = next;
    }
    if ctrl || primary && !mac {
        parts.push(if mac { "⌃" } else { "Ctrl" });
    }
    if alt {
        parts.push(if mac { "⌥" } else { "Alt" });
    }
    if shift {
        parts.push(if mac { "⇧" } else { "Shift" });
    }
    if meta || primary && mac {
        parts.push(if mac { "⌘" } else { "Meta" });
    }
    parts.push(match base {
        "Escape" => "Esc",
        "Pageup" => "PageUp",
        "Pagedown" => "PageDown",
        other => other,
    });
    parts
}

pub(in crate::ui) fn shortcut_label(key: &str) -> String {
    shortcut_parts(key).join(if cfg!(target_os = "macos") { "" } else { "+" })
}

impl Workspace {
    pub(in crate::ui) fn binding_dirty(&self, id: BindingId) -> bool {
        let editor = &self.preferences.keys;
        editor.has_invalid_when(id)
            || editor
                .keys
                .get(&id)
                .is_some_and(|key| key != self.key_for(id))
            || editor
                .expression(id)
                .is_some_and(|value| value != self.when_for(id))
    }

    fn binding_target(
        &mut self,
        id: BindingId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        let keys = &mut self.preferences.keys;
        if let Some(target) = keys.targets.get(&id) {
            return target.clone();
        }
        let target = cx.focus_handle().tab_stop(true);
        // An existing pill is just a button until clicked. The new and
        // edited rows already contain an input, so Tab can start capturing.
        keys.focus_handlers
            .push(cx.on_focus(&target, window, move |this, _, cx| {
                if this.settings == Some("Keybindings")
                    && (id == BindingId::NEW || this.binding_dirty(id))
                {
                    this.recording = Some(id);
                    this.preferences.keys.refocused = Some(id);
                    this.preferences.keys.cancelled_new = false;
                    cx.notify();
                }
            }));
        keys.focus_handlers
            .push(cx.on_blur(&target, window, move |this, _, cx| {
                if this.recording == Some(id) {
                    this.recording = None;
                    cx.notify();
                }
            }));
        keys.targets.insert(id, target.clone());
        target
    }

    fn shortcut_warning(&self, id: BindingId, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let editor = &self.preferences.keys;
        let key = editor
            .keys
            .get(&id)
            .map_or_else(|| self.key_for(id), String::as_str);
        let when = editor.expression(id).unwrap_or_else(|| self.when_for(id));
        if key.is_empty() || when == "false" {
            return None;
        }
        let always = |w: &str| matches!(w, "" | "true");
        let mut conflicts = std::collections::BTreeSet::new();
        for &(command, name, _) in shortcuts::COMMANDS {
            if matches!(command, "settings.open" | "thread.rename") {
                continue;
            }
            let overlaps = |other: BindingId| {
                if other == id
                    || shortcuts::platform_chord(key)
                        != shortcuts::platform_chord(self.key_for(other))
                {
                    return false;
                }
                let second = self.when_for(other);
                second != "false" && (always(when) || always(second) || when == second)
            };
            if overlaps(BindingId::primary(command))
                || self
                    .state
                    .options
                    .shortcut_rules
                    .iter()
                    .filter(|r| r.command == command && r.slot != 0)
                    .any(|r| {
                        overlaps(BindingId {
                            command,
                            slot: r.slot,
                        })
                    })
            {
                conflicts.insert(shortcuts::binding_label(command, name));
            }
        }
        if conflicts.is_empty() {
            return None;
        }
        let more = if conflicts.len() > 3 {
            ", and more"
        } else {
            ""
        };
        let names = conflicts.into_iter().take(3).collect::<Vec<_>>().join(", ");
        let label = format!("Conflicts with {names}{more}.");
        let trigger = format!("key-conflict-{id}");
        let warning = row()
            .id(trigger.clone())
            .size(px(20.))
            .flex_none()
            .justify_center()
            .rounded(px(4.))
            .aria_label(label.clone())
            .hover(|s| s.bg(rgba(0xe9b04819)))
            .child(
                icon("triangle-alert")
                    .size(px(14.))
                    .text_color(rgb(0xe9a600)),
            );
        Some(self.with_hint(
            warning,
            trigger,
            format!(
                "{label} The most recent matching binding wins when both conditions can apply."
            ),
            true,
            cx,
        ))
    }

    fn binding_menu_actions(&self, id: BindingId) -> Vec<(&'static str, Act)> {
        let mut options = Vec::new();
        if self.binding_rule(id).is_some()
            || self.state.options.keybindings.contains_key(id.command)
        {
            if self.binding_default(id).is_some() {
                options.push(("Reset to default", Act::ResetKey(id)));
            }
            if !self.key_for(id).is_empty() {
                options.push(("Remove", Act::Unassign(id)));
            }
        } else {
            options.push(("Unassign", Act::Unassign(id)));
        }
        options
    }

    pub(super) fn binding_menu_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.preferences.keys.command_list.is_some() {
            return self.command_list_key(key, window, cx);
        }
        if self.preferences.keys.condition.is_some() {
            return self.condition_key(key, window, cx);
        }
        if matches!(key, "enter" | "space")
            && let Some((&id, _)) = self
                .preferences
                .keys
                .conditions
                .iter()
                .find(|(_, (target, _))| target.is_focused(window))
        {
            self.open_condition(id, window, cx);
            cx.notify();
            return true;
        }
        let Some(id) = self.preferences.keys.menu else {
            if !self.preferences.keys.adding {
                return false;
            }
            if self
                .preferences
                .keys
                .command_target
                .as_ref()
                .is_some_and(|f| f.is_focused(window))
                && matches!(key, "enter" | "space" | "down")
            {
                self.open_command_list(window, cx);
                return true;
            }
            return false;
        };
        let actions = self.binding_menu_actions(id);
        let n = actions.len();
        let ed = &mut self.preferences.keys;
        match key {
            "escape" | "tab" => ed.close(),
            "home" => ed.cursor = Some(0),
            "end" => ed.cursor = Some(n - 1),
            "down" => ed.cursor = Some(ed.cursor.map_or(0, |i| (i + 1) % n)),
            "up" => ed.cursor = Some(ed.cursor.map_or(n - 1, |i| (i + n - 1) % n)),
            "space" | "enter" => {
                if let Some((_, action)) = ed.cursor.and_then(|i| actions.get(i)) {
                    self.act(action.clone(), window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
        true
    }

    fn key_row_actions(&self, id: BindingId, cx: &Context<Self>) -> Stateful<Div> {
        let open = self.preferences.keys.menu == Some(id);
        let size_px = px(if self.preferences.phone { 32. } else { 28. });
        let mut toggle = self
            .settings_click(format!("binding-menu-{id}"), cx, move |this, win, _| {
                this.recording = None;
                this.preferences.keys.menu = Some(id);
                this.preferences.keys.cursor = win.last_input_was_keyboard().then_some(0);
            })
            .relative()
            .size(size_px)
            .tab_index(0)
            .when(!open, |s| {
                s.focus_visible(|s| s.opacity(1.).shadow(self.inset_focus_ring(2.)))
            })
            .aria_label("Shortcut actions")
            .child(icon("ellipsis").size(px(14.)).text_color(self.dim()))
            .when(!open, |s| {
                s.opacity(0.).group_hover("binding", |s| s.opacity(1.))
            })
            .when(open, |s| s.bg(self.surface()));
        if open {
            let mut menu = col()
                .id("shortcut-menu")
                .occlude()
                .w(px(160.))
                .p(px(4.))
                .rounded(px(8.))
                .border_1()
                .border_color(self.fg().opacity(0.1))
                .bg(self.surface())
                .shadow_lg();
            for (i, (title, action)) in self.binding_menu_actions(id).into_iter().enumerate() {
                let destructive = matches!(action, Act::Unassign(_));
                menu = menu.child(
                    self.button(format!("shortcut-action-{i}"), action, cx)
                        .font_weight(FontWeight::NORMAL)
                        .justify_start()
                        .h(size_px)
                        .when(self.preferences.phone, |s| s.text_size(px(16.)))
                        .rounded(px(4.))
                        .when(destructive, |s| s.text_color(rgb(0xff5b51)))
                        .when(self.preferences.keys.cursor == Some(i), |s| {
                            s.bg(self.over())
                        })
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.preferences.keys.cursor != Some(i) {
                                this.preferences.keys.cursor = Some(i);
                                cx.notify();
                            }
                        }))
                        .child(title),
                );
            }
            // The stacked row places the trigger at the leading edge.
            // End alignment there would otherwise hit the window margin.
            let (origin, corner) = if self.preferences.stacked {
                (Anchor::TopLeft, Anchor::BottomLeft)
            } else {
                (Anchor::TopRight, Anchor::BottomRight)
            };
            toggle = toggle.child(
                deferred(
                    div().absolute().top_0().left_0().child(
                        anchored()
                            .anchor(origin)
                            .position_mode(AnchoredPositionMode::Local)
                            .attach(
                                Bounds::new(point(px(0.), px(0.)), size(size_px, size_px)),
                                corner,
                            )
                            .offset(point(px(0.), px(4.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(menu),
                    ),
                )
                .priority(5),
            );
        }
        toggle
    }
    fn binding_row(
        &mut self,
        id: BindingId,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let target = self.binding_target(id, window, cx);
        let draft = self.preferences.keys.keys.get(&id);
        let dirty = self.binding_dirty(id);
        let phone = self.preferences.phone;
        let recording = self.recording == Some(id);
        let custom = self.binding_rule(id).is_some()
            || self.state.options.keybindings.contains_key(id.command);
        let unassigned = self.key_for(id).is_empty();
        let mono = MONO;
        let mut chord = self
            .settings_control(format!("record-{id}"), cx, move |this, w, cx| {
                this.act(Act::Record(id), w, cx);
            })
            .aria_label(format!("Edit shortcut for {label}"))
            .track_focus(&target)
            .tab_index(0)
            .focus_visible(|s| {
                s.border_color(self.settings_accent())
                    .shadow(self.keybinding_ring())
            })
            .h(px(if self.preferences.phone { 32. } else { 28. }))
            .px(px(6.))
            .gap(px(4.))
            .border_1()
            .border_color(transparent_black())
            .rounded(px(7.))
            .font_weight(FontWeight::NORMAL);
        if recording || dirty {
            let placeholder = if recording {
                draft.is_none() || self.preferences.keys.refocused == Some(id)
            } else {
                // Focus listeners run after the first keyboard focus frame.
                target.is_focused(window)
            };
            chord = chord
                .when(recording, |s| {
                    s.on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                        if this.recording == Some(id) {
                            this.recording = None;
                            cx.notify();
                        }
                    }))
                })
                .w(px(176.))
                .px(px(9.))
                .justify_start()
                .font_family(mono)
                .when(phone, |s| s.text_size(px(16.)))
                .bg(self.surface())
                .border_color(self.fg().opacity(0.17))
                .when(recording, |s| {
                    s.border_color(self.settings_accent())
                        .shadow(self.keybinding_ring())
                })
                .child(
                    div()
                        .flex_shrink(1.)
                        .min_w_0()
                        .truncate()
                        .when(placeholder, |s| s.text_color(self.dim()))
                        .child(if placeholder {
                            "Press shortcut".into()
                        } else {
                            shortcut_input(draft.map_or_else(|| self.key_for(id), String::as_str))
                        }),
                );
        } else {
            chord = chord
                .mr(px(-6.))
                .hover(|s| s.border_color(self.edge()).bg(self.over()));
            if unassigned {
                chord = chord.text_color(self.dim()).child("Unassigned");
            } else {
                for part in shortcut_parts(self.key_for(id)) {
                    chord = chord.child(
                        small()
                            .min_w(px(20.))
                            .text_center()
                            .px(px(4.))
                            .line_height(px(20.))
                            .rounded(px(4.))
                            .font_weight(weight())
                            .text_color(self.dim())
                            .bg(self.over())
                            .child(part.to_owned()),
                    );
                }
            }
        }
        let condition_focused = self
            .preferences
            .keys
            .conditions
            .get(&id)
            .is_some_and(|(target, _)| target.is_focused(window));
        let controls = row()
            .gap(px(6.))
            .flex_wrap()
            .justify_end()
            .children(self.shortcut_warning(id, cx))
            .child(self.key_row_actions(id, cx).when(
                target.is_focused(window) || recording || condition_focused,
                |s| s.opacity(1.),
            ))
            .when(dirty, |s| {
                s.child(self.binding_save(id, self.when_valid(id), cx))
            })
            .child(chord);
        let title_id = format!("binding-title-{id}");
        let heading = row()
            .id(title_id.clone())
            .min_w_0()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(weight())
                    .child(label),
            )
            .when(custom, |s| {
                s.child(
                    small()
                        .flex_none()
                        .font_weight(weight())
                        .text_size(px(if phone { 12. } else { 10. }))
                        .line_height(px(if phone { 18. } else { 14. }))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(self.fg().opacity(0.13))
                        .px(px(3.))
                        .bg(self.surface())
                        .child("Custom"),
                )
            });
        let info = if unassigned && !dirty {
            muted_label("No keyboard shortcut assigned. Click Unassigned to set one.")
                .line_height(px(18.))
        } else {
            self.when_control(id, window, cx)
        };
        self.setting_layout()
            .group("binding")
            .child(
                col()
                    .min_w_0()
                    .gap(px(4.))
                    .when(!self.preferences.stacked, |s| s.flex_1())
                    .when(self.preferences.stacked, |s| s.w_full())
                    .child(row().child(self.with_hint(
                        heading,
                        title_id,
                        shortcuts::external_command(id.command).into(),
                        true,
                        cx,
                    )))
                    .child(info),
            )
            .child(controls)
    }
}
