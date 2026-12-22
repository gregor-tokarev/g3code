use super::*;
use kit::base::ElementExt as _;
use kit::component::input::{Copy, Cut, Paste, SelectAll};

const COPY_IMAGE: usize = 4;
const SAVE_IMAGE: usize = 5;
const COMMANDS: [(&str, &str); 6] = [
    ("Cut", "Ctrl+X"),
    ("Copy", "Ctrl+C"),
    ("Paste", "Ctrl+V"),
    ("Select All", "Ctrl+A"),
    ("Copy Image", ""),
    ("Save image", ""),
];

pub(in crate::ui) struct EditMenu {
    at: Point<Pixels>,
    field: Option<FocusHandle>,
    enabled: [bool; 4],
    selected: Option<usize>,
    image: Option<PathBuf>,
    chat: bool,
}

impl EditMenu {
    pub(in crate::ui) fn for_field(
        at: Point<Pixels>,
        field: FocusHandle,
        enabled: [bool; 4],
    ) -> Self {
        Self {
            at,
            field: Some(field),
            enabled,
            selected: None,
            image: None,
            chat: false,
        }
    }

    pub(in crate::ui) fn for_chat_field(
        at: Point<Pixels>,
        field: FocusHandle,
        enabled: [bool; 4],
    ) -> Self {
        Self {
            chat: true,
            ..Self::for_field(at, field, enabled)
        }
    }

    pub(in crate::ui) fn keyboard(mut self) -> Self {
        self.selected = self.commands().iter().copied().find(|&i| self.enabled(i));
        self
    }

    pub(in crate::ui) fn with_thumbnail(mut self, path: PathBuf) -> Self {
        self.image = Some(path);
        self
    }

    pub(in crate::ui) fn image_viewer(at: Point<Pixels>, path: PathBuf) -> Self {
        Self {
            at,
            image: Some(path),
            chat: true,
            field: None,
            enabled: [false; 4],
            selected: None,
        }
    }

    fn commands(&self) -> &'static [usize] {
        match (&self.image, &self.field) {
            (None, _) => &[0, 1, 2, 3],
            (Some(_), Some(_)) => &[COPY_IMAGE, 0, 1, 2, 3],
            (Some(_), None) => &[SAVE_IMAGE, COPY_IMAGE],
        }
    }

    fn enabled(&self, index: usize) -> bool {
        self.enabled
            .get(index)
            .copied()
            .unwrap_or_else(|| self.commands().contains(&index))
    }
}

// Sidebar lists and button children can be built before the header that
// precedes them. Collect labels in render order so Copy follows the page.
#[derive(gpui::IntoElement)]
struct SelectedLabel {
    value: SharedString,
    blank_lines: usize,
    labels: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
}

impl RenderOnce for SelectedLabel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut labels = self.labels.borrow_mut();
        if !labels.is_empty() {
            labels.extend(std::iter::repeat_n(String::new(), self.blank_lines));
        }
        labels.push(self.value.to_string());
        highlighted_label(broadcast::label(self.value.to_string(), cx).into())
    }
}

fn highlighted_label(value: SharedString) -> StyledText {
    let len = value.len();
    StyledText::new(value).with_highlights([(
        0..len,
        HighlightStyle {
            color: Some(rgb(0xffffff).into()),
            background_color: Some(rgb(0x003296).into()),
            ..Default::default()
        },
    )])
}

impl Workspace {
    // The tooltip is rendered inside its trigger, but appears after the
    // page in the copied text. Collect it when the overlay is prepainted.
    pub(in crate::ui) fn desktop_tooltip(&self, label: String) -> AnyElement {
        let display = self.screen_label(label.clone().into());
        let Some(labels) = self.selected_labels.clone() else {
            return display.into_any_element();
        };
        div()
            .child(highlighted_label(display))
            .on_children_prepainted(move |_, _, _| labels.borrow_mut().push(label.clone()))
            .into_any_element()
    }

    /// Only collect visible labels that opt in. Never inspect text in a
    /// password field, shell, hidden tab or background conversation.
    pub(in crate::ui) fn desktop_label(&self, label: impl Into<SharedString>) -> AnyElement {
        self.desktop_label_with_gap(label, 0)
    }

    /// Preserve row separation when copying a list without changing its layout.
    pub(in crate::ui) fn desktop_label_with_gap(
        &self,
        label: impl Into<SharedString>,
        blank_lines: usize,
    ) -> AnyElement {
        let value = label.into();
        if let Some(labels) = &self.selected_labels
            && !value.is_empty()
        {
            SelectedLabel {
                value,
                blank_lines,
                labels: labels.clone(),
            }
            .into_any_element()
        } else {
            self.screen_label(value).into_any_element()
        }
    }

    pub(in crate::ui) fn desktop_edit_menu(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_label_menu(event.position, window, cx);
    }

    fn open_label_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit_menu.is_some()
            || self.menu.is_some()
            || self.settings.is_some()
            || self.branch_copy.is_some()
            || self.media.is_some()
        {
            return;
        }
        let copyable = self
            .selected_labels
            .as_ref()
            .is_some_and(|v| !v.borrow().is_empty());
        self.edit_menu = Some(EditMenu {
            at,
            field: None,
            enabled: [false, copyable, false, true],
            selected: None,
            image: None,
            chat: false,
        });
        self.focus.focus(window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    pub(in crate::ui) fn title_edit_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The home button keeps the editor's selection. Dispatch on the
        // original focus handle, just as a click inside the editor would.
        if event.button != MouseButton::Right
            || self.edit_menu.is_some()
            || self.menu.is_some()
            || self.settings.is_some()
        {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        if let Some(menu) = self.chat_edit_menu(window, cx) {
            self.edit_menu = Some(menu);
            cx.notify();
        } else if self
            .thread_search
            .input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            self.open_input_menu(&self.thread_search.input.clone(), false, window, cx);
        } else {
            self.open_label_menu(event.position, window, cx);
        }
    }

    pub(in crate::ui) fn copy_desktop_labels(&self, cx: &mut App) {
        if let Some(labels) = &self.selected_labels
            && !labels.borrow().is_empty()
        {
            cx.write_to_clipboard(ClipboardItem::new_string(labels.borrow().join("\n")));
        }
    }

    fn open_input_menu(
        &mut self,
        field: &Entity<InputState>,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = field.read(cx);
        let handle = state.focus_handle(cx);
        let caps = state.context_menu_capabilities();
        let editable = caps.is_editable();
        let copyable = caps.is_copyable();
        let select = !state.value().is_empty() && !caps.is_disabled();
        let paste = editable
            && cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .is_some_and(|v| !v.is_empty());
        handle.focus(window, cx);
        let menu = EditMenu::for_field(
            window.mouse_position(),
            handle,
            [editable && copyable, copyable, paste, select],
        );
        self.preferences.selected_labels = None;
        self.edit_menu = Some(if keyboard { menu.keyboard() } else { menu });
        cx.notify();
    }

    pub(super) fn query_menu_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.input_menu_key(key, &self.query.clone(), window, cx)
    }

    pub(in crate::ui) fn input_menu_key(
        &mut self,
        key: &str,
        field: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !cfg!(target_os = "linux")
            || !matches!(key, "menu" | "contextmenu")
            || !field.read(cx).focus_handle(cx).is_focused(window)
        {
            return false;
        }
        self.open_input_menu(field, true, window, cx);
        true
    }

    /// Use the desktop menu in GPUI's X11 fallback. Let the input engine
    /// resolve the click and selection before we ask which actions are safe.
    pub(in crate::ui) fn editable_input(
        &self,
        field: &Entity<InputState>,
        cx: &Context<Self>,
    ) -> Input {
        let input = Input::new(field);
        if !cfg!(target_os = "linux") {
            return input;
        }
        let workspace = cx.weak_entity();
        let field = field.downgrade();
        input.context_menu(move |empty, window, cx| {
            let Some(field) = field.upgrade() else {
                return empty;
            };
            let _ = workspace.update(cx, |this, cx| {
                this.open_input_menu(&field, false, window, cx);
            });
            empty
        })
    }

    // A window can have selectable text under Settings. Only offer that text
    // here when the selection belongs to the currently expanded notice.
    fn selected_notice(&self, window: &mut Window, cx: &mut App) -> Option<String> {
        let notice = self.preferences.license_selection.as_ref()?;
        if notice.snapshot(cx)?.anchor().entity_id() != Some(notice.entity_id()) {
            return None;
        }
        let selection = kit::base::TextSelection::selected_text(window, cx);
        (!selection.is_empty()).then_some(selection)
    }

    pub(in crate::ui) fn settings_edit_menu(
        &mut self,
        e: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.preferences.dialog_visible() || self.menu.is_some() {
            return;
        }
        let copyable = self
            .preferences
            .selected_labels
            .as_ref()
            .is_some_and(|s| !s.borrow().is_empty())
            || self.selected_notice(window, cx).is_some();
        self.edit_menu = Some(EditMenu {
            at: e.position,
            field: None,
            chat: false,
            image: None,
            enabled: [false, copyable, false, true],
            selected: None,
        });
        cx.notify();
    }

    fn apply_edit(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.edit_menu.as_ref() else {
            return;
        };
        if !menu.enabled(index) {
            return;
        }
        if matches!(index, COPY_IMAGE | SAVE_IMAGE)
            && let Some(image) = menu.image.clone()
        {
            self.edit_menu = None;
            self.export_chat_image(image, index == SAVE_IMAGE, window, cx);
            cx.notify();
            return;
        }
        let field = menu.field.clone();
        self.edit_menu = None;
        if let Some(handle) = field {
            // Transcript and paste actions can update this workspace. Finish
            // dismissing the menu first, then check the original field again.
            window.defer(cx, move |window, cx| {
                if !handle.is_focused(window) {
                    return;
                }
                let action: &dyn Action = match index {
                    0 => &Cut,
                    1 => &Copy,
                    2 => &Paste,
                    _ => &SelectAll,
                };
                handle.dispatch_action(action, window, cx);
            });
        } else if index == 3 {
            if self.settings.is_some() {
                self.select_settings_labels(window, cx);
            } else {
                self.focus.focus(window, cx);
                self.selected_labels = Some(Default::default());
            }
        } else if index == 1 {
            if self.settings.is_some() {
                if let Some(text) = self.selected_notice(window, cx) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                } else {
                    self.copy_settings_labels(cx);
                }
            } else {
                self.copy_desktop_labels(cx);
            }
        }
        cx.notify();
    }

    pub(in crate::ui) fn select_settings_labels(&mut self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
        if self.preferences.license_selection.is_some() {
            kit::base::TextSelection::clear(window, cx);
        }
        self.preferences.selected_labels = Some(Default::default());
    }

    pub(in crate::ui) fn copy_settings_labels(&self, cx: &mut App) {
        if let Some(labels) = &self.preferences.selected_labels
            && !labels.borrow().is_empty()
        {
            cx.write_to_clipboard(ClipboardItem::new_string(labels.borrow().join("\n")));
        }
    }

    pub(in crate::ui) fn edit_menu_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The Linux terminal tab menu accepts single-letter mnemonics.
        // Ctrl shortcuts on the tab resume once the popup has closed.
        if self.edit_menu.is_some()
            && k.modifiers.control
            && matches!(k.key.as_str(), "x" | "c" | "v" | "a")
            && self.terminal_tab_focused(window)
        {
            return true;
        }
        let Some(menu) = &mut self.edit_menu else {
            if self.selected_labels.is_some() && !self.terminal_tab_focused(window) {
                let sidebar = self.terminal_sidebar_focused(window);
                if (self.focus.is_focused(window) || sidebar) && k.modifiers.control && k.key == "c"
                {
                    self.copy_desktop_labels(cx);
                    return true;
                }
                if !(sidebar && k.key == "tab" && k.modifiers.shift) {
                    self.selected_labels = None;
                    cx.notify();
                }
            }
            if cfg!(target_os = "linux")
                && matches!(k.key.as_str(), "menu" | "contextmenu")
                && self.menu.is_none()
                && let Some(menu) = self.chat_edit_menu(window, cx)
            {
                self.edit_menu = Some(menu.keyboard());
                cx.notify();
                return true;
            }
            return false;
        };
        let enabled = menu.enabled;
        match k.key.as_str() {
            "tab" | "space" if cfg!(target_os = "linux") || menu.chat => {}
            "escape" | "tab" => self.edit_menu = None,
            "right" if menu.selected.is_none() => {
                menu.selected = menu.commands().iter().copied().find(|&i| menu.enabled(i));
            }
            "up" | "down" | "home" | "end" => {
                let back = matches!(k.key.as_str(), "up" | "end");
                let start = if matches!(k.key.as_str(), "home" | "end") {
                    None
                } else {
                    menu.selected
                };
                let commands = menu.commands();
                let len = commands.len();
                let current = start.and_then(|id| commands.iter().position(|i| *i == id));
                let step = if back { len - 1 } else { 1 };
                let first = current.unwrap_or(if back { 0 } else { len - 1 });
                menu.selected = (1..=len)
                    .map(|i| commands[(first + i * step) % len])
                    .find(|i| menu.enabled(*i));
            }
            "enter" | "space" => {
                if let Some(i) = menu.selected {
                    self.apply_edit(i, window, cx);
                }
            }
            key if k.modifiers.control => {
                if let Some(i) = ["x", "c", "v", "a"].iter().position(|name| *name == key) {
                    self.apply_edit(i, window, cx);
                }
            }
            "s" if menu.enabled(SAVE_IMAGE) => self.apply_edit(SAVE_IMAGE, window, cx),
            "c" if menu.enabled(COPY_IMAGE) => self.apply_edit(COPY_IMAGE, window, cx),
            "s" => self.apply_edit(3, window, cx),
            "p" => self.apply_edit(2, window, cx),
            "c" => match (enabled[0], enabled[1]) {
                (true, true) => menu.selected = Some(usize::from(menu.selected == Some(0))),
                (false, true) => self.apply_edit(1, window, cx),
                _ => {}
            },
            _ => {}
        }
        cx.notify();
        true
    }

    pub(in crate::ui) fn edit_menu_view(
        &self,
        menu: &EditMenu,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let light = settings::system_light(window);
        let size = window.viewport_size();
        let viewer = menu.enabled(SAVE_IMAGE);
        let thumbnail = menu.image.is_some() && !viewer;
        let width = px(if viewer {
            118.
        } else if thumbnail {
            168.
        } else {
            150.
        });
        let height = px(menu.commands().len() as f32 * 32. + if thumbnail { 21. } else { 8. });
        let left = menu.at.x.min(size.width - width).max(px(0.));
        let top = if menu.at.y + height > size.height {
            menu.at.y - height
        } else {
            menu.at.y
        };
        let disabled = rgb(if light { 0x9e9e9e } else { 0x858585 });
        let hovered = rgb(if light { 0xdddddd } else { 0x3d3d3d });
        let fg = rgb(if light { 0x3d3d3d } else { 0xffffff });
        div()
            .id("desktop-edit-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                if let Some(menu) = &mut this.edit_menu
                    && menu.selected.take().is_some()
                {
                    cx.notify();
                }
            }))
            .on_any_mouse_down(cx.listener(|this, _, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
                this.edit_menu = None;
                cx.notify();
            }))
            .child(
                col()
                    .id("desktop-edit-menu")
                    .keep_text_selection("edit-selection")
                    .absolute()
                    .left(left)
                    .top(top.max(px(0.)))
                    .w(width)
                    .py(px(4.))
                    .bg(rgb(if light { 0xfafafa } else { 0x1d1d1d }))
                    .font_family(super::context::MENU_FACE)
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(14.))
                    .on_any_mouse_down(|_, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation();
                    })
                    .children(menu.commands().iter().map(|&i| {
                        let (label, shortcut) = if viewer && i == COPY_IMAGE {
                            ("Copy image", "")
                        } else {
                            COMMANDS[i]
                        };
                        let enabled = menu.enabled(i);
                        row()
                            .id(("desktop-edit", i))
                            .w_full()
                            .h(px(32.))
                            .px(px(20.))
                            .when(thumbnail && i == COPY_IMAGE, |s| {
                                s.relative().mb(px(13.)).child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .right_0()
                                        .bottom(px(-7.))
                                        .h(px(1.))
                                        .bg(hovered),
                                )
                            })
                            .text_color(if enabled { fg } else { disabled })
                            .when(enabled, |s| {
                                s.hover(move |s| s.bg(hovered))
                                    .when(menu.selected == Some(i), |s| s.bg(hovered))
                                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(menu) = &mut this.edit_menu
                                            && menu.selected != Some(i)
                                        {
                                            menu.selected = Some(i);
                                            cx.notify();
                                        }
                                    }))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        cx.stop_propagation();
                                        this.apply_edit(i, w, cx);
                                    }))
                            })
                            .child(label)
                            .child(spacer())
                            .child(
                                div()
                                    .text_color(if enabled && menu.selected == Some(i) {
                                        fg
                                    } else if !enabled {
                                        disabled
                                    } else if light {
                                        rgb(0x929292)
                                    } else {
                                        rgb(0xd6d6d6)
                                    })
                                    .child(shortcut),
                            )
                    })),
            )
    }
}
