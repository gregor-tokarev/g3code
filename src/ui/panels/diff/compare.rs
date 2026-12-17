use super::*;
use unicode_normalization::UnicodeNormalization;

fn folded(value: &str) -> String {
    value.to_lowercase().replace('ς', "σ")
}

#[derive(Default)]
pub(in crate::ui::panels) struct Comparison {
    pub(in crate::ui::panels) anchor: ScrollHandle,
    pub(in crate::ui::panels) head: String,
    choices: Vec<Choice>,
    input: Option<Entity<InputState>>,
    pub(in crate::ui::panels) button_focus: Option<FocusHandle>,
    cursor: Option<usize>,
    scroll: ScrollHandle,
}

#[derive(Clone, Default)]
struct Choice {
    label: String,
    local: Option<String>,
    remote: Option<String>,
}

impl Choice {
    fn value(&self, selected: Option<&str>) -> Option<String> {
        if self.remote.as_deref() == selected && selected.is_some() {
            self.remote.clone()
        } else {
            self.local.clone().or_else(|| self.remote.clone())
        }
    }
}

impl Comparison {
    pub(in crate::ui::panels) fn update(
        &mut self,
        head: String,
        local: Vec<String>,
        remote: Vec<String>,
    ) {
        self.head = head;
        // A local branch and its matching remote share one row. Prefer origin
        // when more than one remote provides the same branch.
        let mut matching = HashMap::new();
        for (i, name) in remote.iter().enumerate() {
            if let Some((prefix, branch)) = name.split_once('/') {
                if prefix == "origin" {
                    matching.insert(branch, i);
                } else {
                    matching.entry(branch).or_insert(i);
                }
            }
        }
        let mut used = HashSet::new();
        let mut choices = Vec::new();
        for name in local {
            let paired = matching.get(name.as_str()).map(|&index| {
                used.insert(index);
                remote[index].clone()
            });
            choices.push(Choice {
                label: name.clone(),
                local: Some(name),
                remote: paired,
            });
        }
        for (i, name) in remote.into_iter().enumerate() {
            if !used.contains(&i) {
                choices.push(Choice {
                    label: name.clone(),
                    local: None,
                    remote: Some(name),
                });
            }
        }
        self.choices = choices;
        self.scroll.set_offset(Point::default());
    }

    fn filtered(&self, cx: &App) -> Vec<Choice> {
        let query = self
            .input
            .as_ref()
            .map(|input| folded(input.read(cx).value().trim()))
            .unwrap_or_default();
        let decomposed = query.nfd().collect::<String>();
        let matches = |value: &str| {
            let name = folded(value);
            name.contains(&query) || name.nfd().collect::<String>().contains(&decomposed)
        };
        let mut items = Vec::new();
        if query.is_empty() {
            items.push(Choice {
                label: "Automatic".into(),
                ..Default::default()
            });
        }
        items.extend(
            self.choices
                .iter()
                .filter(|choice| {
                    query.is_empty()
                        || matches(&choice.label)
                        || choice.remote.as_deref().is_some_and(matches)
                })
                .take(200)
                .cloned(),
        );
        items
    }
}

impl Workspace {
    pub(super) fn comparison_button(&self, label: String, cx: &Context<Self>) -> Stateful<Div> {
        let over = self.over();
        let open = self.panel_state.popup == Some(Popup::Compare);
        row()
            .id("diff-compare")
            .aria_label(format!("Change comparison target. Currently {label}"))
            .track_scroll(&self.panel_state.diff.comparison.anchor)
            .when_some(
                self.panel_state.diff.comparison.button_focus.as_ref(),
                |s, h| {
                    s.track_focus(h).when(!open, |s| {
                        s.focus(|s| s.border_2().px(px(6.)).border_color(rgb(0x316bf3)))
                    })
                },
            )
            .flex_none()
            .h(px(24.))
            .px(px(8.))
            .min_w(px(36.))
            .max_w(px(192.))
            .gap(px(4.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_color(self.dim())
            .when(open, |s| s.bg(self.surface()).text_color(self.fg()))
            .hover(move |s| s.bg(over))
            .child(div().min_w_0().truncate().child(label))
            .child(icon("chevron-down").size(px(14.)).text_color(self.dim()))
            .on_click(cx.listener(|this, _, window, cx| {
                this.panel_state.toggle(Popup::Compare);
                if this.panel_state.popup.is_some() {
                    let input =
                        cx.new(|cx| InputState::new(window, cx).placeholder("Search refs..."));
                    cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            let cmp = &this.panel_state.diff.comparison;
                            let options = cmp.filtered(cx);
                            let selected = this.selected_comparison();
                            let cursor = options
                                .iter()
                                .position(|c| c.value(selected).as_deref() == selected)
                                .unwrap_or(0);
                            let cmp = &mut this.panel_state.diff.comparison;
                            cmp.cursor = Some(cursor);
                            cmp.scroll.set_offset(Point::default());
                            cx.notify();
                        }
                    })
                    .detach();
                    input.update(cx, |state, cx| state.focus(window, cx));
                    let automatic = this.selected_comparison().is_none();
                    let cmp = &mut this.panel_state.diff.comparison;
                    cmp.button_focus.get_or_insert_with(|| cx.focus_handle());
                    cmp.input = Some(input);
                    cmp.cursor = automatic.then_some(0);
                    cmp.scroll.set_offset(Point::default());
                    this.workspace(WorkspaceAction::ComparisonRefs);
                }
                cx.notify();
            }))
    }

    fn selected_comparison(&self) -> Option<&str> {
        if let Some(WorkspaceAction::Compare(branch, _)) = self.diff_source.as_ref() {
            Some(branch)
        } else {
            None
        }
    }

    fn choose_comparison(
        &mut self,
        target: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel_state.popup = None;
        if let Some(focus) = &self.panel_state.diff.comparison.button_focus {
            focus.focus(window, cx);
        }
        if target.as_deref() != self.selected_comparison() {
            self.panel_state.diff.remembered_base = target.clone();
            self.workspace(match target {
                Some(branch) => WorkspaceAction::Compare(branch, false),
                None => WorkspaceAction::Diff(None),
            });
        }
        cx.notify();
    }

    pub(in crate::ui::panels) fn comparison_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let cmp = &mut self.panel_state.diff.comparison;
        let choices = cmp.filtered(cx);
        let len = choices.len();
        match k.key.as_str() {
            "up" | "down" if len > 0 => {
                let index = match (cmp.cursor, k.key.as_str()) {
                    (None, "up") => len - 1,
                    (None, _) => 0,
                    (Some(i), "up") => (i + len - 1) % len,
                    (Some(i), _) => (i + 1) % len,
                };
                cmp.cursor = Some(index);
                cmp.scroll.scroll_to_item(index);
            }
            "enter" => {
                if let Some(choice) = cmp.cursor.and_then(|i| choices.get(i)) {
                    self.choose_comparison(choice.value(self.selected_comparison()), window, cx);
                } else {
                    self.panel_state.popup = None;
                    if let Some(focus) = &cmp.button_focus {
                        focus.focus(window, cx);
                    }
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(in crate::ui::panels) fn comparison_choices(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let cmp = &self.panel_state.diff.comparison;
        let Some(input) = &cmp.input else {
            return div();
        };
        let choices = cmp.filtered(cx);
        let selected = self.selected_comparison();
        let accent = rgb(0x316bf3);
        let mut list = col()
            .id("comparison-list")
            .max_h(px(
                (unscale_px(window.viewport_size().height) - 176.).clamp(28., 256.)
            ))
            .overflow_y_scroll()
            .track_scroll(&cmp.scroll)
            .p(px(4.));
        if choices.is_empty() {
            list = list.child(
                div()
                    .h(px(28.))
                    .line_height(px(28.))
                    .text_center()
                    .text_color(self.dim())
                    .child("No matching refs."),
            );
        }
        for (i, choice) in choices.into_iter().enumerate() {
            let target = choice.value(selected);
            let remote_active = selected.is_some() && choice.remote.as_deref() == selected;
            let mut item =
                row()
                    .id(("comparison-choice", i))
                    .flex_none()
                    .h(px(28.))
                    .px(px(8.))
                    .gap(px(8.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .when(target.as_deref() == selected, |s| s.bg(self.over()))
                    .when(Some(i) == cmp.cursor, |s| {
                        s.bg(if self.state.options.light {
                            self.over()
                        } else {
                            rgb(0x222222)
                        })
                    })
                    .child(div().flex_1().min_w_0().truncate().child(choice.label))
                    .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                        if *on {
                            this.panel_state.diff.comparison.cursor = Some(i);
                            cx.notify();
                        } else if this.panel_state.diff.comparison.cursor == Some(i) {
                            this.panel_state.diff.comparison.cursor = None;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.choose_comparison(target.clone(), w, cx)
                    }));
            if let Some(remote) = choice.remote {
                if let Some(local) = choice.local {
                    let switch_to = if remote_active { local } else { remote };
                    item = item.child(
                        row()
                            .id(("comparison-remote", i))
                            .w(px(30.))
                            .h(px(18.))
                            .rounded(px(9.))
                            .p(px(2.))
                            .bg(if remote_active {
                                accent
                            } else if self.state.options.light {
                                self.edge()
                            } else {
                                rgb(0x282828)
                            })
                            .when(remote_active, |s| s.justify_end())
                            .child(div().size(px(14.)).rounded_full().bg(if remote_active {
                                self.bg()
                            } else {
                                self.dim()
                            }))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                let cmp = &mut this.panel_state.diff.comparison;
                                if let Some(input) = &cmp.input {
                                    input.update(cx, |s, cx| s.focus(w, cx));
                                }
                                this.panel_state.diff.remembered_base = Some(switch_to.clone());
                                this.workspace(WorkspaceAction::Compare(switch_to.clone(), false));
                                cx.notify();
                            })),
                    );
                } else {
                    item = item.child(
                        self.with_hint(
                            row()
                                .id(("remote-only", i))
                                .child(icon("check").size(px(12.)).text_color(self.dim())),
                            format!("remote-only-{i}"),
                            "Remote only".to_owned(),
                            false,
                            cx,
                        ),
                    );
                }
            }
            list = list.child(item);
        }
        col()
            .text_size(px(14.))
            .line_height(px(20.))
            .child(
                row()
                    .mx(px(12.))
                    .mt(px(4.))
                    .h(px(38.))
                    .gap(px(4.))
                    .border_b_1()
                    .border_color(accent)
                    .child(icon("search").size(px(16.)).text_color(self.dim()))
                    .child(
                        Input::new(input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .px_0()
                            .text_size(px(14.))
                            .w_full()
                            .aria_label("Search refs"),
                    ),
            )
            .child(
                row()
                    .h(px(30.))
                    .pl(px(36.))
                    .pr(px(26.))
                    .border_b_1()
                    .border_color(self.over())
                    .font_weight(weight())
                    .text_color(self.dim())
                    .text_size(px(10.))
                    .child("BRANCH")
                    .child(spacer())
                    .child("REMOTE"),
            )
            .child(list)
    }
}
