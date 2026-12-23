use super::actions::ThreadSubmenu;
mod branches;
mod confirm;
use super::*;
pub(super) use branches::BranchCopy;
mod commit;
mod context;
pub(super) use context::DesktopMenu;
mod default_ref;
mod edit;
pub(super) use commit::{ChangeDraft, PushReview};
pub(super) use edit::EditMenu;
mod custom;
mod folders;
mod layout;
mod move_thread;
mod transfer;
pub(super) use transfer::TransferDialog;
mod navigation;
pub(super) use layout::branch_label;
pub(super) use move_thread::MoveThread;
pub(super) use navigation::MenuNavigation;
mod palette;
pub(super) use palette::{PaletteQuery, PaletteSearch};
mod picker;
mod projects;
pub(super) use projects::{DraftProjectPicker, ScopeProject};
mod search;
pub(super) use custom::CustomSnooze;
pub(super) use folders::{FolderBrowser, ProjectSources};
pub(super) use picker::{MODES, ModelPickerState, model_rank};
pub(super) use search::ProjectSearch;

#[derive(Clone)]
pub(super) struct Item {
    pub(super) icon: &'static str,
    pub(super) title: String,
    pub(super) hint: String,
    pub action: Act,
}

struct FastHash(u64);

impl FastHash {
    const K: u64 = 0x517cc1b727220a95;

    #[inline]
    fn new() -> Self {
        Self(0xcbf29ce484222325)
    }

    #[inline]
    fn u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(Self::K);
    }

    #[inline]
    fn u128(&mut self, v: u128) {
        self.u64(v as u64);
        self.u64((v >> 64) as u64);
    }

    #[inline]
    fn i64(&mut self, v: i64) {
        self.u64(v as u64);
    }

    #[inline]
    fn usize(&mut self, v: usize) {
        self.u64(v as u64);
    }

    #[inline]
    fn u8(&mut self, v: u8) {
        self.u64(u64::from(v));
    }

    #[inline]
    fn bool(&mut self, v: bool) {
        self.u64(u64::from(v));
    }

    #[inline]
    fn bytes(&mut self, data: &[u8]) {
        self.usize(data.len());
        let mut chunks = data.chunks_exact(8);
        for chunk in &mut chunks {
            self.u64(u64::from_ne_bytes(chunk.try_into().unwrap()));
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            let mut tail = [0u8; 8];
            tail[..rem.len()].copy_from_slice(rem);
            self.u64(u64::from_ne_bytes(tail));
        }
    }

    #[inline]
    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
}

fn contains_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let nb = needle_lower.as_bytes();
        let hb = haystack.as_bytes();
        if nb.len() > hb.len() {
            return false;
        }
        return hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb));
    }
    haystack.to_lowercase().contains(needle_lower)
}

struct PaletteCache {
    host_id: EntityId,
    query: SharedString,
    bucket: i64,
    fingerprint: u64,
    items: Vec<Item>,
}

thread_local! {
    static PALETTE_CACHE: std::cell::RefCell<Option<PaletteCache>> =
        const { std::cell::RefCell::new(None) };
}
impl Workspace {
    pub(in crate::ui) fn menu_snooze_options(&self) -> Vec<(String, String, Option<i64>)> {
        let saved = &self.custom_snooze.preset_times;
        let mut options = self.snooze_options();
        for (index, (label, hint, wake)) in options.iter_mut().enumerate() {
            if let Some((_, shown, _)) = saved
                .iter()
                .find(|(name, _, time)| {
                    name == label && time.map(|t| t / 60) == wake.map(|t| t / 60)
                })
                .or_else(|| saved.get(index).filter(|(name, _, _)| name == label))
            {
                hint.clone_from(shown);
            }
        }
        options
    }

    pub(super) fn has_palette_back(&self) -> bool {
        self.back_menu.iter().any(|(m, _)| {
            matches!(
                m,
                Menu::Palette
                    | Menu::PaletteThread(..)
                    | Menu::AddProject
                    | Menu::ProjectHosts
                    | Menu::NewThread
                    | Menu::Themes
                    | Menu::Appearance
            )
        })
    }

    pub(super) fn in_palette_submenu(&self) -> bool {
        matches!(
            self.menu,
            Some(
                Menu::Appearance
                    | Menu::Themes
                    | Menu::AddProject
                    | Menu::ProjectHosts
                    | Menu::NewThread
                    | Menu::PaletteThread(..)
                    | Menu::Field(Field::Create | Field::Project | Field::Clone(_))
            )
        ) || (self.menu.is_some() && self.has_palette_back())
    }

    fn copy_notice_label(title: &str) -> &'static str {
        match title {
            "Copy link" => "Link copied",
            "Thread ID" | "Copy other: Thread ID" => "Thread ID copied",
            "Branch" | "Copy other: Branch" => "Branch copied",
            "Path" | "Copy other: Path" => "Path copied",
            _ => "Copied",
        }
    }

    pub(super) fn activate_item(
        &mut self,
        title: &str,
        action: Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let copy_notice = matches!(action, Act::Copy(_)).then(|| Self::copy_notice_label(title));
        self.activate(action, window, cx);
        if let Some(notice) = copy_notice {
            self.temporary_notice(notice.into(), cx);
            cx.notify();
        }
    }

    fn can_restore_files(&self, id: Id, key: Id) -> bool {
        self.current().is_some_and(|t| {
            t.id == id
                && !self.status.missing
                && self.state.isolated_for_restore(t)
                && t.rollback_turns(&self.messages, key)
                    .is_some_and(|turns| t.rollback_matches_branch(&turns, &self.status.branch))
        })
    }

    pub(super) fn rewind_description(&self, id: Id, key: Id) -> &'static str {
        if self.current().is_some_and(|t| {
            t.id == id
                && self
                    .messages
                    .iter()
                    .skip_while(|m| m.id != key)
                    .any(|m| t.checkpoints.iter().any(|c| c.turn == m.id && c.background))
        }) {
            return "Rewind messages only. A background agent was working after a reply. File restore could overwrite your own edits.";
        }
        if self
            .current()
            .is_some_and(|t| t.id == id && !self.state.isolated_for_restore(t))
        {
            "Rewind the chat and return this prompt and its attachments to the composer. File restore requires an isolated worktree so other conversations keep their changes."
        } else if !self.can_restore_files(id, key) {
            "Rewind chat to before this message. Your prompt and attachments return to the composer. No file snapshot is available for this turn."
        } else if !self.can_write_workspace(id) {
            "Rewind chat to before this message. Your prompt and attachments return to the composer. Restoring files requires write access."
        } else {
            "Rewind chat to before this message. Your prompt and attachments return to the composer. Restoring files overwrites later edits to affected files."
        }
    }

    pub(super) fn can_write_workspace(&self, id: Id) -> bool {
        self.state
            .threads
            .iter()
            .any(|t| t.id == id && !t.conversation_locked())
            && self
                .state
                .client_scopes
                .as_ref()
                .is_none_or(|scopes| scopes.contains(&g3_server::transport::pairing::Scope::Write))
    }

    pub(super) fn disabled_result(&self, action: &Act) -> bool {
        matches!(action, Act::Unavailable)
            || (matches!(self.menu, Some(Menu::Palette | Menu::PaletteThread(..)))
                && (!self.thread_action_enabled(action)
                    || matches!(action, Act::Panel(Panel::Linked)) && !self.has_links()
                    || matches!(action, Act::Panel(Panel::Agents)) && !self.has_subagents()))
            || (self.menu == Some(Menu::AddProject)
                && matches!(action, Act::Settings("Source control & issues")))
    }

    pub(super) fn move_menu_selection(&mut self, up: bool, cx: &App) {
        let items = self.items(cx);
        let count = items.len();
        let mut pos = self.cursor;
        for _ in 0..count {
            pos = if pos >= count {
                if up { count - 1 } else { 0 }
            } else {
                (pos + if up { count - 1 } else { 1 }) % count
            };
            if !self.disabled_result(&items[pos].action) {
                self.menu_navigated = true;
                self.cursor = pos;
                if pos == 0 && self.menu != Some(Menu::Files)
                    || self.menu == Some(Menu::Field(Field::Create)) && pos == 1
                {
                    self.menu_scroll.set_offset(Point::default());
                } else if self.menu == Some(Menu::Models)
                    && pos + 1 == count
                    && let Some(entry) = self.menu_scroll.bounds_for_item(pos)
                {
                    // Keyboard navigation only reveals the final row. A wheel
                    // can continue into the remaining bottom padding.
                    let mut offset = self.menu_scroll.offset();
                    let full_slot = self.model_picker.setting.is_some()
                        && matches!(self.settings, Some("Threads" | "Projects"))
                        && matches!(items[pos].action, Act::ToggleLegacyModels);
                    let bottom =
                        self.menu_scroll.bounds().bottom() - px(if full_slot { 0. } else { 4. });
                    offset.y = offset
                        .y
                        .min(bottom - entry.bottom())
                        .max(-self.menu_scroll.max_offset().y);
                    self.menu_scroll.set_offset(offset);
                } else if pos + 1 == count {
                    self.menu_scroll.scroll_to_bottom();
                } else if matches!(
                    self.menu,
                    Some(
                        Menu::Palette
                            | Menu::PaletteThread(..)
                            | Menu::AddProject
                            | Menu::ProjectHosts
                            | Menu::Files
                            | Menu::NewThread
                    )
                ) && let Some(entry) = self.menu_scroll.bounds_for_item(pos)
                {
                    // Keep the selected command inside the list's two fades.
                    let view = self.menu_scroll.bounds();
                    // In Ctrl+P the project name and the first file share a
                    // layout entry. Only the file is a selectable result.
                    let first_file = pos == 0 && self.menu == Some(Menu::Files);
                    let top = entry.top() + if first_file { px(28.) } else { px(0.) };
                    let pad =
                        px(24.).min(((view.size.height - (entry.bottom() - top)) / 2.).max(px(0.)));
                    let mut offset = self.menu_scroll.offset();
                    if entry.bottom() + offset.y > view.bottom() - pad {
                        offset.y = view.bottom() - pad - entry.bottom();
                    } else if top + offset.y < view.top() + pad {
                        offset.y = view.top() + pad - top;
                    }
                    offset.y = offset.y.clamp(-self.menu_scroll.max_offset().y, px(0.));
                    self.menu_scroll.set_offset(offset);
                } else {
                    self.menu_scroll.scroll_to_item(pos);
                }
                if self.menu == Some(Menu::Models) {
                    self.reveal_picker_row(
                        pos,
                        matches!(items[pos].action, Act::ToggleLegacyModels),
                    );
                }
                return;
            }
        }
    }

    pub(in crate::ui) fn menu_navigation_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = self.menu else { return false };
        if matches!(menu, Menu::ProjectHosts | Menu::Field(Field::Create))
            && key.modifiers.modified()
            && shortcuts::chord(key)
                == self
                    .state
                    .options
                    .keybindings
                    .get("thread.pin")
                    .map_or("Mod+Shift+P", String::as_str)
            && let Some(Act::HostAdd(id)) = self.items(cx).get(self.cursor).map(|item| &item.action)
        {
            self.toggle_project_host_pin(*id, cx);
            return true;
        }
        if menu == Menu::Group(GroupMenu::Choose) {
            match key.key.as_str() {
                "enter" => {
                    let action = if self.menu_navigated {
                        self.items(cx).get(self.cursor).map(|i| i.action.clone())
                    } else {
                        self.group_submit(cx).1
                    };
                    if let Some(action) = action {
                        self.act(action, window, cx);
                    }
                    return true;
                }
                "up" | "down" => {
                    if !self.menu_navigated {
                        self.cursor = usize::MAX;
                    }
                    self.move_menu_selection(key.key == "up", cx);
                    cx.notify();
                    return true;
                }
                _ => {}
            }
        }
        if matches!(
            menu,
            Menu::Palette
                | Menu::PaletteThread(..)
                | Menu::AddProject
                | Menu::ProjectHosts
                | Menu::Field(Field::Create | Field::Clone(_))
        ) && self.palette_form_key(menu, key, window, cx)
        {
            return true;
        }
        if let Menu::Snooze(id) = menu
            && key.key == "tab"
            && self
                .custom_snooze
                .origin
                .as_ref()
                .is_some_and(|o| o.thread == id)
        {
            self.act(Act::Dismiss, window, cx);
            self.move_snooze_focus(id, key.modifiers.shift, window, cx);
            return true;
        }
        if menu == Menu::Attachments && matches!(key.key.as_str(), "escape" | "tab") {
            let primary = !self.model_picker.is_side();
            self.act(Act::Dismiss, window, cx);
            if primary {
                self.area_focus.navigation["paperclip"].focus(window, cx);
                if key.key == "tab"
                    && !key.modifiers.shift
                    && !self.draft_strip_key(key, window, cx)
                {
                    window.focus_next(cx);
                }
            }
            return true;
        }
        if matches!(
            menu,
            Menu::DraftWorkspace | Menu::DraftHost | Menu::Attachments
        ) {
            let rows = self.items(cx);
            let labels = rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>();
            if let Some(next) = self.select_nav.next(key, self.cursor, &labels) {
                self.cursor = next;
                self.menu_navigated = true;
                cx.notify();
                return true;
            }
            if matches!(key.key.as_str(), "enter" | "space") {
                if let Some(row) = rows.get(self.cursor) {
                    self.act(row.action.clone(), window, cx);
                }
                return true;
            }
            if key.key == "tab" {
                self.act(Act::Dismiss, window, cx);
                return true;
            }
        }
        if key.key == "escape"
            && self.flyout.is_none()
            && let Menu::Title(id) = menu
            && self.selected == Some(id)
        {
            self.act(Act::Dismiss, window, cx);
            self.area_focus.navigation["title"].focus(window, cx);
            return true;
        }
        if menu == Menu::Branches && self.branch_picker_key(key, window, cx) {
            return true;
        }
        if !matches!(
            menu,
            Menu::Palette
                | Menu::NewThread
                | Menu::Themes
                | Menu::Appearance
                | Menu::PaletteThread(..)
                | Menu::AddProject
                | Menu::ProjectHosts
                | Menu::Field(Field::Clone(_) | Field::Project | Field::Create)
        ) {
            if self.thread_menu_key(&key.key, window, cx) {
                return true;
            }
            if !matches!(
                menu,
                Menu::Thread(_)
                    | Menu::HostThread(..)
                    | Menu::Title(_)
                    | Menu::Header(_)
                    | Menu::Snooze(_)
                    | Menu::AutoSettle(_)
                    | Menu::CopyThread(_)
            ) && !self.back_menu.is_empty()
                && (key.key == "escape"
                    || (key.key == "backspace" && self.query.read(cx).value().is_empty()))
            {
                self.pop_palette(menu, true, window, cx);
                return true;
            }
            return false;
        }
        let empty = self.query.read(cx).value().is_empty();
        if (key.key == "escape" || key.key == "backspace" && empty) && !self.back_menu.is_empty() {
            self.pop_palette(menu, true, window, cx);
            return true;
        }
        if matches!(
            menu,
            Menu::Palette
                | Menu::AddProject
                | Menu::ProjectHosts
                | Menu::NewThread
                | Menu::Themes
                | Menu::Appearance
                | Menu::PaletteThread(..)
        ) && !key.modifiers.modified()
            && matches!(key.key.as_str(), "home" | "end")
        {
            // Start outside the list to reach the first or last enabled row.
            self.cursor = usize::MAX;
            self.move_menu_selection(key.key == "end", cx);
            cx.notify();
            // The key also moves the caret when the search field has focus.
            return !self.query.read(cx).focus_handle(cx).is_focused(window);
        }
        if matches!(
            menu,
            Menu::Palette
                | Menu::PaletteThread(..)
                | Menu::Themes
                | Menu::Appearance
                | Menu::AddProject
                | Menu::ProjectHosts
        ) {
            if key.key == "enter" {
                let items = self.items(cx);
                let active = items
                    .get(self.cursor)
                    .filter(|item| !self.disabled_result(&item.action))
                    .or_else(|| {
                        items
                            .iter()
                            .find(|item| !self.disabled_result(&item.action))
                    });
                if let Some(item) = active {
                    self.activate_item(&item.title, item.action.clone(), window, cx);
                }
                return true;
            }
            if !key.modifiers.modified() && matches!(key.key.as_str(), "up" | "down") {
                let items = self.items(cx);
                if !items
                    .get(self.cursor)
                    .is_some_and(|item| !self.disabled_result(&item.action))
                    && let Some(first) = items
                        .iter()
                        .position(|item| !self.disabled_result(&item.action))
                {
                    self.cursor = first;
                }
                self.move_menu_selection(key.key == "up", cx);
                cx.notify();
                return true;
            }
        }
        if menu == Menu::Palette && key.modifiers.modified() {
            let chord = shortcuts::chord(key);
            let command = self.bound_command(&chord, window, cx);
            let binding = self
                .state
                .options
                .keybindings
                .get("thread.pin")
                .map_or("Mod+Shift+P", String::as_str);
            if binding == chord
                && let Some(item) = self.items(cx).get(self.cursor)
                && let Some(owner) = item.palette_owner(self, cx)
                && let Some(id) = owner.palette_project_id(item)
            {
                self.toggle_picker_pin(item.palette_host(), id, cx);
                cx.notify();
                return true;
            }
            if !chord.is_empty()
                && (1..=9).any(|n| self.jump_binding(n) == chord)
                && let Some(item) = self.items(cx).into_iter().find(|item| {
                    self.palette_project_binding(item).as_deref() == Some(chord.as_str())
                })
            {
                self.activate(item.action, window, cx);
                return true;
            }
            if matches!(
                command,
                Some("chat.new" | "chat.newLocal" | "chat.newWithoutProject")
            ) {
                let choice = self.items(cx).into_iter().find(|item| match item.action {
                    Act::Menu(Menu::NewThread) => command == Some("chat.new"),
                    Act::New(_) if item.icon == "square-pen" => command == Some("chat.newLocal"),
                    Act::New(None) => command == Some("chat.newWithoutProject"),
                    _ => false,
                });
                if let Some(item) = choice {
                    self.activate(item.action, window, cx);
                    return true;
                }
            }
            if command == Some("chat.copy") {
                self.act(Act::CopyReference, window, cx);
                return true;
            }
            if self.current().is_some_and(|t| !t.unsent) && command == Some("chat.find") {
                self.act(Act::Menu(Menu::FindHere), window, cx);
                return true;
            }
        }
        false
    }

    pub(super) fn pop_palette(
        &mut self,
        from: Menu,
        _keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = from;
        self.act(Act::MenuBack, window, cx);
        if let Some(
            previous @ (Menu::Palette
            | Menu::PaletteThread(..)
            | Menu::AddProject
            | Menu::ProjectHosts
            | Menu::Themes
            | Menu::Appearance
            | Menu::NewThread),
        ) = self.menu
        {
            // Keep row 0 highlighted after the restored query emits InputEvent::Change.
            cx.defer_in(window, move |this, _, cx| {
                if this.menu == Some(previous) {
                    this.cursor = 0;
                    this.menu_navigated = true;
                    cx.notify();
                }
            });
        }
    }

    pub(super) fn show_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_menu(menu, None, window, cx);
    }

    pub(super) fn composer_menu(
        &mut self,
        menu: Menu,
        side: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu(menu, side, String::new(), window, cx);
    }

    pub(super) fn open_menu(
        &mut self,
        menu: Menu,
        side: Option<Id>,
        filter: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if menu == Menu::FindHere
            && self.panel.is_some()
            && self.panel_sheet(window)
            && self.panel != Some(Panel::Diff)
        {
            return;
        }
        self.model_picker.side = side;
        self.prepare_thread_menu(menu, cx);
        self.folders.palette_query = false;
        self.flyout = None;
        self.find = if menu == Menu::FindHere {
            Default::default()
        } else {
            self.suspended_find(cx)
        };
        self.highlight = None;
        self.menu_anchor = if matches!(menu, Menu::Title(_)) {
            let b = self.title_bounds.get();
            point(b.left() + px(4.), b.bottom() + px(1.))
        } else {
            window.mouse_position()
        };
        self.menu_scroll = ScrollHandle::new();
        let focus_effort = menu == Menu::Effort;
        let menu = if focus_effort { Menu::Models } else { menu };
        if matches!(menu, Menu::Palette | Menu::Files | Menu::Contents) {
            self.area_focus.palette_return = window.focused(cx).filter(|focus| {
                focus != &self.focus && focus != &self.query.read(cx).focus_handle(cx)
            });
        }
        self.menu = Some(menu);
        if menu == Menu::ConfirmPush && !self.prepare_push() {
            self.menu = None;
            self.toast = Some("No push destination. Check your remote and branch.".into());
            return;
        }
        if matches!(
            menu,
            Menu::Snooze(_)
                | Menu::HostThread(..)
                | Menu::Group(GroupMenu::Heading)
                | Menu::Thread(_)
                | Menu::Header(_)
                | Menu::Title(_)
                | Menu::Palette
                | Menu::PaletteThread(_, ThreadSubmenu::Snooze)
        ) {
            self.custom_snooze.origin = None;
            self.custom_snooze.host = None;
            // The visible times stay fixed during navigation. Relative durations
            // are still resolved against the clock at the time of selection.
            self.custom_snooze.preset_times = self.snooze_options();
        }
        if let Menu::Thread(id) | Menu::Title(id) | Menu::Header(id) = menu
            && self.selected != Some(id)
            && self
                .state
                .threads
                .iter()
                .any(|t| t.id == id && t.has_checkout_selection() && t.project.is_some())
        {
            self.request(Request::Workspace(id, WorkspaceAction::Status));
        }
        if matches!(menu, Menu::Mcp | Menu::DeviceSetup) {
            self.back_menu.clear();
            self.focus.focus(window, cx);
            return;
        }
        self.find_offset = 0;
        self.menu_navigated = false;
        self.cursor = 0;
        if let Menu::Transfer(id) = menu {
            self.begin_transfer(id, window, cx);
            return;
        }
        if menu == Menu::Group(GroupMenu::Edit) {
            self.start_group_editor(window, cx);
        }
        if matches!(
            menu,
            Menu::HostThread(..) | Menu::Folder(_) | Menu::Group(GroupMenu::Heading)
        ) {
            self.cursor = usize::MAX;
            self.focus.focus(window, cx);
            return;
        }
        if menu.asks_confirmation() || self.default_ref_warning().is_some() {
            self.menu_navigated = window.last_input_was_keyboard();
            self.focus.focus(window, cx);
            return;
        }
        if matches!(menu, Menu::Title(_) | Menu::Attachments) && window.last_input_was_keyboard() {
            self.menu_navigated = true;
        } else if matches!(
            menu,
            Menu::Attachments
                | Menu::Thread(_)
                | Menu::Header(_)
                | Menu::Title(_)
                | Menu::Snooze(_)
        ) {
            self.cursor = usize::MAX;
        }
        if matches!(menu, Menu::Projects | Menu::NewThread) {
            self.start_project_picker(menu, cx);
            if menu == Menu::NewThread {
                self.cursor = 0;
            }
        } else if menu == Menu::Palette {
            // The scratch destination has its own shortcut and does not
            // take a number from the project suggestions.
            self.start_project_picker(Menu::Palette, cx);
            self.cursor = 0;
        }
        self.palette_search = Default::default();
        let mut text = match menu {
            Menu::Palette
            | Menu::PaletteThread(..)
            | Menu::ProjectHosts
            | Menu::Field(Field::Create) => filter,
            Menu::AddProject => std::mem::take(&mut self.project_sources.source_filter),
            _ => String::new(),
        };
        let search_placeholder;
        let placeholder = match menu {
            Menu::Group(m) => self.group_placeholder(m, &mut text),
            Menu::Folder(_) => "",
            Menu::Models => "Search models...",
            Menu::FilterProjects => "Search projects...",
            Menu::Projects => "Search projects…",
            Menu::Move(_) => {
                self.move_thread = Default::default();
                "Search projects"
            }
            Menu::Themes
            | Menu::Appearance
            | Menu::PaletteThread(..)
            | Menu::AddProject
            | Menu::ProjectHosts
            | Menu::NewThread => "Search...",
            Menu::Palette => "Search commands, projects, and threads…",
            Menu::FindHere if self.panel == Some(Panel::Diff) => "Find in diff…",
            Menu::FindHere => "Find in thread",
            Menu::Field(field) => match field {
                Field::AttachFolder => {
                    if self.client.remote {
                        "Folder path on server"
                    } else {
                        "Folder path"
                    }
                }
                Field::Import => {
                    "Full path to a Codex, Claude or Pi JSONL transcript on the server"
                }
                Field::Compare => "Base branch or commit to compare with HEAD",
                Field::CommitDiff => "Commit hash",
                Field::Promote(..) => "Project name",
                Field::Wake(_) => {
                    self.custom_snooze.reset_dialog(self.uses_24_hour_clock());
                    self.query.update(cx, |q, cx| {
                        q.set_value("2", window, cx);
                        q.set_placeholder("", window, cx);
                    });
                    self.focus.focus(window, cx);
                    return;
                }
                Field::ProjectName(id) => {
                    text = self.project_name(Some(id));
                    "Project name"
                }
                Field::Schedule => "Delay in minutes, daily HH:MM, or every 30m",
                Field::Project => {
                    text = self.project_root();
                    "Search..."
                }
                Field::Create => "Project name",
                Field::Clone(false) => "Enter Git clone URL",
                Field::Clone(true) => "Enter GitHub repository (owner/repo)",

                Field::Labels(id) => {
                    if let Some(t) = self.state.threads.iter().find(|t| t.id == id) {
                        text = t.labels.join(", ");
                    }
                    "Labels separated by commas"
                }
                Field::Model => "Model ID",
                Field::Ask(..) => "Your answer",
                Field::Comment(_) => "Write a review comment for the agent…",
                Field::Commit => "Commit message for staged changes",
                Field::CommitChanges => "Leave empty to auto-generate",
                Field::Worktree => {
                    text = self.start_worktree(cx);
                    "New branch name"
                }
                Field::Attach => {
                    if self.client.remote {
                        "File path on server"
                    } else {
                        "File path"
                    }
                }
                Field::Pr => "Pull request title",
                Field::LinkPull(_) => "Pull request URL or #42",
            },
            Menu::Branches => {
                self.workspace(WorkspaceAction::Branches);
                "Search refs..."
            }
            Menu::Files | Menu::Contents => {
                search_placeholder = self.begin_search(menu, cx);
                &search_placeholder
            }
            Menu::Scripts => {
                self.workspace(WorkspaceAction::Scripts);
                "Project actions"
            }
            Menu::ConfirmOrganize(_, Section::Archived) => "Archive this thread?",
            Menu::ConfirmOrganize(..) => "Unpin this thread?",
            Menu::ConfirmTerminal(_) => "Close this terminal and stop any running processes?",
            Menu::ConfirmQuit { .. } if !self.disconnected && self.has_edited_answers(cx) => {
                "Keep unfinished answers in your thread drafts? Quitting may stop running agents."
            }
            Menu::ConfirmQuit { restart: true } => {
                "Restarting may discard unsaved edits and stop local agents or Git operations. Restart anyway?"
            }
            Menu::ConfirmQuit { .. } if self.desktop_running_agents(cx) => {
                "Quitting can stop local agents and Git operations. Remote work may continue. Quit anyway?"
            }
            Menu::ConfirmQuit { .. } if self.disconnected => {
                "Disconnected. Save unsent work locally before quitting?"
            }
            Menu::ConfirmQuit { .. }
                if self.unfinished_diff(cx) || self.docs.values().any(|doc| doc.reviewing(cx)) =>
            {
                "Discard unfinished file comments and quit?"
            }
            Menu::ConfirmQuit { .. } => "Unsaved files or running agents. Quit anyway?",
            Menu::ConfirmInstallUpdate => "Install update and restart G3 Code?",
            Menu::ConfirmReload(id) if self.docs.get(&id).is_some_and(|doc| doc.reviewing(cx)) => {
                "Discard the unfinished comment and reopen from disk?"
            }
            Menu::ConfirmReload(_) => "Discard changes and reopen from disk?",
            Menu::ConfirmPush => "Push changes?",
            Menu::ConfirmDelete(_) => "Delete this conversation permanently?",
            Menu::ConfirmScript(_) => "Run this command in your workspace?",
            _ => "Search…",
        };
        if menu == Menu::DraftWorkspace {
            self.workspace(WorkspaceAction::Branches);
        }
        if matches!(
            menu,
            Menu::DraftWorkspace | Menu::DraftHost | Menu::Attachments
        ) {
            self.select_nav = Default::default();
            if menu != Menu::Attachments {
                self.cursor = self.draft_selection(menu, cx);
            }
            self.focus.focus(window, cx);
            return;
        }
        if menu == Menu::FilterProjects {
            self.begin_project_scope(cx);
            self.cursor = self.scope_cursor();
        }
        if menu == Menu::Field(Field::Project) {
            self.start_folders(&text, None);
        }
        if matches!(menu, Menu::AddProject | Menu::Field(Field::Create)) {
            self.request(Request::ProjectSources);
        }
        if menu == Menu::AddProject
            && matches!(self.back_menu.last(), Some((Menu::Field(Field::Create), _)))
        {
            // Add existing project replaces New project. Repeatedly switching
            // between these two views must not grow the Back stack.
            self.back_menu.pop();
            if matches!(self.back_menu.last(), Some((Menu::AddProject, _))) {
                self.back_menu.pop();
                // Restore the first row only when returning to the source
                // picker. Opening it from the palette starts unselected.
                cx.defer_in(window, |this, _, cx| {
                    if this.menu == Some(Menu::AddProject) {
                        this.cursor = 0;
                        this.menu_navigated = true;
                        cx.notify();
                    }
                });
            }
        }
        if matches!(menu, Menu::Field(Field::Clone(_) | Field::Create)) {
            self.folders = Default::default();
        }
        let private = matches!(menu,Menu::Field(Field::Ask(thread,id)) if self.questions.get(&thread)
            .is_some_and(|q|q.id==id && matches!(q.input,Some(QuestionInput::Private))));
        self.query.update(cx, |q, cx| {
            q.set_value(text, window, cx);
            q.set_masked(private, window, cx);
            if menu == Menu::Field(Field::Project) {
                q.set_scroll_offset(point(px(-1_000_000.), px(0.)), cx);
            }
            q.set_placeholder(placeholder.to_owned(), window, cx);
            if matches!(menu, Menu::Files | Menu::Contents) && self.current().is_none() {
                self.focus.focus(window, cx);
            } else {
                q.focus(window, cx);
            }
            if matches!(
                menu,
                Menu::Field(Field::Worktree) | Menu::Group(GroupMenu::Edit)
            ) {
                q.select_all(window, cx);
            }
        });
        if matches!(
            menu,
            Menu::Palette
                | Menu::PaletteThread(..)
                | Menu::Themes
                | Menu::Appearance
                | Menu::AddProject
                | Menu::ProjectHosts
                | Menu::NewThread
        ) {
            cx.defer_in(window, move |this, _, cx| {
                if this.menu == Some(menu) && this.cursor == usize::MAX {
                    this.cursor = 0;
                    cx.notify();
                }
            });
        }
        if let Menu::Field(field @ (Field::CommitChanges | Field::Pr)) = menu {
            self.start_change(field == Field::Pr, window, cx);
        }
        if matches!(menu, Menu::Models | Menu::Permissions) {
            self.start_picker(focus_effort, side, window, cx);
        }
    }
    pub(super) fn submit_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Menu::Field(field)) = self.menu else {
            return;
        };
        let value = if matches!(field, Field::Ask(..)) {
            self.query.read(cx).value().to_string()
        } else {
            self.query.read(cx).value().trim().to_string()
        };
        if value.is_empty() && !matches!(field, Field::Labels(_) | Field::Wake(_)) {
            return;
        }
        let action = match field {
            Field::Import => {
                let id = Id::new_v4();
                self.pending = Some(id);
                Act::Request(Request::Import {
                    id,
                    project: self.current().and_then(|t| t.project),
                    path: value.into(),
                })
            }
            Field::Compare => Act::Work(WorkspaceAction::Compare(
                value,
                self.state.options.ignore_whitespace,
            )),
            Field::CommitDiff => Act::Work(WorkspaceAction::ShowCommit(value)),
            Field::Promote(host, id) => {
                Act::Request(Request::Edit(id, Edit::Promote(value))).on_host(host)
            }
            Field::Wake(id) => return self.submit_snooze(id, &value, window, cx),
            Field::ProjectName(id) => Act::Request(Request::RenameProject(id, value)),
            Field::Schedule => {
                let Some(id) = self.selected else {
                    return;
                };
                let prompt = self.composer.read(cx).value().to_string();
                if prompt.trim().is_empty() {
                    self.toast =
                        Some("Write a prompt in the composer before scheduling it.".into());
                    cx.notify();
                    return;
                }
                let schedule = if let Some(clock) = value.strip_prefix("daily ") {
                    Schedule::FixedTime {
                        time_of_day: clock.into(),
                        weekdays: Vec::new(),
                    }
                } else if let Some(minutes) = value
                    .strip_prefix("every ")
                    .and_then(|t| t.trim_end_matches('m').parse::<u64>().ok())
                {
                    Schedule::Interval {
                        every_ms: minutes.saturating_mul(60000),
                    }
                } else if let Ok(minutes) = value.parse::<u32>()
                    && (1..=5256000).contains(&minutes)
                {
                    Schedule::Once {
                        run_at: (chrono::Utc::now() + chrono::Duration::minutes(minutes.into()))
                            .to_rfc3339(),
                    }
                } else {
                    self.toast = Some("Use a delay in minutes, daily 09:00, or every 30m.".into());
                    cx.notify();
                    return;
                };
                if let Err(err) = schedule.after(now()) {
                    self.toast = Some(err.to_string());
                    cx.notify();
                    return;
                }
                let files = match self.prepare_image_attachments(
                    self.attachments.get(&id).cloned().unwrap_or_default(),
                ) {
                    Ok(files) => files,
                    Err(error) => {
                        self.toast = Some(error);
                        cx.notify();
                        return;
                    }
                };
                self.settings = Some("Scheduled tasks");
                Act::Request(Request::Task(
                    id,
                    TaskAction::Create(
                        Box::new(schedule),
                        api::Prompt {
                            readable_threads: Vec::new(),
                            agent_origin: false,
                            id: Id::new_v4(),
                            text: self.reply_prompt(id, &prompt),
                            files,
                            selection: self.selection.clone(),
                        },
                    ),
                ))
            }
            Field::Create => {
                self.create_named_project(value, cx);
                return;
            }
            Field::Clone(github) => {
                self.clone_destination(value, github, window, cx);
                return;
            }
            Field::Project => {
                self.submit_folder(cx);
                return;
            }

            Field::Labels(id) => Act::Request(Request::Edit(
                id,
                Edit::Label(
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(String::from)
                        .collect(),
                ),
            )),
            Field::Model => Act::Choose(Selection {
                model: value,
                ..self.picker_selection().clone()
            }),
            Field::Ask(id, q) => {
                if self
                    .questions
                    .get(&id)
                    .is_some_and(|active| active.id == q && active.literal_text)
                {
                    Act::Request(Request::AnswerText(id, q, value))
                } else {
                    Act::Request(Request::Answer(id, q, value))
                }
            }
            Field::Comment(id) => {
                if self.selected != Some(id) {
                    return;
                }
                let Some(context) = self.review_line.take() else {
                    return;
                };
                Act::AppendComment(format!("{context}\n{value}"))
            }
            Field::Commit => Act::Work(WorkspaceAction::Commit(value)),
            Field::Worktree => {
                let Some(action) = self.worktree_action(&value) else {
                    return;
                };
                Act::Work(action)
            }
            Field::Attach | Field::AttachFolder => {
                let raw = if !self.client.remote
                    && let Some(rel) = value.strip_prefix("~/")
                    && let Some(home) = std::env::var_os("HOME")
                {
                    PathBuf::from(home).join(rel)
                } else {
                    PathBuf::from(&value)
                };
                if !self.client.remote {
                    let target = self.model_picker.side.or(self.selected);
                    let thread = target
                        .map(|id| self.queue.thread(id).unwrap_or(id))
                        .and_then(|id| self.state.threads.iter().find(|t| t.id == id));
                    let resolved = thread.map_or_else(|| raw.clone(), |t| t.cwd.join(&raw));
                    match std::fs::metadata(&resolved) {
                        Ok(meta) if field == Field::AttachFolder && !meta.is_dir() => {
                            self.toast = Some(format!("Not a folder: {}", resolved.display()));
                            cx.notify();
                            return;
                        }
                        Ok(meta) if meta.is_file() => {
                            if let Err(err) = std::fs::File::open(&resolved) {
                                self.toast =
                                    Some(format!("Cannot read {}: {err}", resolved.display()));
                                cx.notify();
                                return;
                            }
                        }
                        Ok(_) => {}
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                            self.toast =
                                Some(format!("Path does not exist: {}", resolved.display()));
                            cx.notify();
                            return;
                        }
                        Err(err) => {
                            self.toast =
                                Some(format!("Cannot access {}: {err}", resolved.display()));
                            cx.notify();
                            return;
                        }
                    }
                }
                Act::AddFile(raw)
            }
            Field::LinkPull(id) => {
                if self.selected != Some(id)
                    || self.linking.is_some()
                    || LinkedPull::reference(&value, self.status.github.as_deref()).is_err()
                {
                    return;
                }
                match self
                    .client
                    .send(Request::Workspace(id, WorkspaceAction::LinkPull(value)))
                {
                    Ok(key) => self.linking = Some(key),
                    Err(err) => self.toast = Some(err.to_string()),
                }
                cx.notify();
                return;
            }
            Field::Pr | Field::CommitChanges => return,
        };
        self.act(action, window, cx);
    }
    pub(super) fn draft_selection(&self, menu: Menu, cx: &App) -> usize {
        if menu == Menu::DraftHost {
            self.draft_hosts(cx)
                .iter()
                .position(|h| h.current)
                .unwrap_or_default()
        } else {
            usize::from(
                self.current()
                    .is_some_and(|t| self.draft_worktree_plan(t).is_some()),
            )
        }
    }
    #[inline]
    pub(in crate::ui) fn project_name_str(&self, id: Option<Id>) -> &str {
        id.and_then(|id| self.state.projects.iter().find(|p| p.id == id))
            .map_or("No project", |p| p.name.as_str())
    }

    fn hash_palette_state(&self, h: &mut FastHash) {
        h.usize(self.checkout_branches.len());
        let mut branch_acc = 0u64;
        for (path, branch) in &self.checkout_branches {
            let mut eh = FastHash::new();
            eh.bytes(path.as_os_str().as_encoded_bytes());
            eh.str(branch);
            branch_acc = branch_acc.wrapping_add(eh.0);
        }
        h.u64(branch_acc);

        h.usize(self.state.projects.len());
        for p in &self.state.projects {
            h.u128(p.id.as_u128());
            h.str(&p.name);
            h.bytes(p.path.as_os_str().as_encoded_bytes());
            h.i64(p.updated);
            if let Some(repo) = &p.repository {
                h.u8(1);
                h.str(&repo.key);
                h.str(&repo.label);
                h.str(&repo.relative_path);
            } else {
                h.u8(0);
            }
        }

        h.usize(self.state.threads.len());
        for t in &self.state.threads {
            h.u128(t.id.as_u128());
            h.u64(t.revision);
            h.i64(t.updated);
            h.u8(t.section as u8);
            h.u8(t.snoozed_from.map_or(255, |s| s as u8));
            h.u8(u8::from(t.unsent)
                | (u8::from(t.side_chat) << 1)
                | (u8::from(t.running) << 2)
                | (u8::from(t.never_settle) << 3)
                | (u8::from(t.has_checkout_selection()) << 4)
                | (match t.has_completed_run {
                    None => 0,
                    Some(false) => 1 << 5,
                    Some(true) => 2 << 5,
                }));
            if let Some(proj) = t.project {
                h.u128(proj.as_u128());
            } else {
                h.u64(0);
            }
            h.str(&t.title);
            h.bytes(t.cwd.as_os_str().as_encoded_bytes());
            h.usize(t.labels.len());
            for label in &t.labels {
                h.str(label);
            }
            h.usize(t.linked_pulls.len());
            for link in &t.linked_pulls {
                h.u64(link.number);
                h.str(&link.title);
                h.str(&link.head_ref_name);
            }
            h.i64(self.thread_search.usage.recent_use(t));
        }
    }
    fn palette_fingerprint(&self, cx: &App) -> u64 {
        let mut h = FastHash::new();
        if let Some(id) = self.selected {
            h.u8(1);
            h.u128(id.as_u128());
            h.bool(self.questions.contains_key(&id));
        } else {
            h.u8(0);
        }
        h.bool(self.client.remote);
        h.bool(self.state.scratch_workspace_root.is_some());
        h.bool(self.state.options.light);
        h.bool(self.state.options.sort_projects_by_name);
        h.bool(self.state.options.workflows_enabled());
        h.u64(self.palette_search.generation());
        h.usize(self.state.links.len());

        h.usize(self.state.options.preferences.len());
        for (k, v) in &self.state.options.preferences {
            h.str(k);
            h.str(v);
        }

        for cmd in [
            "chat.newLocal",
            "chat.newWithoutProject",
            "chat.find",
            "files.open",
            "files.search",
            "theme.choose",
            "appearance.choose",
            "theme.editor",
            "usage.open",
            "workspace.focusNextAlternate",
            "workspace.focusPreviousAlternate",
            "sidebar.toggle",
            "terminal.toggle",
            "thread.settle",
            "thread.regenerateTitle",
            "thread.popout",
            "thread.pin",
            "view.zoomIn",
            "view.zoomOut",
            "view.resetZoom",
        ] {
            h.str(self.binding(cmd));
        }
        for key in [
            "workspace.focusNextAlternate",
            "workspace.focusPreviousAlternate",
        ] {
            let ext = shortcuts::external_command(key);
            let has_ext = self.primary_rule(ext).is_some()
                || self.state.options.keybindings.contains_key(ext);
            h.bool(has_ext);
            if has_ext {
                h.str(self.binding(ext));
            }
        }

        h.usize(self.recovery.len());
        for data in &self.recovery {
            h.str(data);
        }

        h.str(self.composer.read(cx).value().as_ref());
        if let Some(gh) = &self.status.github {
            h.u8(1);
            h.str(gh);
        } else {
            h.u8(0);
        }
        h.str(&self.selection.provider);
        h.str(&self.selection.model);
        h.str(&self.selection.effort);
        h.str(self.selection.permission.label());
        h.u8(u8::from(self.selection.plan)
            | (u8::from(self.selection.fast) << 1)
            | (u8::from(self.selection.ultrafast) << 2)
            | (u8::from(self.selection.ultracode) << 3));
        h.usize(self.selection.model_options.len());

        h.usize(self.state.providers.len());
        for p in &self.state.providers {
            h.str(&p.name);
            if let Some(d) = &p.driver {
                h.str(d);
            }
            h.bool(p.installed);
            h.bool(p.ready);
            h.usize(p.models.len());
        }

        if let Some(target) = self.active_reference() {
            h.u8(1);
            h.str(target.title);
            h.str(&target.description);
        } else {
            h.u8(0);
        }

        h.usize(self.custom_snooze.preset_times.len());
        for (label, time, wake) in &self.custom_snooze.preset_times {
            h.str(label);
            h.str(time);
            h.i64(wake.unwrap_or(i64::MIN));
        }

        h.u64(self.device_sidebar.revision());
        let hosts = self.other_hosts(cx);
        h.usize(hosts.len());
        for (id, owner) in hosts {
            h.u64(id.as_u64());
            h.str(owner.machine_glyph());
            h.str(&owner.desktop_host_name(cx));
            owner.hash_palette_state(&mut h);
        }
        self.hash_palette_state(&mut h);
        h.0
    }

    pub(super) fn items(&self, cx: &App) -> Vec<Item> {
        match self.menu {
            Some(menu @ (Menu::AddProject | Menu::ProjectHosts | Menu::PaletteThread(..))) => {
                self.submenu_results(menu, cx).1
            }
            Some(menu) => self.items_for(menu, cx),
            None => Vec::new(),
        }
    }
    pub(super) fn items_for(&self, menu: Menu, cx: &App) -> Vec<Item> {
        // Search results have no inline title editor. Keep Rename visible
        // in the same position without focusing a row behind the search.
        let search_menu = self.menu == Some(menu)
            && matches!(menu, Menu::Thread(_) | Menu::HostThread(..))
            && self.thread_search.active(cx);
        if self.menu.is_some_and(|root| {
            self.thread_selection.is_bulk_menu(root)
                && (root == menu || matches!(menu, Menu::Snooze(_) | Menu::SelectionGroups))
        }) {
            return self.build_items_for(menu, String::new(), cx);
        }
        let context = match (self.menu, menu) {
            (_, Menu::HostThread(host, id)) => Some((host, Menu::Thread(id))),
            (
                Some(Menu::HostThread(host, target)),
                Menu::Organize(id) | Menu::CopyThread(id) | Menu::Snooze(id),
            ) if target == id => Some((host, menu)),
            (Some(Menu::Snooze(id)), Menu::Snooze(target)) if target == id => {
                self.custom_snooze.host.map(|host| (host, menu))
            }
            _ => None,
        };
        if let Some((host, source)) = context {
            let Some(view) = self.other_host(host, cx) else {
                return vec![];
            };
            let owner = view.read(cx);
            let mut entries = owner.build_items_for(source, String::new(), cx);
            for item in &mut entries {
                if !owner.thread_action_enabled(&item.action)
                    || search_menu && matches!(item.action, Act::Rename(..))
                {
                    item.action = Act::Unavailable;
                } else if !matches!(
                    item.action,
                    Act::Copy(_)
                        | Act::Menu(Menu::CopyThread(_) | Menu::Snooze(_) | Menu::Organize(_))
                ) {
                    item.action =
                        std::mem::replace(&mut item.action, Act::Unavailable).on_host(Some(host));
                }
            }
            return entries;
        }
        if menu == Menu::Palette {
            let raw_query = self.query.read(cx).value();
            let link = raw_query.trim();
            if prompt_links::recognizes(link) && composer::thread::link_id(link).is_none() {
                return vec![Item {
                    icon: "link",
                    title: "Open prompt link".into(),
                    hint: "Review before sending".into(),
                    action: Act::OpenLink(link.to_owned()),
                }];
            }
            let bucket = now() / 15;
            let fingerprint = self.palette_fingerprint(cx);
            if let Some(hit) = PALETTE_CACHE.with(|cache| {
                let borrow = cache.borrow();
                let entry = borrow.as_ref()?;
                (entry.host_id == self.host_id
                    && entry.query == raw_query
                    && entry.bucket == bucket
                    && entry.fingerprint == fingerprint)
                    .then(|| entry.items.clone())
            }) {
                return hit;
            }
            let result = self.build_items_for(menu, raw_query.to_lowercase(), cx);
            PALETTE_CACHE.with(|cache| {
                *cache.borrow_mut() = Some(PaletteCache {
                    host_id: self.host_id,
                    query: raw_query,
                    bucket,
                    fingerprint,
                    items: result.clone(),
                });
            });
            return result;
        }
        // Context menus are also the source of the palette's thread commands.
        // Filter the resulting palette rows, never their source menu.
        let query = match menu {
            Menu::Thread(_)
            | Menu::Folder(_)
            | Menu::Title(_)
            | Menu::Header(_)
            | Menu::CopyThread(_)
            | Menu::Snooze(_)
            | Menu::AutoSettle(_)
            | Menu::Organize(_)
            | Menu::ThreadGroups(_)
            | Menu::SelectionGroups => String::new(),
            _ => self.query.read(cx).value().to_lowercase(),
        };
        let mut items = self.build_items_for(menu, query, cx);
        if search_menu {
            for item in &mut items {
                if matches!(item.action, Act::Rename(..)) {
                    item.action = Act::Unavailable;
                }
            }
        }
        items
    }
    fn build_items_for(&self, menu: Menu, query: String, cx: &App) -> Vec<Item> {
        use Menu as M;
        const APPEARANCE_MODES: [(&str, &str); 3] =
            [("monitor", "System"), ("sun", "Light"), ("moon", "Dark")];
        let trimmed_query = query.trim_start_matches('>').trim();
        let trimmed_has_space = trimmed_query.contains(' ');
        let mut items = Vec::new();
        let mut candidates = Vec::new();
        let mut add = |icon: &'static str, title: &str, hint: &str, action: Act| {
            let aliases = match action {
                Act::Menu(M::Field(Field::Create)) if menu == M::AddProject => {
                    "new project create empty repository git init"
                }
                Act::Menu(M::Field(Field::Create)) => {
                    "new project create project empty repository repo git init"
                }
                Act::Menu(M::NewThread) => "new thread project pick choose select",
                Act::ToggleBoringSidebar => {
                    "toggle boring sidebar group by project project folders"
                }
                Act::New(_) if icon == "square-pen" => "new thread chat create draft",
                Act::New(None) => "new thread no project without project none chat",
                Act::Menu(M::Field(Field::Project)) if menu == M::AddProject => {
                    "local folder directory browse"
                }
                Act::Menu(M::Field(Field::Clone(_))) if menu == M::AddProject => {
                    "clone remote repository repo git"
                }
                Act::Settings("Source control & issues") if menu == M::AddProject => {
                    "clone remote repository repo git github setup required"
                }
                Act::Menu(M::AddProject) => {
                    "folder directory browse clone remote repository repo git github cursor origin gitlab gitcafe tanstack source forgejo gitea bitbucket azure devops url environment"
                }
                Act::Menu(M::Mcp) => {
                    "connector another app poke claude chatgpt grok muse instinct openclaw hermes"
                }
                Act::Menu(M::Files) => "open file file picker find file quick open",
                Act::Menu(M::Themes) => "appearance colors palette",
                Act::CopyReference if title == "Copy PR link" => "copy pull request link reference",
                Act::CopyReference => "copy thread thread id reference",
                Act::Menu(M::Field(Field::LinkPull(_))) => "link pull request pr attach stack",
                Act::Panel(Panel::Linked) => "pull requests issues linked stack prs",
                Act::Panel(Panel::Agents) => "agents delegated children lineage",
                Act::Request(Request::Edit(_, Edit::ClearSession)) => {
                    "restart reset reload agent session skills plugins mcp"
                }
                Act::Menu(M::Appearance) => "light dark system mode toggle",
                Act::Settings("Create theme") => "appearance colors palette customize",
                Act::Appearance(_) => "mode",
                Act::Menu(M::Contents) => {
                    "search project find in files grep content search text search"
                }
                Act::Inbox(false) => "bugs tracker github triage",
                Act::Inbox(true) => {
                    "pr prs merge requests mr mrs github cursor origin gitlab gitcafe tanstack source forgejo bitbucket azure devops review branch"
                }
                Act::Workflows => "workflows workflow runs automation definitions schedule",
                Act::CopyPromptLink(_) if title.ends_with("and model") => {
                    "copy share prompt link repository model"
                }
                Act::CopyPromptLink(_) => "copy share prompt link",
                Act::ProjectSettings(_) => {
                    "project settings name icon scripts model workspace grouping checkout remove g3.json"
                }
                Act::UiScale(_) => "scale scaling interface scale zoom ui scale",
                _ => "",
            };
            if matches!(menu, M::Palette | M::AddProject | M::ProjectHosts)
                && !query.trim().is_empty()
            {
                candidates.push((
                    Item {
                        icon,
                        title: title.into(),
                        hint: hint.into(),
                        action,
                    },
                    aliases,
                ));
                return;
            }
            if trimmed_query.is_empty()
                || matches!(
                    menu,
                    M::Field(_)
                        | M::Group(_)
                        | M::Attachments
                        | M::DraftWorkspace
                        | M::DraftHost
                        | M::ConfirmRewind(..)
                        | M::ConfirmOrganize(..)
                        | M::ConfirmHost(..)
                        | M::ConfirmTerminal(_)
                        | M::ConfirmQuit { .. }
                        | M::ConfirmInstallUpdate
                        | M::ConfirmReload(_)
                        | M::ConfirmDelete(_)
                        | M::ConfirmSelection(_)
                        | M::ConfirmPush
                        | M::ConfirmScript(_)
                )
                || matches!(action, Act::FindPage(_) | Act::Setting(..))
                || matches!(&action, Act::Choose(sel) if contains_case_insensitive(&sel.model, &query))
                || if trimmed_has_space {
                    format!("{title} {hint} {aliases}")
                        .to_lowercase()
                        .contains(trimmed_query)
                } else {
                    contains_case_insensitive(title, trimmed_query)
                        || contains_case_insensitive(hint, trimmed_query)
                        || contains_case_insensitive(aliases, trimmed_query)
                }
            {
                items.push(Item {
                    icon,
                    title: title.into(),
                    hint: hint.into(),
                    action,
                });
            }
        };
        match menu {
            M::Mcp | M::DeviceSetup => {}
            M::Attachments => {
                if !self.client.remote || self.can_upload_files() {
                    add("file", "Files…", "", Act::Browse(false));
                }
                if self.client.remote {
                    add(
                        "server",
                        "File on server…",
                        "",
                        Act::Menu(M::Field(Field::Attach)),
                    );
                    add("folder", "Folder on server…", "", Act::BrowseFolder);
                } else {
                    add("folder", "Folder…", "", Act::BrowseFolder);
                }
            }
            M::FindHere if self.panel == Some(Panel::Diff) => {
                const PAGE: usize = 100;
                if self.find_offset > 0 {
                    add(
                        "chevron-left",
                        "Previous matches",
                        "",
                        Act::FindPage(self.find_offset.saturating_sub(PAGE)),
                    );
                }
                let mut results = self
                    .diff
                    .lines()
                    .enumerate()
                    .filter(|(_, line)| !line.is_empty() && line.to_lowercase().contains(&query))
                    .skip(self.find_offset);
                for (index, line) in results.by_ref().take(PAGE) {
                    add(
                        "file-diff",
                        line,
                        &format!("Line {}", index + 1),
                        Act::RevealLine(index),
                    );
                }
                if results.next().is_some() {
                    add(
                        "chevron-right",
                        "More matches",
                        "",
                        Act::FindPage(self.find_offset + PAGE),
                    );
                }
            }
            M::FindHere => {}
            M::FilterProjects => return self.project_scope_items(&query, cx),
            M::Themes => {
                for &theme in settings::THEMES {
                    add(
                        "palette",
                        theme,
                        if theme == self.preference("theme-name", "G3 Code") {
                            "Current"
                        } else {
                            ""
                        },
                        Act::Theme(theme),
                    );
                }
            }
            M::Appearance => {
                let chosen = self.appearance_mode();
                for (icon, name) in APPEARANCE_MODES {
                    add(
                        icon,
                        name,
                        if name == chosen { "Current" } else { "" },
                        Act::Appearance(name),
                    );
                }
            }
            M::ProjectHosts => {
                for host in self.project_hosts(false, cx) {
                    add(
                        host.machine_glyph(),
                        &host.desktop_host_name(cx),
                        &host.project_host_detail(),
                        Act::HostAdd(host.host_id),
                    );
                }
                if !candidates.is_empty() {
                    return ProjectSources::filter(candidates, &query);
                }
            }
            M::AddProject => {
                let can_create = self.can_create_projects();
                if can_create {
                    add(
                        "folder-git-2",
                        "New project",
                        "Start a new Git repository from a name",
                        Act::Menu(M::Field(Field::Create)),
                    );
                }
                add(
                    "folder-plus",
                    "Local folder",
                    &if self.other_hosts(cx).is_empty() && !self.client.remote {
                        "Browse a folder on disk".into()
                    } else {
                        format!("Browse folders on {}", self.desktop_host_name(cx))
                    },
                    if self.can_open_projects() {
                        Act::Menu(M::Field(Field::Project))
                    } else {
                        Act::Unavailable
                    },
                );
                if can_create {
                    add(
                        "link",
                        "Git URL",
                        "Clone from a remote URL",
                        Act::Menu(M::Field(Field::Clone(false))),
                    );
                    if self.offer_github() {
                        add(
                            "github",
                            "GitHub repository",
                            "Clone GitHub owner/repo",
                            if self.project_sources.github_available() {
                                Act::Menu(M::Field(Field::Clone(true)))
                            } else {
                                Act::Settings("Source control & issues")
                            },
                        );
                    }
                }
                if !candidates.is_empty() {
                    return ProjectSources::filter(candidates, &query);
                }
            }
            M::Projects | M::NewThread => return self.project_picker_items(menu, &query, cx),
            M::Pull(id, key) => {
                if let Some(pull) = self
                    .current()
                    .filter(|t| t.id == id)
                    .and_then(|t| t.linked_pulls.iter().find(|p| p.key == key))
                {
                    add("link", "Copy link", "", Act::Copy(pull.url.clone()));
                    add(
                        "arrow-up-right",
                        "Open",
                        "",
                        Act::OpenPull(pull.url.clone()),
                    );
                    add(
                        "unlink-2",
                        "Unlink from thread",
                        "",
                        Act::Request(Request::Edit(id, Edit::UnlinkPull(pull.url.clone()))),
                    );
                }
            }
            M::Palette => {
                let current = self.current();
                for (i, data) in self.recovery.iter().enumerate() {
                    add(
                        "copy",
                        &format!("Copy unsaved work {}", i + 1),
                        "Recovery",
                        Act::Copy(data.clone()),
                    );
                }
                if let Some(t) = current {
                    add(
                        "square-pen",
                        &format!("New thread in {}", self.project_name_str(t.project)),
                        &shortcuts::label(self.binding("chat.newLocal")),
                        Act::New(t.project),
                    );
                }
                if self.selected.is_some() || !self.state.projects.is_empty() {
                    add(
                        "square-pen",
                        "New thread in...",
                        "›",
                        Act::Menu(M::NewThread),
                    );
                }
                if self.state.scratch_workspace_root.is_some() {
                    add(
                        "message-square-dashed",
                        "New thread without a project",
                        &shortcuts::label(self.binding("chat.newWithoutProject")),
                        Act::New(None),
                    );
                }
                add(
                    "bug",
                    "Triage an issue",
                    "An agent investigates a G3 Code problem and helps file an issue",
                    Act::Triage,
                );
                if current.is_some_and(|t| !t.unsent) {
                    add(
                        "text-search",
                        "Find in current thread",
                        &shortcuts::label(self.binding("chat.find")),
                        Act::Menu(Menu::FindHere),
                    );
                }
                if let Some(t) = current
                    && let Some(prompt) = prompt_links::shareable(&self.prompt_chip_labels(
                        t,
                        self.attachments.get(&t.id).unwrap_or(&t.draft_files),
                        &self.composer.read(cx).value(),
                    ))
                {
                    add(
                        "link",
                        "Copy prompt link",
                        "",
                        Act::CopyPromptLink(chat::prompt_url(prompt, None, None)),
                    );
                    if let Some(repo) = self
                        .state
                        .projects
                        .iter()
                        .find(|p| Some(p.id) == t.project)
                        .and_then(|p| p.repository.as_ref())
                        .and_then(ProjectRepository::prompt_link_target)
                        .or_else(|| self.status.github.clone())
                    {
                        let selection = (self.has_composer_model(t, &self.selection)
                            || self.retained_unavailable_model(t))
                        .then(|| {
                            let driver = prompt_links::driver_name(
                                self.driver_for(&self.selection.provider),
                            );
                            (driver, self.selection.model.as_str())
                        });
                        add(
                            "link",
                            "Copy prompt link with repo and model",
                            "",
                            Act::CopyPromptLink(chat::prompt_url(prompt, Some(&repo), selection)),
                        );
                    }
                }
                if let Some(target) = self.active_reference() {
                    add(
                        "link",
                        target.title,
                        &target.description,
                        Act::CopyReference,
                    );
                }
                if let Some(t) = current.filter(|t| !t.unsent) {
                    add(
                        "link-2",
                        "Link pull request to thread",
                        "",
                        Act::Menu(M::Field(Field::LinkPull(t.id))),
                    );
                    add("link-2", "Show linked items", "", Act::Panel(Panel::Linked));
                    add("bot", "Show subagents", "", Act::Panel(Panel::Agents));
                    add(
                        "rotate-ccw",
                        "Restart agent session",
                        "",
                        Act::Request(Request::Edit(t.id, Edit::ClearSession)),
                    );
                    self.add_thread_commands(t.id, &query, cx, &mut add);
                }
                add(
                    "file-search",
                    "Go to file",
                    &shortcuts::label(self.binding("files.open")),
                    Act::Menu(M::Files),
                );
                add(
                    "text-search",
                    "Search project contents",
                    &shortcuts::label(self.binding("files.search")),
                    Act::Menu(M::Contents),
                );
                if !self.project_hosts(true, cx).is_empty() {
                    add(
                        "folder-git-2",
                        "New project",
                        "",
                        Act::Menu(M::Field(Field::Create)),
                    );
                }
                if self.can_add_project_anywhere(cx) {
                    add("folder-plus", "Add project", "", Act::Menu(M::AddProject));
                }
                add(
                    "palette",
                    "Change theme",
                    &shortcuts::label(self.binding("theme.choose")),
                    Act::Menu(M::Themes),
                );
                add(
                    "monitor",
                    "Change appearance",
                    &shortcuts::label(self.binding("appearance.choose")),
                    Act::Menu(M::Appearance),
                );
                add(
                    "palette",
                    "Toggle theme editor",
                    &shortcuts::label(self.binding("theme.editor")),
                    Act::Settings("Create theme"),
                );
                add(
                    PULL_REQUEST_ICON,
                    "Open pull requests",
                    "",
                    Act::Inbox(true),
                );
                add("circle-dot", "Open issues", "", Act::Inbox(false));
                add(
                    "plug",
                    "Use G3 Code in another app (MCP)",
                    "",
                    Act::Menu(M::Mcp),
                );
                add(
                    "chart-no-axes-column",
                    "Open usage",
                    &shortcuts::label(self.binding("usage.open")),
                    Act::Settings("Usage"),
                );
                for (forward, key, name) in [
                    (
                        true,
                        "workspace.focusNextAlternate",
                        "Focus Next Workspace Area",
                    ),
                    (
                        false,
                        "workspace.focusPreviousAlternate",
                        "Focus Previous Workspace Area",
                    ),
                ] {
                    // The palette shows the Ctrl+F6 variant unless the user
                    // supplied their own shortcut for this command.
                    let command = shortcuts::external_command(key);
                    let binding = if self.primary_rule(command).is_some()
                        || self.state.options.keybindings.contains_key(command)
                    {
                        self.binding(command)
                    } else {
                        self.binding(key)
                    };
                    add(
                        "monitor",
                        name,
                        &shortcuts::label(binding),
                        Act::FocusArea(forward),
                    );
                }
                add("settings", "Open settings", "", Act::Settings("General"));
                add("refresh-cw", "Check for updates", "", Act::CheckUpdates);
                if let Some(project) = current.and_then(|t| t.project) {
                    let project_name = self.project_name_str(Some(project));
                    if query.contains("rename") {
                        add(
                            "pencil",
                            "Rename project",
                            project_name,
                            Act::Menu(M::Field(Field::ProjectName(project))),
                        );
                    }
                    let pinned = self.project_pinned(project);
                    add(
                        if pinned { "pin-off" } else { "pin" },
                        if pinned {
                            "Unpin project"
                        } else {
                            "Pin project"
                        },
                        project_name,
                        Act::PinProject(project),
                    );
                }
                if let Some(project) = current.map(|t| t.project).or_else(|| {
                    self.active_projects()
                        .first()
                        .map(|project| Some(project.id))
                }) {
                    add(
                        "folder",
                        "Project settings",
                        self.project_name_str(project),
                        Act::ProjectSettings(project),
                    );
                }
                // The initial palette contains the root commands and twelve
                // recently used conversations. Other actions remain searchable.
                if query.is_empty() {
                    let mut recent = Vec::new();
                    for owner in self.search_hosts(cx) {
                        let here = owner.host_id == self.host_id;
                        for t in &owner.state.threads {
                            if !t.unsent
                                && !t.side_chat
                                && t.section != Section::Archived
                                && !(here && self.selected == Some(t.id))
                            {
                                recent.push((
                                    std::cmp::Reverse(owner.thread_search.usage.recent_use(t)),
                                    owner,
                                    t,
                                ));
                            }
                        }
                    }
                    recent.sort_by_key(|(key, _, _)| *key);
                    for (_, owner, t) in recent.into_iter().take(12) {
                        add(
                            "message-square",
                            &t.title,
                            owner.project_name_str(t.project),
                            if owner.host_id == self.host_id {
                                Act::Open(t.id)
                            } else {
                                Act::HostThread(owner.host_id, t.id)
                            },
                        );
                    }
                    return items;
                }
                // Keep import available for JSONL files without a history directory.
                if query.starts_with('>') || trimmed_query.starts_with("open ") {
                    for (id, host) in self.other_hosts(cx) {
                        add(
                            host.machine_glyph(),
                            &format!("Open {}", host.desktop_host_name(cx)),
                            "Environments",
                            Act::HostOpen(id),
                        );
                    }
                }
                add(
                    "import",
                    "Import conversation…",
                    "JSONL",
                    Act::Menu(M::Field(Field::Import)),
                );
                // Direct commands remain reachable without crowding searches
                // for a setting or a thread with duplicated control names.
                if query.starts_with('>')
                    || query.contains("zoom")
                    || query.contains("scale")
                    || query.contains("scaling")
                {
                    add(
                        "zoom-in",
                        "Zoom in",
                        &shortcuts::label(self.binding("view.zoomIn")),
                        Act::UiScale(1),
                    );
                    add(
                        "zoom-out",
                        "Zoom out",
                        &shortcuts::label(self.binding("view.zoomOut")),
                        Act::UiScale(-1),
                    );
                    add(
                        "rotate-ccw",
                        "Reset zoom",
                        &shortcuts::label(self.binding("view.resetZoom")),
                        Act::UiScale(0),
                    );
                }
                if query.starts_with('>') || query.contains("text size") {
                    add("zoom-in", "Increase chat text size", "", Act::TextSize(1));
                    add("zoom-out", "Decrease chat text size", "", Act::TextSize(-1));
                }
                add(
                    "panel-left",
                    "Toggle sidebar",
                    &shortcuts::label(self.binding("sidebar.toggle")),
                    Act::Sidebar,
                );
                add(
                    "folder",
                    if self.state.options.group_by_project {
                        "Turn off boring sidebar"
                    } else {
                        "Turn on boring sidebar"
                    },
                    "",
                    Act::ToggleBoringSidebar,
                );
                if current.is_some() {
                    add(
                        "terminal",
                        "Toggle terminal",
                        &shortcuts::label(self.binding("terminal.toggle")),
                        Act::Terminal,
                    );
                }
                if let Some(t) = current {
                    if query.starts_with('>')
                        || query.contains("labels")
                        || query.starts_with("edit lab")
                    {
                        add(
                            "tags",
                            "Edit labels",
                            "",
                            Act::Menu(M::Field(Field::Labels(t.id))),
                        );
                    }
                    if query.starts_with('>') || query.contains("attach") {
                        add(
                            "paperclip",
                            "Attach file by path",
                            "",
                            Act::Menu(M::Field(Field::Attach)),
                        );
                    }
                    if query.starts_with('>')
                        || query.contains("script")
                        || query.contains("actions")
                    {
                        add("list-checks", "Project actions", "", Act::Menu(M::Scripts));
                    }
                    if query.starts_with('>') || query.contains("schedul") {
                        add(
                            "calendar-clock",
                            "Schedule current draft…",
                            "",
                            Act::Menu(M::Field(Field::Schedule)),
                        );
                    }
                }
                if self.state.options.workflows_enabled()
                    && !matches!(query.as_str(), "workflow" | "workflows")
                {
                    add("workflow", "Open workflows", "", Act::Workflows);
                }
                if query.starts_with('>') {
                    return self.palette_items(candidates, &query, cx);
                }
                if !query.is_empty() {
                    let chosen = self.appearance_mode();
                    for (icon, name) in APPEARANCE_MODES {
                        add(
                            icon,
                            &format!("Change appearance: {name}"),
                            if name == chosen { "Current" } else { "" },
                            Act::Appearance(name),
                        );
                    }
                    for theme in settings::THEMES
                        .iter()
                        .copied()
                        .filter(|name| format!("theme {name}").to_lowercase().contains(&query))
                        .take(3)
                    {
                        add(
                            "palette",
                            &format!("Change theme: {theme}"),
                            if theme == self.preference("theme-name", "G3 Code") {
                                "Current"
                            } else {
                                ""
                            },
                            Act::Theme(theme),
                        );
                    }
                    if self.state.options.workflows_enabled()
                        && matches!(query.as_str(), "workflow" | "workflows")
                    {
                        add("workflow", "Open workflows", "", Act::Workflows);
                    }
                }
                if !query.trim().is_empty() {
                    return self.palette_items(candidates, &query, cx);
                }
            }
            M::Field(field) => {
                let name = match field {
                    Field::Import => "Import conversation into current workspace",
                    Field::Compare => "Compare branch",
                    Field::CommitDiff => "Show commit",
                    Field::ProjectName(_) => "Rename project",
                    Field::Promote(..) => "Turn into project",
                    Field::Wake(_) => "Snooze until",
                    Field::Schedule => "Schedule the current draft",
                    Field::Project => "Add project",
                    Field::Create => "New project",
                    Field::Clone(_) => "Clone repository",
                    Field::Model => "Use model",
                    Field::Ask(..) => "Reply",
                    Field::Comment(_) => "Add comment to draft",

                    Field::Worktree => "Create worktree",
                    Field::Commit => "Commit staged changes",
                    Field::CommitChanges => "Commit changes",
                    Field::Labels(_) => "Save labels",
                    Field::Attach => "Attach file",
                    Field::AttachFolder => "Attach folder",
                    Field::Pr => "Create pull request",
                    Field::LinkPull(_) => "Link pull request",
                };
                if field == Field::Create {
                    let value = self.query.read(cx).value();
                    let title = value.trim();
                    let root = self
                        .project_sources
                        .root
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "server projects".into());
                    let slug = new_project_folder(title);
                    let hosts = self.project_hosts(true, cx);
                    let mut desc = if title.is_empty() {
                        format!("Goes in {root}")
                    } else {
                        format!("Creates {root}/{slug}")
                    };
                    if self.client.remote || !self.other_hosts(cx).is_empty() {
                        desc = format!("{} · {desc}", self.desktop_host_name(cx));
                    }
                    add(
                        "folder-git-2",
                        if title.is_empty() { name } else { title },
                        &desc,
                        Act::Submit,
                    );
                    if hosts.len() > 1 {
                        for host in hosts {
                            add(
                                host.machine_glyph(),
                                &host.desktop_host_name(cx),
                                &host.project_host_detail(),
                                Act::HostAdd(host.host_id),
                            );
                        }
                    }
                    if self.offer_github() && self.project_sources.github_available() {
                        let target = match (&self.project_sources.github, title.is_empty()) {
                            (Some(owner), true) => owner.clone(),
                            (Some(owner), false) => format!("{owner}/{slug}"),
                            (None, true) => "Your GitHub account".into(),
                            (None, false) => slug,
                        };
                        add(
                            "github",
                            "Create private repository on GitHub",
                            &target,
                            Act::TogglePublish,
                        );
                    }
                    add(
                        "folder-plus",
                        "Add existing project",
                        "Open a folder or clone a repository",
                        Act::Menu(M::AddProject),
                    );
                } else {
                    add("check", name, "Enter", Act::Submit);
                }
                if matches!(field, Field::Comment(_))
                    && let Some(line) = &self.review_line
                {
                    add("message-square", &line.replace('\n', "  "), "", Act::Submit);
                }
            }
            M::Header(id) if self.current().is_some_and(|t| t.id == id && t.unsent) => {
                add(
                    "settings",
                    "Project settings",
                    "",
                    Act::ProjectSettings(self.current().map(|t| t.project.unwrap_or_default())),
                );
            }
            M::Group(m) => self.group_menu_items(m, cx, &mut add),
            M::Folder(folder) => self.folder_menu_items(folder, cx, &mut add),
            M::SelectionGroups => self.selection_groups(cx, &mut add),
            M::ThreadGroups(id) => {
                if let Some(t) = self
                    .state
                    .threads
                    .iter()
                    .find(|t| t.id == id && t.can_group())
                {
                    for group in self.available_thread_groups(t, cx) {
                        add(
                            "list-tree",
                            &group.name,
                            "",
                            GroupAction::Join(vec![(None, id)], group.clone()).into(),
                        );
                    }
                    add(
                        "plus",
                        "New group…",
                        "",
                        GroupAction::Choose(vec![(None, id)]).into(),
                    );
                }
            }
            M::Organize(id) => {
                if let Some(t) = self.state.threads.iter().find(|t| t.id == id && !t.unsent) {
                    self.thread_group_items(t, false, cx, &mut add);
                    self.thread_project_items(t, &mut add);
                }
            }
            M::Thread(id) | M::HostThread(_, id)
                if self.is_foreground(cx) && self.thread_selection.is_bulk_menu(menu) =>
            {
                self.selection_menu(id, cx, &mut add);
            }
            M::HostThread(..) => return vec![],
            M::Thread(id) | M::Title(id) | M::Header(id) => {
                let header = matches!(menu, M::Title(_) | M::Header(_));
                if let Some(t) = self.state.threads.iter().find(|t| t.id == id) {
                    let organize =
                        |section| Act::Request(Request::Edit(id, Edit::Organize(section, None)));
                    let shortcut = |command| {
                        if self.selected != Some(id) || !self.is_foreground(cx) {
                            String::new()
                        } else {
                            settings::shortcut_label(self.binding(command))
                        }
                    };
                    let detached = self.popouts.contains(id)
                        || self
                            .popout
                            .as_ref()
                            .is_some_and(|origin| origin.thread == id);
                    let can_detach =
                        self.can_pop_out() && !t.side_chat && t.section != Section::Archived;
                    let transfer = self.links_on()
                        && !self.state.environment_id.is_nil()
                        && !t.unsent
                        && t.can_group()
                        && !t.conversation_locked()
                        && !detached;
                    if header {
                        if detached {
                            add(
                                "square-arrow-down-left",
                                "Return to main window",
                                &shortcut("thread.popout"),
                                Act::BringBack(id),
                            );
                        }
                        add("text-search", "Find in thread", "", Act::Menu(M::FindHere));
                        if !t.unsent && !detached && can_detach {
                            add(
                                "square-arrow-out-up-right",
                                "Pop out into window",
                                &shortcut("thread.popout"),
                                Act::PopOut(id),
                            );
                        }
                        if transfer {
                            add(
                                "monitor-up",
                                "Continue on another machine…",
                                "",
                                Act::Menu(M::Transfer(id)),
                            );
                        }
                    }
                    if !t.unsent {
                        if header
                            && t.has_checkout_selection()
                            && let Some(project) = t.project
                            && let Some(branch) =
                                self.checkout_branches.get(&t.cwd).filter(|b| !b.is_empty())
                        {
                            add(
                                "message-square-plus",
                                &format!("New thread on {branch}"),
                                "",
                                Act::NewOnCheckout(project, id),
                            );
                        }
                        let pinned = t.underlying_section() == Section::Pinned;
                        add(
                            if pinned { "pin-off" } else { "pin" },
                            match (pinned, header) {
                                (true, true) => "Unpin thread",
                                (true, false) => "Unpin",
                                (false, true) => "Pin thread",
                                (false, false) => "Pin",
                            },
                            &shortcut("thread.pin"),
                            if pinned && self.pref_on("confirm-unpin", false) {
                                Act::Menu(M::ConfirmOrganize(id, Section::Active))
                            } else if pinned {
                                Act::Request(Request::Edit(id, Edit::Unpin))
                            } else {
                                organize(Section::Pinned)
                            },
                        );
                        let settled = t.section == Section::Settled;
                        if header {
                            add(
                                "circle-check",
                                if settled {
                                    "Un-settle thread"
                                } else {
                                    "Settle thread"
                                },
                                &shortcut("thread.settle"),
                                Act::Settle(id, !settled),
                            );
                        }
                        if t.section == Section::Snoozed {
                            add(
                                "alarm-clock-off",
                                if header { "Wake thread" } else { "Wake" },
                                "",
                                organize(Section::Active),
                            );
                        } else {
                            add("clock", "Snooze", "›", Act::Menu(M::Snooze(id)));
                        }
                        if header {
                            self.thread_group_items(t, true, cx, &mut add);
                        } else {
                            add(
                                "check",
                                if settled { "Un-settle" } else { "Settle" },
                                &shortcut("thread.settle"),
                                Act::Settle(id, !settled),
                            );
                            if t.can_mark_read() {
                                if self.is_unread(id) {
                                    add("check", "Mark read", "", Act::SetUnread(id, false));
                                } else {
                                    add("circle", "Mark unread", "", Act::SetUnread(id, true));
                                }
                            }
                        }
                        if !t.conversation_locked() {
                            add(
                                "pencil",
                                if header { "Rename thread" } else { "Rename…" },
                                "",
                                Act::Rename(id, header),
                            );
                            add(
                                "refresh-cw",
                                "Regenerate title",
                                &shortcut("thread.regenerateTitle"),
                                Act::Request(Request::Edit(id, Edit::RegenerateTitle)),
                            );
                        }
                        if header && t.can_mark_read() {
                            add("mail-open", "Mark unread", "", Act::SetUnread(id, true));
                        }
                        if header && !t.has_live_provider() && !t.conversation_locked() {
                            add("git-fork", "Fork thread", "", Act::Fork(id, None));
                        }
                        if !header
                            && ((self.groups_enabled() && t.can_group())
                                || self.state.can_promote_thread(t))
                        {
                            add("list-tree", "Organize", "›", Act::Menu(M::Organize(id)));
                        } else {
                            self.thread_project_items(t, &mut add);
                        }
                        if header {
                            add(
                                "timer",
                                "Auto-settle behavior",
                                "›",
                                Act::Menu(M::AutoSettle(id)),
                            );
                        } else if detached {
                            add(
                                "square-arrow-down-left",
                                "Return to main window",
                                &shortcut("thread.popout"),
                                Act::BringBack(id),
                            );
                        } else if can_detach {
                            add(
                                "square-arrow-out-up-right",
                                "Pop out into window",
                                &shortcut("thread.popout"),
                                Act::PopOut(id),
                            );
                        }
                        if !header && transfer {
                            add(
                                "monitor-up",
                                "Continue on another machine…",
                                "",
                                Act::Menu(M::Transfer(id)),
                            );
                        }
                        add(
                            "message-square",
                            "Copy link",
                            "",
                            Act::Copy(composer::thread::url(id)),
                        );
                    }
                    add("copy", "Copy other", "›", Act::Menu(M::CopyThread(id)));
                    if header || t.unsent {
                        add(
                            "settings",
                            "Project settings",
                            "",
                            Act::ProjectSettings(Some(t.project.unwrap_or_default())),
                        );
                    }
                    if !t.unsent {
                        add(
                            "archive",
                            if header { "Archive thread" } else { "Archive" },
                            "",
                            if self.pref_on("confirm-archive", false) {
                                Act::Menu(M::ConfirmOrganize(id, Section::Archived))
                            } else {
                                organize(Section::Archived)
                            },
                        );
                    }
                    add(
                        "trash",
                        if t.unsent {
                            "Discard draft"
                        } else if !header && self.pref_on("confirm-delete", true) {
                            "Delete…"
                        } else {
                            "Delete"
                        },
                        "",
                        if t.unsent {
                            Act::DiscardDraft(id)
                        } else if self.pref_on("confirm-delete", true) {
                            Act::Menu(M::ConfirmDelete(id))
                        } else {
                            Act::Request(Request::Edit(id, Edit::Delete))
                        },
                    );
                }
            }
            M::PaletteThread(id, submenu) => return self.palette_submenu(id, submenu, &query, cx),
            M::CopyThread(id) => {
                if let Some(t) = self.state.threads.iter().find(|t| t.id == id) {
                    if !t.unsent {
                        add("hash", "Thread ID", "", Act::Copy(id.to_string()));
                    }
                    if t.has_checkout_selection()
                        && let Some(branch) =
                            self.checkout_branches.get(&t.cwd).filter(|b| !b.is_empty())
                    {
                        add("git-branch", "Branch", "", Act::Copy(branch.clone()));
                    }
                    add("folder", "Path", "", Act::Copy(t.cwd.display().to_string()));
                }
            }
            M::AutoSettle(id) => {
                if let Some(t) = self.state.threads.iter().find(|t| t.id == id) {
                    for (never, label) in [(false, "Follow settings"), (true, "Never")] {
                        add(
                            if never == t.never_settle { "check" } else { "" },
                            label,
                            "",
                            Act::Request(Request::Edit(id, Edit::NeverSettle(never))),
                        );
                    }
                }
            }
            M::Snooze(id) => {
                let bulk = self
                    .menu
                    .is_some_and(|root| self.thread_selection.is_bulk_menu(root));
                for (label, hint, wake) in self.menu_snooze_options() {
                    add(
                        "clock",
                        &label,
                        &hint,
                        if bulk {
                            Act::ApplySelection(sidebar::selection::Operation::Snooze(wake))
                        } else {
                            Act::Request(Request::Edit(id, Edit::Organize(Section::Snoozed, wake)))
                        },
                    );
                }
                add("clock", "Custom…", "", Act::Menu(M::Field(Field::Wake(id))));
            }
            M::Move(_) | M::Transfer(_) => {}
            M::ConfirmHost(host, id, confirm) => {
                use actions::HostConfirmation::*;
                add("x", "Cancel", "Esc", Act::Dismiss);
                let (label, edit) = match confirm {
                    Unpin => ("Unpin thread", Edit::Unpin),
                    Archive => ("Archive thread", Edit::Organize(Section::Archived, None)),
                    Delete => ("Delete thread", Edit::Delete),
                };
                add(
                    "check",
                    label,
                    "",
                    Act::Request(Request::Edit(id, edit)).on_host(Some(host)),
                );
            }
            M::ConfirmOrganize(id, section) => {
                add("x", "Cancel", "Esc", Act::Dismiss);
                let request = if section == Section::Archived {
                    Request::Edit(id, Edit::Organize(section, None))
                } else if let Some((target, request)) = &self.thread_selection.pending_drop
                    && *target == id
                {
                    request.as_ref().clone()
                } else {
                    Request::Edit(id, Edit::Unpin)
                };
                add(
                    "check",
                    if section == Section::Archived {
                        "Archive thread"
                    } else {
                        "Unpin thread"
                    },
                    "",
                    Act::Request(request),
                );
            }
            M::ConfirmTerminal(id) => {
                add("x", "Cancel", "Esc", Act::Dismiss);
                if self
                    .panel_state
                    .terminal_close
                    .as_ref()
                    .is_some_and(|close| close.token == id)
                {
                    add(
                        "terminal",
                        "Close terminals",
                        "",
                        Act::CloseTerminalTabs(id),
                    );
                } else if let Some(t) = self.consoles.iter().find(|t| t.id == id) {
                    add(
                        "terminal",
                        "Close terminal",
                        "",
                        Act::Request(Request::Terminal(t.thread, id, TerminalAction::Close)),
                    );
                }
            }
            M::ConfirmSelection(op) => {
                add("x", "Cancel", "Esc", Act::Dismiss);
                add("check", "Confirm", "", Act::ApplySelection(op));
            }
            M::ConfirmDelete(id) => {
                add("x", "Cancel", "Esc", Act::Dismiss);
                add(
                    "trash",
                    "Delete thread",
                    "Files are kept",
                    Act::Request(Request::Edit(id, Edit::Delete)),
                );
            }
            M::ConfirmQuit { restart } => {
                add("x", "Cancel", "Esc", Act::Dismiss);
                if self.has_edited_answers(cx) && !self.disconnected {
                    let label = if self.unfinished_diff(cx)
                        || self.docs.values().any(|d| d.dirty(cx) || d.reviewing(cx))
                    {
                        "Save answers and review edits"
                    } else if restart {
                        "Save answers and restart"
                    } else {
                        "Save answers and quit"
                    };
                    add(
                        "save",
                        label,
                        "Move to drafts",
                        Act::SaveAnswersAndQuit { restart },
                    );
                }
                for (id, doc) in &self.docs {
                    if doc.dirty(cx) || doc.reviewing(cx) {
                        add(
                            "file-pen",
                            &doc.path.display().to_string(),
                            "Review",
                            Act::Review(*id),
                        );
                    }
                }
                add(
                    "power",
                    match (self.disconnected, restart) {
                        (true, true) => "Save recovery files and restart",
                        (true, false) => "Save recovery files and quit",
                        (false, true) => "Discard edits and restart",
                        (false, false) => "Discard edits and quit",
                    },
                    "",
                    Act::DiscardAndQuit { restart },
                );
            }
            M::ConfirmInstallUpdate => {
                add("x", "Cancel", "Esc", Act::Dismiss);
                add("rotate-cw", "Install and restart", "", Act::InstallUpdate);
            }
            M::ConfirmReload(id) => {
                add("x", "Cancel", "Esc", Act::Dismiss);
                add("refresh-cw", "Discard and reopen", "", Act::Reload(id));
            }
            M::ConfirmRewind(id, key) => {
                add("x", "Cancel", "Esc", Act::Dismiss);
                if self.can_write_workspace(id) && self.can_restore_files(id, key) {
                    add(
                        "history",
                        "Rewind and restore files",
                        "Before this prompt",
                        Act::Request(Request::Edit(
                            id,
                            Edit::RewindWithFiles {
                                key,
                                rollback_files: true,
                            },
                        )),
                    );
                }
                add(
                    "undo-2",
                    "Rewind messages only",
                    "Keep file changes",
                    Act::Request(Request::Edit(id, Edit::Rewind(key))),
                );
            }
            M::ConfirmPush => {
                add("x", "Cancel", "Esc", Act::Dismiss);
                if let Some(label) = self.push_label() {
                    add("arrow-up", &label, "HEAD", Act::Work(WorkspaceAction::Push));
                }
            }
            M::ConfirmScript(i) => {
                add("x", "Cancel", "Esc", Act::Dismiss);
                if let Some((_, cmd)) = self.scripts.get(i) {
                    add("play", cmd, "Run", Act::Script(i));
                }
            }
            M::Models | M::Effort => return self.model_items(query.trim()),
            M::Permissions => {}
            M::Git => {
                if self.status.branch.is_empty() {
                    add(
                        "git-branch",
                        "Initialize Git",
                        "",
                        Act::Work(WorkspaceAction::Init),
                    );
                } else {
                    add(
                        "git-branch",
                        "Switch branch",
                        &self.status.branch,
                        Act::Menu(M::Branches),
                    );
                    add(
                        "folder-git-2",
                        "New worktree",
                        "",
                        Act::Menu(M::Field(Field::Worktree)),
                    );
                    add(
                        "file-diff",
                        "Review changes",
                        "",
                        Act::Panel(Panel::Changes),
                    );
                    add(
                        "git-commit-horizontal",
                        "Commit staged changes…",
                        "",
                        Act::Menu(M::Field(Field::Commit)),
                    );
                    add(
                        "git-compare",
                        "Compare with branch…",
                        "",
                        Act::Menu(M::Field(Field::Compare)),
                    );
                    add(
                        "git-commit-horizontal",
                        "Show commit…",
                        "",
                        Act::Menu(M::Field(Field::CommitDiff)),
                    );
                    add(
                        "rotate-ccw-clock",
                        "Commit history",
                        "",
                        Act::Work(WorkspaceAction::History),
                    );
                    add(
                        "arrow-down",
                        "Pull",
                        "Fast-forward only",
                        Act::Work(WorkspaceAction::Pull),
                    );
                    add("arrow-up", "Push…", "", Act::Menu(M::ConfirmPush));
                    add(
                        PULL_REQUEST_ICON,
                        "Pull requests",
                        "GitHub",
                        Act::Inbox(true),
                    );
                    add(
                        "git-pull-request-create",
                        "Create pull request…",
                        "GitHub",
                        Act::Menu(M::Field(Field::Pr)),
                    );
                }
            }
            M::DraftHost => {
                for host in self.draft_hosts(cx) {
                    add(host.glyph, &host.name, "", host.action);
                }
            }
            M::DraftWorkspace => {
                if let Some(t) = self.current() {
                    let linked = self
                        .state
                        .projects
                        .iter()
                        .any(|p| Some(p.id) == t.project && p.path != t.cwd);
                    add(
                        if linked { "folder-git" } else { "folder" },
                        if linked {
                            "Current worktree"
                        } else {
                            "Current checkout"
                        },
                        "",
                        Act::Request(Request::Edit(t.id, Edit::PlanWorktree(None))),
                    );
                    add(
                        "folder-git-2",
                        "New worktree",
                        "",
                        Act::Request(Request::Edit(
                            t.id,
                            Edit::PlanWorktree(Some(
                                t.planned_worktree
                                    .clone()
                                    .or_else(|| self.parked_worktrees.get(&t.id).cloned())
                                    .unwrap_or_else(|| {
                                        let mut plan = self.default_worktree();
                                        if linked {
                                            if !self.status.branch.is_empty() {
                                                plan.start_ref = Some(self.status.branch.clone());
                                            }
                                        } else if let Some(default) = self.default_worktree_base() {
                                            plan.start_ref = Some(default.name.clone());
                                            plan.start_remote = default.remote.clone();
                                        }
                                        plan
                                    }),
                            )),
                        )),
                    );
                    if let Some(path) = self.previous_worktree() {
                        let branch = self
                            .checkout_branches
                            .get(&path)
                            .cloned()
                            .unwrap_or_default();
                        add(
                            "history",
                            "Previous worktree",
                            &branch,
                            Act::Work(WorkspaceAction::UsePreviousCheckout(path)),
                        );
                    }
                }
            }
            M::Branches => return self.branch_items(&self.query.read(cx).value()),
            M::Files | M::Contents => return self.search_items(menu),
            M::Scripts => {
                for (i, (name, cmd)) in self.scripts.iter().enumerate() {
                    add("play", name, cmd, Act::Menu(M::ConfirmScript(i)));
                }
            }
        }
        items
    }
}
