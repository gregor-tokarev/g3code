use super::*;
use kit::component::input::{TextDecoration, TextDecorationCollection};
use regex::{Regex, RegexBuilder};
use std::ops::Range;

const MAX_FILE_BYTES: usize = 2_000_000;

pub(super) struct Finder {
    editor: Entity<EditorState>,
    input: Entity<InputState>,
    replacement: Entity<InputState>,
    highlights: TextDecorationCollection,
    matches: Vec<Range<usize>>,
    current: Option<usize>,
    expanded: bool,
    case_sensitive: bool,
    whole: bool,
    regex: bool,
}

#[derive(Clone, Copy)]
enum Find {
    Toggle,
    Case,
    Word,
    Regex,
    Previous,
    Next,
    Replace,
    All,
    Close,
}

impl Finder {
    fn pattern(&self, cx: &App) -> Option<Regex> {
        let query = self.input.read(cx).value();
        if query.is_empty() {
            return None;
        }
        let mut source = if self.regex {
            query.to_string()
        } else {
            regex::escape(&query)
        };
        if self.whole {
            source = format!(r"\b(?:{source})\b");
        }
        RegexBuilder::new(&source)
            .multi_line(true)
            .case_insensitive(!self.case_sensitive)
            .build()
            .ok()
    }

    fn selected(&self) -> Option<&Range<usize>> {
        self.current.and_then(|i| self.matches.get(i))
    }

    fn search(&mut self, anchor: Option<usize>, cx: &mut App) {
        self.matches.clear();
        if let Some(pattern) = self.pattern(cx) {
            let content = self.editor.read(cx).value();
            self.matches.extend(
                pattern
                    .find_iter(&content)
                    .filter(|m| !m.is_empty())
                    .map(|m| m.range()),
            );
        }
        self.current = anchor
            .filter(|_| !self.matches.is_empty())
            .map(|start| self.matches.iter().position(|m| m.end > start).unwrap_or(0));
        self.paint(cx);
    }

    fn paint(&self, cx: &mut App) {
        // A single-character query can have millions of hits. Keep all
        // offsets for navigation and replacement, but bound the number of
        // rendered spans around the current result.
        const MAX_MARKS: usize = 8192;
        let start = self
            .current
            .unwrap_or(0)
            .saturating_sub(MAX_MARKS / 2)
            .min(self.matches.len().saturating_sub(MAX_MARKS));
        let marks = self
            .matches
            .iter()
            .enumerate()
            .skip(start)
            .take(MAX_MARKS)
            .map(|(i, m)| {
                TextDecoration::new(
                    m.clone(),
                    HighlightStyle {
                        color: Some(rgb(0x000000).into()),
                        background_color: Some(
                            rgb(if Some(i) == self.current {
                                0x009fff
                            } else {
                                0xffff76
                            })
                            .into(),
                        ),
                        ..Default::default()
                    },
                )
            })
            .collect();
        self.highlights.set(marks, cx);
    }

    fn reveal(&self, cx: &mut App) {
        if let Some(m) = self.selected() {
            self.editor
                .update(cx, |s, cx| s.set_selected_range(m.start..m.start, cx));
        }
    }
    fn replace(&mut self, all: bool, window: &mut Window, cx: &mut App) -> Result<(), String> {
        let (Some(pattern), Some(selected)) = (
            self.pattern(cx),
            self.selected().or_else(|| self.matches.first()),
        ) else {
            return Ok(());
        };
        let text = self.editor.read(cx).value();
        let replacement = self.replacement.read(cx).value();
        let mut output = String::with_capacity(text.len());
        let mut start = 0;
        let mut cursor = None;
        // Match again against the current buffer, including surrounding text
        // for whole-word boundaries. Never replace stale character offsets.
        for captures in pattern.captures_iter(&text) {
            let m = captures.get(0).unwrap();
            if m.is_empty() || (!all && m.range() != *selected) {
                continue;
            }
            output.push_str(&text[start..m.start()]);
            if self.regex {
                captures.expand(&replacement, &mut output);
            } else {
                output.push_str(&replacement);
            }
            start = m.end();
            cursor.get_or_insert(output.len());
            if output.len() > MAX_FILE_BYTES {
                return Err("The replacement would exceed the editor’s size limit.".into());
            }
            if !all {
                break;
            }
        }
        let Some(cursor) = cursor else {
            return Ok(());
        };
        output.push_str(&text[start..]);
        if output.len() > MAX_FILE_BYTES {
            return Err("The replacement would exceed the editor’s size limit.".into());
        }
        self.editor.update(cx, |s, cx| {
            s.replace_all(output, window, cx);
            s.set_selected_range(cursor..cursor, cx);
        });
        self.search((!all).then_some(cursor), cx);
        Ok(())
    }
}

impl Workspace {
    pub(in crate::ui::panels) fn refresh_file_find(&mut self, cx: &mut Context<Self>) {
        if let Some(finder) = &mut self.panel_state.files.finder {
            // Undo may restore earlier matches without changing which one
            // the user was reviewing. After Replace all there is no active
            // match until the user navigates or edits the query.
            let anchor = finder.selected().map(|m| m.start);
            finder.search(anchor, cx);
        }
    }
    fn begin_file_find(
        &mut self,
        editor: Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = editor.read(cx).selected_range();
        let text = editor.read(cx).value();
        let mut span = selected.clone();
        if selected.is_empty() {
            let word = |c: char| c.is_alphanumeric() || c == '_';
            let left = text[..selected.start].trim_end_matches(word).len();
            let right = text.len() - text[selected.end..].trim_start_matches(word).len();
            span = left..right;
        }
        let initial = text
            .get(span)
            .filter(|s| !s.contains(['\r', '\n']))
            .unwrap_or("");
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Find")
                .default_value(initial.to_owned())
        });
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder("Replace"));
        let highlights = editor.update(cx, |s, cx| {
            s.set_selection_focus(Some(input.read(cx).focus_handle(cx)), cx);
            s.create_decorations_collection(Vec::new(), cx)
        });
        // Leaving a thread may drop the finder without closing its editor.
        let clear = highlights.clone();
        cx.observe_release(&input, move |_, _, cx| clear.clear(cx))
            .detach();
        cx.subscribe(&input, |this, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(f) = &mut this.panel_state.files.finder
                && f.input == field
            {
                f.search(Some(f.editor.read(cx).cursor()), cx);
                f.reveal(cx);
                cx.notify();
            }
        })
        .detach();
        let mut finder = Finder {
            editor,
            input,
            replacement,
            highlights,
            matches: Vec::new(),
            current: None,
            expanded: false,
            case_sensitive: false,
            whole: false,
            regex: false,
        };
        finder.search(Some(selected.start), cx);
        finder.input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.panel_state.files.finder = Some(finder);
        cx.notify();
    }
    fn file_find_action(&mut self, action: Find, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(action, Find::Toggle | Find::Replace | Find::All)
            && !self
                .selected
                .and_then(|id| self.docs.get(&id))
                .is_some_and(|doc| self.can_edit_document(doc))
        {
            return;
        }
        let Some(f) = &mut self.panel_state.files.finder else {
            return;
        };
        match action {
            Find::Close => {
                f.highlights.clear(cx);
                f.editor.update(cx, |s, cx| s.focus(window, cx));
                self.panel_state.files.finder = None;
            }
            Find::Toggle => {
                f.expanded = !f.expanded;
                let input = if f.expanded { &f.replacement } else { &f.input };
                input.update(cx, |s, cx| s.focus(window, cx));
            }
            Find::Previous | Find::Next if !f.matches.is_empty() => {
                let n = f.matches.len();
                f.current = Some(if matches!(action, Find::Next) {
                    f.current.map_or(0, |i| (i + 1) % n)
                } else {
                    (f.current.unwrap_or(0) + n - 1) % n
                });
                f.paint(cx);
                f.reveal(cx);
            }
            Find::Case | Find::Word | Find::Regex => {
                let flag = match action {
                    Find::Case => &mut f.case_sensitive,
                    Find::Word => &mut f.whole,
                    _ => &mut f.regex,
                };
                *flag = !*flag;
                let anchor = f.selected().map_or(0, |m| m.start);
                f.search(Some(anchor), cx);
                f.reveal(cx);
            }
            Find::Replace | Find::All => {
                if let Some(id) = self.selected
                    && let Some(doc) = self.docs.get(&id)
                    && doc.editor == f.editor
                    && doc.review.is_none()
                {
                    if let Err(message) = f.replace(matches!(action, Find::All), window, cx) {
                        self.toast = Some(message);
                    } else if doc.dirty(cx) {
                        f.input.update(cx, |s, cx| s.focus(window, cx));
                        doc.refresh_syntax(cx);
                        self.file_edited(id, cx);
                    }
                }
            }
            _ => {}
        }
        cx.notify();
    }
    pub(super) fn file_find_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let find = matches!(
            self.shortcut(k, window, cx),
            Some(Act::Menu(Menu::FindHere))
        );
        let state = &self.panel_state.files;
        if find
            && let Some(search) = &state.search
            && (search.read(cx).focus_handle(cx).is_focused(window)
                || state
                    .tree_focus
                    .as_ref()
                    .is_some_and(|h| h.is_focused(window)))
        {
            search.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
            return true;
        }
        let Some(doc) = self.selected.and_then(|id| self.docs.get(&id)) else {
            return false;
        };
        if self.panel != Some(Panel::Document) || state.preview || doc.review.is_some() {
            return false;
        }
        let editor = doc.editor.read(cx).focus_handle(cx).is_focused(window);
        let Some(f) = &state.finder else {
            if find && editor {
                self.begin_file_find(doc.editor.clone(), window, cx);
                return true;
            }
            return false;
        };
        let query = f.input.read(cx).focus_handle(cx).is_focused(window);
        let replace = f.replacement.read(cx).focus_handle(cx).is_focused(window);
        if !query && !replace && !editor {
            return false;
        }
        if find {
            f.input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        } else if k.key == "escape" {
            self.file_find_action(Find::Close, window, cx);
        } else if (query || replace) && k.key == "enter" {
            let action = if replace {
                Find::Replace
            } else if k.modifiers.shift {
                Find::Previous
            } else {
                Find::Next
            };
            self.file_find_action(action, window, cx);
        } else if (query || replace) && k.key == "tab" && f.expanded && self.can_edit_document(doc)
        {
            let dest = if replace { &f.input } else { &f.replacement };
            dest.update(cx, |s, cx| s.focus(window, cx));
        } else {
            return false;
        }
        true
    }

    pub(super) fn file_find_panel(
        &self,
        doc: &Document,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let f = self.panel_state.files.finder.as_ref()?;
        if doc.review.is_some() || doc.editor != f.editor {
            return None;
        }
        let dark = !self.state.options.light;
        let small = width < 374.;
        let count = f.matches.len();
        let label = if f.input.read(cx).value().is_empty() {
            String::new()
        } else if count == 0 {
            "No results".into()
        } else if let Some(i) = f.current {
            format!("{} of {count}", i + 1)
        } else if count == 1 {
            "1 result".into()
        } else {
            format!("{count} results")
        };
        let control = |id: &'static str, label: &'static str, action: Find, enabled: bool| {
            let over = self.over();
            row()
                .id(id)
                .aria_label(label)
                .size(px(24.))
                .flex_none()
                .justify_center()
                .rounded(px(5.))
                .text_color(self.dim())
                .when(!enabled, |s| s.opacity(0.4))
                .when(enabled, |s| {
                    s.cursor_pointer()
                        .hover(move |s| s.bg(over))
                        .on_mouse_down(MouseButton::Left, |_, w, cx| {
                            cx.stop_propagation();
                            w.prevent_default();
                        })
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.file_find_action(action, w, cx)
                        }))
                        .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
                })
        };
        let glyph = |name| icon(name).size(px(14.)).text_color(self.dim());
        let mut options = row().flex_none().pr(px(3.));
        for (id, label, mark, action, enabled) in [
            (
                "source-case",
                "Match case",
                "Aa",
                Find::Case,
                f.case_sensitive,
            ),
            ("source-word", "Match whole word", "ab", Find::Word, f.whole),
            (
                "source-regex",
                "Use regular expression",
                ".*",
                Find::Regex,
                f.regex,
            ),
        ] {
            let color = if enabled { rgb(0x009fff) } else { self.dim() };
            options = options.child(
                control(id, label, action, true)
                    .size(px(20.))
                    .text_size(px(10.))
                    .text_color(color)
                    .child(
                        div()
                            .line_height(px(11.))
                            .when(matches!(action, Find::Word), |s| {
                                s.border_b_1().border_color(color)
                            })
                            .child(mark),
                    ),
            );
        }
        let field = |input: &Entity<InputState>| {
            let focus = input.read(cx).focus_handle(cx).is_focused(window);
            row()
                .flex_1()
                .min_w_0()
                .h(px(28.))
                .overflow_hidden()
                .rounded(px(6.))
                .border_1()
                .border_color(if focus { rgb(0x009fff) } else { self.over() })
                .bg(if dark { rgb(0x101010) } else { self.bg() })
                .child(
                    Input::new(input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .text_size(px(12.))
                        .px(px(7.))
                        .flex_1()
                        .min_w_0(),
                )
        };
        let editable = self.can_edit_document(doc);
        let expanded = f.expanded && editable;
        let toggle = control("source-expand", "Toggle replace", Find::Toggle, editable).child(
            glyph(if expanded {
                "chevron-down"
            } else {
                "chevron-right"
            }),
        );
        let counter = div()
            .text_color(self.dim())
            .text_size(px(12.))
            .flex_none()
            .mx(px(6.))
            .min_w(px(43.))
            .child(label);
        let navigation = row()
            .flex_none()
            .child(
                control("source-prev", "Previous match", Find::Previous, count > 0)
                    .child(glyph("arrow-up")),
            )
            .child(
                control("source-next", "Next match", Find::Next, count > 0)
                    .child(glyph("arrow-down")),
            );
        let edits = row()
            .flex_none()
            .child(
                control("source-replace", "Replace", Find::Replace, count > 0)
                    .child(glyph("corner-down-left")),
            )
            .child(
                control("source-all", "Replace all", Find::All, count > 0).child(glyph("repeat")),
            );
        let mut top = row()
            .w_full()
            .flex_none()
            .child(toggle)
            .child(field(&f.input).child(options));
        let mut replacement = row()
            .w_full()
            .flex_none()
            .pl(px(24.))
            .child(field(&f.replacement));
        let mut bottom = row().w_full().flex_none().pl(px(24.));
        if small {
            bottom = bottom
                .child(navigation)
                .child(counter)
                .child(div().flex_1());
            if expanded {
                bottom = bottom.child(edits);
            }
        } else {
            top = top.child(counter).child(navigation);
            replacement = replacement.pr(px(54.)).child(edits);
        }
        let close = control("source-close", "Close", Find::Close, true)
            .absolute()
            .top(px(-10.))
            .right(px(-10.))
            .size(px(20.))
            .rounded_full()
            .bg(rgb(0x838383))
            .child(icon("x").size(px(13.)).text_color(rgb(0x161616)));
        Some(
            col()
                .absolute()
                .occlude()
                .top(px(16.))
                .right(px(if small { 12. } else { 16. }))
                .w(px(if small {
                    width - 24.
                } else if count == 0 {
                    348.
                } else {
                    340.
                }))
                .rounded(px(9.))
                .border_1()
                .border_color(if dark { rgb(0x414141) } else { self.edge() })
                .bg(if dark { rgb(0x191919) } else { self.bg() })
                .shadow_lg()
                .gap(px(4.))
                .p(px(4.))
                .when(small, |s| s.p(px(10.)))
                .child(top)
                .when(expanded, |s| s.child(replacement))
                .when(small, |s| s.child(bottom))
                .child(close)
                .into_any_element(),
        )
    }
}
