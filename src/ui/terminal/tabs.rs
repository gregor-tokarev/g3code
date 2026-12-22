use super::*;
use kit::component::input::{Copy, Paste, SelectAll};

// The side panel already has its own hide button in the tab bar.
const TERMINAL_TOOLS: [(&str, &str, &str); 5] = [
    (
        "square-split-horizontal",
        "terminal.split",
        "Split Terminal Horizontally",
    ),
    (
        "square-split-vertical",
        "terminal.splitVertical",
        "Split Terminal Vertically",
    ),
    ("plus", "terminal.new", "New Terminal"),
    ("trash", "terminal.close", "Close Terminal"),
    ("x", "terminal.toggle", "Hide Terminal"),
];

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Tool(Id, usize),
    Group(Id),
    Close(Id),
    Label(Id),
}

impl Target {
    fn action(self) -> Act {
        match self {
            Target::Tool(_, i @ 0..=1) => Act::SplitTerminal(i == 1),
            Target::Tool(_, 2) => Act::NewTerminal,
            Target::Tool(_, 4) => Act::Terminal,
            Target::Tool(id, _) | Target::Close(id) => Act::CloseTerminal(id),
            Target::Group(id) | Target::Label(id) => Act::PickTerminal(id),
        }
    }
}

pub(super) struct TabFocus {
    target: Target,
    handle: FocusHandle,
    outlined: bool,
    at_sidebar: bool,
}

fn header(len: usize, stacked: bool) -> (&'static str, &'static str) {
    if len == 1 {
        ("Single", "square")
    } else if stacked {
        ("Stacked", "square-split-vertical")
    } else {
        ("Side by side", "square-split-horizontal")
    }
}

fn outline() -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(px(4.))
        .border_2()
        .border_color(rgb(0x284579))
}

impl Workspace {
    fn terminal_tools(&self) -> &'static [(&'static str, &'static str, &'static str)] {
        &TERMINAL_TOOLS[..TERMINAL_TOOLS.len() - usize::from(self.terminal_in_panel())]
    }

    pub(in crate::ui) fn terminal_tab_focused(&self, window: &Window) -> bool {
        self.focused_tab(window).is_some()
    }

    // Tab wraps from the final terminal to the sidebar toggle. Keep the
    // selected labels and let Shift+Tab retrace that step.
    pub(in crate::ui) fn terminal_sidebar_focused(&self, window: &Window) -> bool {
        self.terminal_state.tab_focus.as_ref().is_some_and(|tab| {
            tab.at_sidebar
                && tab.handle.is_rendered(window)
                && ["panel-left-close", "panel-left"]
                    .iter()
                    .any(|&name| self.area_focus.navigation[name].is_focused(window))
        })
    }

    fn focused_tab(&self, window: &Window) -> Option<&TabFocus> {
        self.terminal_state
            .tab_focus
            .as_ref()
            .filter(|tab| tab.handle.is_focused(window))
    }

    // The desktop edit menu belongs to the tab that was clicked. Focusing
    // that button must leave the visible shell and its selection alone.
    fn tab_menu(
        &mut self,
        target: Target,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self
            .selected_labels
            .as_ref()
            .is_some_and(|labels| !labels.borrow().is_empty());
        let paste = !selected
            && cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .is_some_and(|text| !text.is_empty());
        let outlined = self
            .focused_tab(window)
            .is_some_and(|tab| tab.target == target && tab.outlined);
        let handle = cx.focus_handle();
        handle.focus(window, cx);
        self.hint = None;
        self.edit_menu = Some(menus::EditMenu::for_chat_field(
            at,
            handle.clone(),
            [false, selected, paste, true],
        ));
        self.terminal_state.tab_focus = Some(TabFocus {
            target,
            handle,
            outlined,
            at_sidebar: false,
        });
        cx.notify();
    }

    fn tab_button(
        &self,
        target: Target,
        id: String,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let outlined = self
            .focused_tab(window)
            .is_some_and(|tab| tab.target == target && tab.outlined);
        self.button_base(id, target.action(), cx)
            .relative()
            .when(outlined && !matches!(target, Target::Label(_)), |s| {
                s.child(outline())
            })
            .when(cfg!(target_os = "linux"), |s| {
                s.on_mouse_up(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.tab_menu(target, event.position, window, cx);
                    }),
                )
            })
    }

    pub(super) fn terminal_tab_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.terminal_sidebar_focused(window)
            && let Some(tab) = &mut self.terminal_state.tab_focus
        {
            tab.at_sidebar = false;
            if k.key == "tab"
                && k.modifiers.shift
                && !k.modifiers.control
                && !k.modifiers.alt
                && !k.modifiers.platform
            {
                tab.handle.focus(window, cx);
                self.hint = None;
                self.area_focus.keyboard_hint = None;
                cx.notify();
                return true;
            }
        }
        let Some(tab) = self
            .terminal_state
            .tab_focus
            .as_mut()
            .filter(|t| t.handle.is_focused(window))
        else {
            return false;
        };
        let target = tab.target;
        cx.notify();
        if k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift {
            match k.key.as_str() {
                "a" => self.selected_labels = Some(Default::default()),
                "c" => self.copy_desktop_labels(cx),
                "v" => {}
                _ => return false,
            }
            return true;
        }
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return false;
        }
        tab.outlined = true;
        match k.key.as_str() {
            "menu" | "contextmenu" => self.tab_menu(target, window.mouse_position(), window, cx),
            "enter" | "space" => {
                self.hint = None;
                self.activate(target.action(), window, cx);
            }
            "tab" => {
                let Some(id) = self.console else { return false };
                let groups = self.terminal_groups();
                let split = groups.iter().any(|(_, members, _)| {
                    members.len() < MAX_SPLIT && members.iter().any(|(_, t)| *t == id)
                });
                let mut order: Vec<_> = ((if !self.can_use_terminal() {
                    4
                } else if split {
                    0
                } else {
                    2
                })..self.terminal_tools().len())
                    .map(|i| Target::Tool(id, i))
                    .collect();
                if groups.len() > 1 || groups.first().is_some_and(|g| g.1.len() > 1) {
                    for (_, members, _) in groups {
                        let active = members
                            .iter()
                            .find(|(_, id)| Some(*id) == self.console)
                            .unwrap_or(&members[0])
                            .1;
                        order.push(Target::Group(active));
                        for (_, id) in members {
                            if self.can_use_terminal() {
                                order.push(Target::Close(id));
                            }
                            order.push(Target::Label(id));
                        }
                    }
                }
                let offset = if k.modifiers.shift { -1 } else { 1 };
                let next = order
                    .iter()
                    .position(|&item| item == target)
                    .and_then(|i| i.checked_add_signed(offset))
                    .and_then(|i| order.get(i));
                self.hint = None;
                if let Some(&target) = next {
                    if let Some(tab) = &mut self.terminal_state.tab_focus {
                        tab.target = target;
                    }
                    if let Target::Close(id) = target {
                        self.start_hover_hint(format!("term-close-{id}").into(), cx);
                    }
                } else if k.modifiers.shift {
                    self.focus.focus(window, cx);
                } else {
                    let nav = &self.area_focus.navigation;
                    if let Some(control) = ["panel-left-close", "panel-left", "square-menu"]
                        .iter()
                        .map(|&name| &nav[name])
                        .find(|control| control.is_rendered(window))
                    {
                        if let Some(tab) = &mut self.terminal_state.tab_focus {
                            tab.at_sidebar = true;
                        }
                        control.focus(window, cx);
                    } else {
                        window.focus_next(cx);
                    }
                }
            }
            "escape" => self.hint = None,
            _ => {}
        }
        true
    }

    pub(super) fn terminal_groups(&self) -> Vec<TerminalGroup> {
        let in_panel = self.terminal_in_panel();
        let active_group = self
            .consoles
            .iter()
            .find(|c| Some(c.id) == self.console)
            .map(|c| c.group);
        let mut groups: Vec<TerminalGroup> = Vec::new();
        for (index, term) in self
            .consoles
            .iter()
            .filter(|t| Some(t.thread) == self.selected)
            .enumerate()
        {
            if term.in_panel != in_panel || in_panel && Some(term.group) != active_group {
                continue;
            }
            if let Some(group) = groups.iter_mut().find(|(id, ..)| *id == term.group) {
                group.1.push((index, term.id));
            } else {
                groups.push((term.group, vec![(index, term.id)], term.stacked));
            }
        }
        groups
    }
    pub(super) fn terminal_tabs(
        &self,
        groups: &[TerminalGroup],
        active: Id,
        split: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let focus = self.focused_tab(window);
        let outlined = focus.filter(|tab| tab.outlined).map(|tab| tab.target);
        let mut tabs = col()
            .id("terminal-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(4.));
        let surface = self.surface();
        let fg = self.fg();
        let over = self.over();
        for (i, (_, members, stacked)) in groups.iter().enumerate() {
            let (label, name) = header(members.len(), *stacked);
            let current = members.iter().find(|(_, id)| *id == active);
            tabs = tabs.child(
                self.tab_button(
                    Target::Group(current.unwrap_or(&members[0]).1),
                    format!("term-group-{i}"),
                    window,
                    cx,
                )
                .h(px(22.))
                .justify_start()
                .px(px(6.))
                .rounded(px(4.))
                .gap(px(4.))
                .text_size(px(11.))
                .line_height(px(16.))
                .font_weight(FontWeight::NORMAL)
                .text_color(if current.is_some() {
                    self.fg()
                } else {
                    self.dim()
                })
                .when(current.is_some(), |s| s.bg(surface.opacity(0.55)))
                .when(current.is_none(), |s| {
                    s.hover(move |s| s.bg(surface.opacity(0.4)))
                })
                .child(icon(name).size(px(12.)))
                .child(self.desktop_label_with_gap(label, usize::from(i > 0)))
                .child(spacer())
                .child(
                    div()
                        .text_size(px(10.))
                        .line_height(px(14.))
                        .text_color(self.dim())
                        .child(self.desktop_label(members.len().to_string())),
                ),
            );
            for &(index, id) in members {
                let selected = id == active;
                let hover = self.edit_menu.is_none() && self.terminal_state.hovered_tab == Some(id);
                let show_close =
                    self.can_use_terminal() && (hover || outlined == Some(Target::Close(id)));
                let color = if selected || hover {
                    self.fg()
                } else {
                    self.dim()
                };
                let mut close = format!("Close {}", self.terminal_label(id, index));
                let shortcut = shortcuts::label(self.binding("terminal.close"));
                if selected && !shortcut.is_empty() {
                    close.push_str(&format!(" ({shortcut})"));
                }
                tabs = tabs.child(
                    self.tab_button(Target::Label(id), format!("terminal-{index}"), window, cx)
                        .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
                        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                            let hover = &mut this.terminal_state.hovered_tab;
                            if *over {
                                *hover = Some(id);
                            } else if *hover == Some(id) {
                                *hover = None;
                            }
                            cx.notify();
                        }))
                        .h(px(24.))
                        .mb(px(2.))
                        .pl(px(6.))
                        .pr(px(1.))
                        .rounded(px(6.))
                        .justify_start()
                        .gap(px(2.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(color)
                        .when(selected, |s| s.bg(surface))
                        .when(hover && !selected, |s| s.bg(surface.opacity(0.6)))
                        .child(
                            self.with_hint(
                                self.tab_button(
                                    Target::Close(id),
                                    format!("kill-{index}"),
                                    window,
                                    cx,
                                )
                                .aria_label(close.clone())
                                .p_0()
                                .size(px(16.))
                                .relative()
                                .rounded(px(3.))
                                .child(
                                    icon(if show_close { "x" } else { "square-terminal" })
                                        .size(px(12.))
                                        .text_color(if show_close { fg } else { color }),
                                )
                                .hover(move |s| s.bg(over)),
                                format!("term-close-{id}"),
                                close,
                                true,
                                cx,
                            )
                            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .h(px(22.))
                                .py(px(3.))
                                .line_height(px(16.))
                                .min_w_0()
                                .truncate()
                                .when(outlined == Some(Target::Label(id)), |s| s.child(outline()))
                                .child(
                                    self.desktop_label_with_gap(self.terminal_label(id, index), 2),
                                ),
                        ),
                );
            }
        }
        col()
            .w(px(144.))
            .flex_none()
            .h_full()
            .border_1()
            .border_color(self.edge())
            .child(
                row()
                    .flex_none()
                    .justify_end()
                    .h(px(22.))
                    .border_b_1()
                    .border_color(self.edge())
                    .child(self.terminal_buttons(active, split, true, window, cx)),
            )
            .child(tabs)
    }
    pub(super) fn terminal_buttons(
        &self,
        active: Id,
        split: bool,
        multiple: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut buttons = row()
            .id("terminal-tools")
            .when_some(self.terminal_state.tab_focus.as_ref(), |s, tab| {
                s.track_focus(&tab.handle)
            })
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.selected_labels = Some(Default::default());
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy_desktop_labels(cx)))
            // The desktop offers Paste on a focused button. It dismisses
            // the menu without inserting clipboard data into any shell.
            .on_action(|_: &Paste, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .h(px(21.))
            .flex_none();
        let edge = self.edge();
        for (i, &(name, command, label)) in self.terminal_tools().iter().enumerate() {
            if i > 0 {
                buttons = buttons.child(
                    div()
                        .h(px(if multiple { 21. } else { 16. }))
                        .w(px(1.))
                        .bg(edge),
                );
            }
            let read_only = !self.can_use_terminal() && i != 4;
            let enabled = !read_only && (split || i > 1);
            let shortcut = shortcuts::label(self.binding(command));
            let hint = if read_only {
                format!("{label} (read-only)")
            } else if !enabled {
                format!("{label} (max {MAX_SPLIT} per group)")
            } else if shortcut.is_empty() {
                label.to_string()
            } else {
                format!("{label} ({shortcut})")
            };
            let button = if enabled {
                let over = self.over();
                self.tab_button(
                    Target::Tool(active, i),
                    format!("terminal-button-{i}"),
                    window,
                    cx,
                )
                .p_0()
                .rounded_none()
                .hover(move |s| s.bg(over))
            } else {
                row().id(("terminal-button", i)).opacity(0.55)
            }
            .aria_label(hint.clone())
            .size(px(21.))
            .justify_center()
            .child(icon(name).size(px(13.)).text_color(self.fg()));
            buttons = buttons.child(self.with_hint(
                button,
                format!("term-{active}-{i}"),
                hint,
                false,
                cx,
            ));
        }
        div().child(buttons)
    }
}
