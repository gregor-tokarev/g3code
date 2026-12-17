use super::*;

// These IDs are shared between the context menu and Appearance.
pub(super) const ITEMS: &[(&str, &str, bool)] = &[
    ("environment", "Environment and worktree", true),
    ("openIn", "Open in editor", true),
    ("scripts", "Project scripts", true),
    ("branch", "Branch and pull request", true),
    ("gitActions", "Git actions", true),
    ("changes", "Changes", true),
    ("servers", "Servers", true),
    ("automations", "Automations", true),
    ("lineage", "Lineage", true),
    ("sideChats", "Side chats", true),
    ("tasks", "Agent tasks", false),
    ("usage", "Usage limits", false),
    ("context", "Context window", false),
    ("machineLoad", "Machine load", false),
];

impl Workspace {
    pub(in crate::ui) fn detail_enabled(&self, id: &str) -> bool {
        let default = ITEMS.iter().any(|&(key, _, on)| key == id && on);
        self.pref_on(&format!("details.{id}"), default)
    }

    pub(super) fn change_detail(&mut self, id: &str) {
        if id == "reset" {
            self.state
                .options
                .preferences
                .retain(|key, _| !key.starts_with("details."));
        } else if let Some(&(_, _, default)) = ITEMS.iter().find(|&&(key, _, _)| key == id) {
            let key = format!("details.{id}");
            let on = !self.detail_enabled(id);
            if on == default {
                self.state.options.preferences.remove(&key);
            } else {
                self.state.options.preferences.insert(key, on.to_string());
            }
        } else {
            return;
        }
        self.save_settings();
    }

    pub(in crate::ui) fn detail_items(&self, cx: &Context<Self>) -> Stateful<Div> {
        let card = self.settings.is_none();
        let phone = !card && self.preferences.phone;
        let edge = if card && !self.state.options.light {
            self.scheme_color("edge", rgb(0x252525))
        } else {
            self.edge()
        };
        let mut items = col()
            .id("thread-visibility-items")
            .occlude()
            .w(px(if phone { 262. } else { 232. }))
            .max_h(px(if card {
                468.
            } else {
                self.preferences.tall_popup_height
            }))
            .track_scroll(&self.preferences.details_scroll)
            .overflow_y_scroll()
            .p(px(4.))
            .bg(if card {
                self.dropdown_glass(self.surface())
            } else {
                self.settings_menu_glass(self.scheme_color("outline-fill", self.surface()))
            })
            .text_color(self.fg())
            .border_1()
            .border_color(edge)
            .rounded(px(8.))
            .shadow_lg()
            .child(
                muted_label("Show in thread details")
                    .px(px(8.))
                    .py(px(if card { 6. } else { 5.5 })),
            );
        let selected = self
            .preferences
            .picker
            .as_ref()
            .filter(|p| p.key == "thread-details" && self.preferences.details_keyboard)
            .map(|p| p.index);
        for (i, &(id, label, _)) in ITEMS.iter().enumerate() {
            items = items.child(
                self.settings_click(format!("detail-{id}"), cx, move |this, _, _| {
                    this.change_detail(id)
                })
                .px(px(8.))
                .gap(px(8.))
                .when(phone, |s| s.h(px(32.)).text_size(px(16.)))
                .justify_start()
                .rounded(px(5.))
                .font_weight(FontWeight::NORMAL)
                .when(selected == Some(i), |s| s.bg(self.over()))
                .child(
                    icon("check")
                        .size(px(16.))
                        .text_color(self.fg())
                        .when(!self.detail_enabled(id), |s| s.opacity(0.)),
                )
                .child(label),
            );
        }
        let modified = self.details_customized();
        items
            .child(div().flex_none().h(px(1.)).bg(edge).my(px(4.)).mx(px(8.)))
            .child(
                self.settings_click("reset-thread-visibility", cx, move |this, _, _| {
                    if modified {
                        this.change_detail("reset")
                    }
                })
                .px(px(8.))
                .font_weight(FontWeight::NORMAL)
                .justify_start()
                .when(phone, |s| s.h(px(32.)).text_size(px(16.)))
                .when(selected == Some(ITEMS.len()), |s| s.bg(self.over()))
                .when(!modified, |s| s.opacity(0.55).cursor_default())
                .child("Reset to default"),
            )
    }

    pub(super) fn details_customized(&self) -> bool {
        self.state.options.preferences.contains_key("details.order")
            || ITEMS
                .iter()
                .any(|&(id, _, on)| self.detail_enabled(id) != on)
    }

    pub(super) fn detail_setting(&self, cx: &Context<Self>) -> Div {
        let reset = self.details_customized().then(|| {
            self.settings_click("reset-details", cx, |this, _, _| {
                this.change_detail("reset")
            })
            .size(px(20.))
            .aria_label("Reset thread details to default")
            .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
        });
        self.settings_row_with_reset(
            "Thread details",
            "Choose what the thread details card shows. On the card, right-click for this list or drag an item to move it.",
            self.detail_picker(cx),
            reset,
        )
    }

    fn detail_picker(&self, cx: &Context<Self>) -> Div {
        let enabled = ITEMS
            .iter()
            .filter(|&&(id, _, _)| self.detail_enabled(id))
            .count();
        let open = self
            .preferences
            .picker
            .as_ref()
            .is_some_and(|p| p.key == "thread-details");
        let phone = self.preferences.phone;
        let height = if phone { 32. } else { 28. };
        let metrics = std::rc::Rc::new(std::cell::Cell::<Bounds<Pixels>>::default());
        let trigger = metrics.clone();
        let toggle = move |this: &mut Self, w: &mut Window, cx: &mut Context<Self>, up: bool| {
            if open {
                this.preferences.picker = None;
                return;
            }
            let bounds = trigger.get();
            let above = unscale_px(bounds.top());
            let below = unscale_px(w.viewport_size().height - bounds.bottom());
            let full_height = if phone { 528. } else { 468. };
            this.preferences.picker_above = below < full_height + 8. && above > below;
            let room = if this.preferences.picker_above {
                above
            } else {
                below
            };
            this.preferences.tall_popup_height = (room - 8.).max(64.);
            this.preferences.details_scroll = ScrollHandle::new();
            this.preferences.details_keyboard = w.last_input_was_keyboard();
            let index = if up {
                ITEMS.len() - usize::from(!this.details_customized())
            } else {
                0
            };
            if up {
                this.preferences
                    .details_scroll
                    .scroll_to_item(index + 1 + usize::from(index == ITEMS.len()));
            }
            this.preferences.picker = Some(Picker {
                key: "thread-details",
                index,
                typing: None,
                options: ITEMS
                    .iter()
                    .map(|&(id, _, _)| id.to_owned())
                    .chain(["reset".to_owned()])
                    .collect(),
            });
            cx.notify();
        };
        let click = toggle.clone();
        let button = self
            .settings_button("show-detail-options", cx, move |this, w, cx| {
                click(this, w, cx, false)
            })
            .when(!open, |s| {
                s.on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                    let key = e.keystroke.key.as_str();
                    if matches!(key, "up" | "down") {
                        toggle(this, w, cx, key == "up");
                        cx.stop_propagation();
                    }
                }))
            })
            .w_full()
            .h_full()
            .when(phone, |s| s.text_size(px(16.)))
            .justify_between()
            .bg(self.scheme_color("outline-fill", self.outline_fill()))
            .font_weight(weight())
            .child(chat::capture_bounds(&metrics))
            .child(format!("{enabled} of {} on", ITEMS.len()))
            .child(icon("chevron-down").size(px(14.)).text_color(self.dim()));
        let above = self.preferences.picker_above;
        div()
            .relative()
            .flex_none()
            .w(px(if phone {
                self.preferences.row_width
            } else {
                160.
            }))
            .h(px(height))
            .child(button)
            .when(open, |s| {
                let menu = div()
                    .relative()
                    .child(self.detail_items(cx))
                    .child(settings_scrollbar(&self.preferences.details_scroll))
                    .on_mouse_down_out(cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        if !metrics.get().contains(&e.position) {
                            this.preferences.picker = None;
                            cx.notify();
                        }
                    }));
                let popup = anchored()
                    .position_mode(AnchoredPositionMode::Local)
                    .anchor(if above {
                        Anchor::BottomRight
                    } else {
                        Anchor::TopRight
                    })
                    .snap_to_window_with_margin(px(4.))
                    .child(menu);
                let offset = if above { -4. } else { height + 4. };
                s.child(
                    deferred(div().absolute().top(px(offset)).right_0().child(popup)).priority(4),
                )
            })
    }
}
