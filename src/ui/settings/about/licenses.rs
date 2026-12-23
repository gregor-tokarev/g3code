use super::*;
use kit::base::{SelectableText, TextSelectionHandle};
use std::sync::LazyLock;

const SEARCH: &str = "license-search";

#[derive(serde::Deserialize)]
struct Notice {
    name: String,
    version: String,
    license: String,
    bundles: String,
    source: String,
    text: String,
}

static NOTICES: LazyLock<Vec<Notice>> = LazyLock::new(|| {
    // Run refresh_notices.py when a direct dependency in Cargo.lock changes.
    let mut notices: Vec<Notice> =
        serde_json::from_str(include_str!("crates.json")).expect("bundled crate notices");
    // LICENSE holds our own terms first, then the upstream MIT license.
    let (own, upstream) = include_str!("../../../../LICENSE")
        .split_once("Upstream T3 Code license")
        .expect("upstream section in LICENSE");
    for (name, license, bundles, source, text) in [
        (
            "G3 Code",
            "MITNC-1.0",
            "Desktop, Server",
            "https://github.com/gregor-tokarev/g3code",
            own.trim_end(),
        ),
        (
            "Inter",
            "OFL-1.1",
            "Assets",
            "https://github.com/rsms/inter",
            include_str!("../../../../assets/Inter-LICENSE.txt"),
        ),
        (
            "LiteLLM model prices",
            "MIT",
            "Desktop, Server",
            "https://github.com/BerriAI/litellm/blob/main/model_prices_and_context_window.json",
            include_str!("../../../../assets/files/LiteLLM-LICENSE.txt"),
        ),
        (
            "Lucide",
            "ISC and MIT",
            "Assets",
            "https://github.com/lucide-icons/lucide",
            include_str!("../../../../assets/files/Lucide-LICENSE.txt"),
        ),
        (
            "Pierre",
            "Apache-2.0",
            "Assets",
            "https://github.com/pierrecomputer/pierre",
            concat!(
                include_str!("../../../../assets/files/Pierre-LICENSE.md"),
                "\n\n",
                include_str!("../../../../assets/files/Pierre-NOTICE.md")
            ),
        ),
        (
            "T3 Code",
            "MIT",
            "Desktop, Server",
            "https://github.com/pingdotgg/t3code",
            upstream.trim_start_matches(['-', '\r', '\n']),
        ),
    ] {
        notices.push(Notice {
            name: name.into(),
            version: String::new(),
            license: license.into(),
            bundles: bundles.into(),
            source: source.into(),
            text: text.into(),
        });
    }
    notices.sort_by_cached_key(|n| n.name.to_lowercase());
    notices
});

// The query and the expanded notice belong to this visit. Opening either
// scope menu must leave both in place, even when the field loses focus.
struct LicensePage {
    search: Entity<InputState>,
    search_button: FocusHandle,
    expanded: Option<ExpandedNotice>,
    controls: Vec<[FocusHandle; 2]>,
    last_focus: std::cell::Cell<Option<FocusHandle>>,
}

struct ExpandedNotice {
    index: usize,
    selection: TextSelectionHandle,
    _refresh: gpui::Subscription,
}

impl LicensePage {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search licenses"));
        cx.subscribe_in(&search, window, |_, field, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::Focus) && w.last_input_was_keyboard() {
                field.update(cx, |input, cx| input.select_all(w, cx));
            }
            cx.notify();
        })
        .detach();
        Self {
            search,
            search_button: cx.focus_handle().tab_stop(true),
            expanded: None,
            controls: NOTICES
                .iter()
                .map(|_| std::array::from_fn(|_| cx.focus_handle().tab_stop(true)))
                .collect(),
            last_focus: Default::default(),
        }
    }
}

impl Workspace {
    pub(in crate::ui::settings) fn close_license_search(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(field) = self.preferences.inputs.get(SEARCH) else {
            return false;
        };
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let has_query = !field.read(cx).value().is_empty();
        if !focused && !has_query {
            return false;
        }
        if focused {
            self.focus.focus(window, cx);
        }
        if has_query {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
        true
    }

    pub(in crate::ui::settings::pages) fn licenses_preferences(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let page = window.use_keyed_state("license-page", cx, LicensePage::new);
        let state = page.read(cx);
        let field = state.search.clone();
        self.preferences.inputs.insert(SEARCH, field.clone());
        let narrow = window.viewport_size().width < px(640.);
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let accent = self.settings_accent();
        let query = field.read(cx).value().to_lowercase();
        let searching = focused || !query.is_empty();
        let focus = window.focused(cx);
        let reveal =
            state.last_focus.replace(focus.clone()) != focus && window.last_input_was_keyboard();
        let mut card = self.settings_card().overflow_hidden();
        let keyboard = self.preferences.nav_focus.as_ref();
        let mut count = 0;
        self.preferences.license_selection = None;
        for (index, entry) in NOTICES.iter().enumerate() {
            if !query.is_empty() {
                let terms = format!(
                    "{} {} {} {}",
                    entry.name, entry.version, entry.license, entry.bundles
                )
                .to_lowercase();
                if !query.split_whitespace().all(|term| terms.contains(term)) {
                    continue;
                }
            }
            count += 1;
            let expanded = state
                .expanded
                .as_ref()
                .filter(|notice| notice.index == index);
            let open = expanded.is_some();
            let selected = page.clone();
            let [toggle, link] = &state.controls[index];
            let disclosure = self
                .settings_control(format!("notice-{index}"), cx, move |_, w, cx| {
                    selected.update(cx, |state, cx| {
                        state.expanded = (!open).then(|| {
                            let selection = TextSelectionHandle::new(entry.text.as_str(), cx);
                            ExpandedNotice {
                                index,
                                _refresh: selection.refresh_window_on_change(w, cx),
                                selection,
                            }
                        });
                        state.last_focus.take();
                    });
                })
                .aria_label(entry.name.as_str())
                .track_focus(toggle)
                .rounded(px(4.))
                .justify_start()
                .flex_1()
                .min_w_0()
                .m(px(1.))
                .h(px(if narrow { 38. } else { 34. }))
                .gap(px(10.))
                .px(px(if narrow { 11. } else { 15. }))
                .when(keyboard == Some(toggle), |s| {
                    s.border_2()
                        .border_color(accent.opacity(0.5))
                        .px(px(if narrow { 9. } else { 13. }))
                })
                .child(
                    icon(if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    })
                    .size(px(14.))
                    .text_color(self.dim()),
                )
                .child(
                    row()
                        .min_w_0()
                        .flex_1()
                        .gap(px(8.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .when(narrow, |s| s.text_size(px(16.)))
                                .child(self.settings_literal(entry.name.as_str())),
                        )
                        .when(!entry.version.is_empty(), |s| {
                            s.child(
                                small()
                                    .flex_none()
                                    .text_color(self.dim())
                                    .font_weight(FontWeight::NORMAL)
                                    .font_family(self.code_font().to_owned())
                                    .relative()
                                    .top(px(if narrow { 2. } else { 1. }))
                                    .child(self.settings_literal(entry.version.as_str())),
                            )
                        }),
                )
                .child(
                    small()
                        .flex_none()
                        .max_w(relative(0.42))
                        .truncate()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(self.dim())
                        .child(
                            self.settings_literal(format!("{} · {}", entry.license, entry.bundles)),
                        ),
                );
            let source = self
                .settings_click(format!("source-{index}"), cx, move |_, _, cx| {
                    cx.open_url(&entry.source)
                })
                .size(px(20.))
                .mr(px(if narrow { 12. } else { 16. }))
                .aria_label(format!("View project source for {}", entry.name))
                .track_focus(link)
                .rounded(px(4.))
                .when(keyboard == Some(link), |s| {
                    s.shadow(self.inset_focus_ring(2.))
                })
                .tooltip(|w, cx| Tooltip::new("Project source").build(w, cx))
                .child(icon("external-link").size(px(12.)).text_color(self.dim()));
            let hover = self.scheme_color(
                "surface",
                rgb(if self.state.options.light {
                    0xfcfcfc
                } else {
                    0x0a0a0a
                }),
            );
            card = card.child(
                row()
                    .flex_none()
                    .hover(move |s| s.bg(hover))
                    // Tab can cross a notice much taller than the viewport.
                    // Only reveal on focus change so the reader can scroll freely.
                    .when(
                        reveal && (toggle.is_focused(window) || link.is_focused(window)),
                        |row| self.reveal_settings_control(row, false),
                    )
                    .child(disclosure)
                    .child(source),
            );
            if let Some(notice) = expanded {
                self.preferences.license_selection = Some(notice.selection.clone());
                card = card.child(
                    small()
                        // The upstream notice uses a 76ch measure with 40px side padding.
                        .max_w(px(76. * 7.2 + 80.))
                        .px(px(if narrow { 36. } else { 40. }))
                        .pt(px(4.))
                        .pb(px(16.))
                        .line_height(px(20.))
                        .font_family(self.code_font().to_owned())
                        .text_color(self.fg().opacity(0.8))
                        .cursor_text()
                        .when_else(
                            self.preferences.selected_labels.is_some(),
                            |s| s.child(self.settings_literal(entry.text.as_str())),
                            |s| {
                                s.child(SelectableText::with_handle(
                                    ("license-text", index),
                                    notice.selection.clone(),
                                    entry.text.as_str(),
                                ))
                            },
                        ),
                );
            }
        }
        if count == 0 {
            card = card.child(
                row()
                    .justify_center()
                    .py(px(32.))
                    .line_height(px(24.))
                    .text_color(self.dim())
                    .child(self.settings_text("No licenses match that search.")),
            );
        }
        let total = NOTICES.len();
        let mut action = row()
            .flex_none()
            .min_h(px(28.))
            .gap(px(if searching { 8. } else { 6. }))
            .when(!searching || !narrow, |s| {
                s.child(
                    small()
                        .flex_none()
                        .text_color(self.dim())
                        .child(self.settings_text(if count == total {
                            format!("{total} notices")
                        } else {
                            format!("{count} of {total}")
                        })),
                )
            });
        if searching {
            let height = px(if narrow { 32. } else { 28. });
            action = action.child(
                row()
                    .id("notice-search-field")
                    .w(px(if narrow { 144. } else { 176. }))
                    .flex_none()
                    .h(height)
                    .pl(px(8.))
                    .border_1()
                    .rounded(px(8.))
                    .border_color(if focused {
                        accent
                    } else {
                        self.scheme_color(
                            "edge",
                            rgb(if self.state.options.light {
                                0xd4d4d8
                            } else {
                                0x2a2a2a
                            }),
                        )
                    })
                    .bg(self.scheme_color(
                        "surface",
                        rgb(if self.state.options.light {
                            0xfcfcfc
                        } else {
                            0x090909
                        }),
                    ))
                    .shadow(self.settings_shadow())
                    .relative()
                    .when(focused, |s| {
                        s.child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(px(7.))
                                .border_2()
                                .border_color(accent.opacity(0.24)),
                        )
                    })
                    .on_mouse_down_out(cx.listener(move |this, _, w, cx| {
                        if focused {
                            this.focus.focus(w, cx);
                        }
                    }))
                    .child(icon("search").size(px(12.)).text_color(self.dim()))
                    .child(
                        Input::new(&field)
                            .aria_label("Search open-source licenses")
                            .appearance(false)
                            .bordered(false)
                            .ml(px(-5.))
                            .h(height - px(2.))
                            .when(narrow, |s| s.text_size(px(16.)))
                            .flex_1(),
                    )
                    .when(!query.is_empty(), |s| {
                        let clear_field = field.clone();
                        s.child(
                            self.settings_click("clear-license-search", cx, move |_, w, cx| {
                                clear_field.update(cx, |input, cx| {
                                    input.set_value("", w, cx);
                                    input.focus(w, cx);
                                });
                            })
                            .aria_label("Clear license search")
                            .size(px(20.))
                            .mr(px(4.))
                            .rounded(px(4.))
                            .child(icon("x").size(px(12.)).text_color(self.dim())),
                        )
                    }),
            );
        } else {
            let button = self
                .settings_click(SEARCH, cx, move |_, w, cx| {
                    field.update(cx, |input, cx| input.focus(w, cx));
                })
                .size(px(20.))
                .track_focus(&state.search_button)
                .rounded(px(4.))
                .aria_label("Search open-source licenses")
                .when(keyboard == Some(&state.search_button), |s| {
                    s.shadow(self.inset_focus_ring(2.))
                })
                .child(icon("search").size(px(12.)).text_color(self.dim()));
            action = action.child(self.usage_hint(
                button,
                SEARCH.into(),
                "Search licenses",
                keyboard == Some(&state.search_button),
                cx,
            ));
        }
        let title = "Third-party notices";
        let header = row()
            .px(self.settings_inset())
            .items_start()
            .justify_between()
            .flex_wrap()
            .flex_none()
            .gap_x(px(16.))
            .gap_y(px(4.))
            .child(self.settings_title(title).flex_none().line_height(px(28.)))
            .child(action);
        vec![
            col()
                .flex_none()
                .gap(px(10.))
                .child(self.settings_destination(header, title))
                .child(card),
        ]
    }
}
