use super::*;
use crate::ui::panels::{file_icon, specific_file_icon};
use kit::base::TextViewStyle;
use kit::base::text::TextView;
use kit::component::{
    scroll::{Scrollbar, ScrollbarMode},
    text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast},
};
use regex::Regex;
use std::{
    ops::Range,
    path::Path,
    sync::{Arc, LazyLock},
};

/// A fenced example has local wrap and copy controls. Its nested text view
/// keeps GPUI's syntax highlighter, selection and code font.
pub(in crate::ui) struct CodeExamples {
    pub(in crate::ui) chat: Option<reply::ChatSelection>,
    pub(in crate::ui) quote: Option<citation::Source>,
    pub(in crate::ui) owner: String,
    pub(in crate::ui) wrap: bool,
    pub(in crate::ui) math: bool,
    pub(in crate::ui) flash: bool,
    pub(in crate::ui) shell: Option<(WeakEntity<Workspace>, Id)>,
}

#[derive(Default)]
struct ExampleState {
    scroll: ScrollHandle,
    wrap: Option<bool>,
    copied: Option<std::time::Instant>,
    highlighter: Option<(HighlightKey, Arc<CodeHighlighter>)>,
    revealed: Option<Range<usize>>,
    cached_text: SharedString,
    longest_line: usize,
}

fn scroll_line(scroll: &ScrollHandle, direction: f32, window: &mut Window) {
    let mut offset = scroll.offset();
    offset.x = (offset.x - px(direction * 40.)).clamp(-scroll.max_offset().x, px(0.));
    scroll.set_offset(offset);
    window.refresh();
}

fn code_scrollbar(scroll: &ScrollHandle) -> Div {
    let end = px(10.);
    // The two arrow buttons shorten the track but must leave the distance
    // between the start and end of the code unchanged.
    let viewport = scroll.bounds().size.width;
    let track = viewport - end * 2.;
    let content = viewport + scroll.max_offset().x;
    // Size the thumb for the visible fraction of the full code area. The
    // scrollbar itself sees only the shorter track between the arrows.
    let inset = px(2.);
    let thumb = (track - inset * 2.) * (viewport / content) + inset * 2.;
    let arrow = |name, direction| {
        let scroll = scroll.clone();
        row()
            .id(name)
            .size(end)
            .flex_none()
            .justify_center()
            .text_color(rgba(0x88888833))
            .hover(|s| s.text_color(rgba(0x88888899)))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, _| scroll_line(&scroll, direction, window))
            .child(icon(name).size(px(8.)))
    };
    row()
        .w_full()
        .h(end)
        .child(arrow("chevron-left", -1.))
        .child(
            div().relative().h_full().flex_1().min_w_0().child(
                Scrollbar::horizontal(scroll)
                    .viewport_from_layout()
                    .scroll_size(size(track + scroll.max_offset().x, end))
                    .mode(ScrollbarMode::Always)
                    .styles(|styles| {
                        styles
                            .track(|s| s.width(px(10.)).bg(transparent_black()))
                            .thumb(|s| {
                                s.width(px(6.))
                                    .radius(px(4.))
                                    .inset(inset)
                                    .min_length(thumb.max(px(48.)))
                                    .bg(rgba(0x88888822))
                            })
                    }),
            ),
        )
        .child(arrow("chevron-right", 1.))
}

type CodeHighlighter =
    dyn Fn(&kit::base::text::CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync;

#[derive(Clone)]
struct HighlightKey {
    dark: bool,
    theme: Arc<kit::component::highlighter::HighlightTheme>,
    file: SharedString,
    selection: Option<Range<usize>>,
    quoted: Option<Range<usize>>,
    matches: Vec<(Range<usize>, bool)>,
}

// Keep syntax outside selections and search matches.
fn code_highlighter(key: HighlightKey, theme: &Theme) -> Arc<CodeHighlighter> {
    let colors = key.theme.clone();
    let foreground = if key.dark || cfg!(target_os = "linux") {
        gpui::white()
    } else {
        theme.foreground
    };
    Arc::new(move |block| {
        let text = block.code();
        let spans = source::spans(Path::new(key.file.as_ref()), &text);
        let mut styles: Vec<_> = spans
            .into_iter()
            .filter_map(|(range, name)| colors.style.syntax.style(name).map(|style| (range, style)))
            .collect();
        if key.matches.is_empty() && key.selection.is_none() {
            return styles;
        }
        let hits = key.matches.iter().map(|(range, active)| {
            let quoted = key
                .quoted
                .as_ref()
                .is_some_and(|q| q.start <= range.start && q.end >= range.end);
            let (foreground, background) = find::mark_colors(*active, quoted);
            (
                range,
                HighlightStyle {
                    color: Some(foreground.into()),
                    background_color: Some(background.into()),
                    ..Default::default()
                },
            )
        });
        let selection = key.selection.iter().map(|range| {
            (
                range,
                HighlightStyle {
                    color: Some(foreground),
                    ..Default::default()
                },
            )
        });
        for (range, style) in hits.chain(selection) {
            // A selection can split a string or span several tokens. Retain
            // the original style on both sides, including the end token.
            let first = styles.partition_point(|(span, _)| span.end <= range.start);
            let last = styles.partition_point(|(span, _)| span.start < range.end);
            let mut replacement: [Option<(Range<usize>, HighlightStyle)>; 3] = [None, None, None];
            if let Some((span, style)) = styles.get(first)
                && span.start < range.start
            {
                replacement[0] = Some((span.start..range.start, *style));
            }
            replacement[1] = Some((range.clone(), style));
            if first < last && styles[last - 1].0.end > range.end {
                let (span, style) = &styles[last - 1];
                replacement[2] = Some((range.end..span.end, *style));
            }
            styles.splice(first..last, replacement.into_iter().flatten());
        }
        styles
    })
}

struct Fence {
    lang: String,
    file: SharedString,
    title: Option<String>,
}

pub(super) fn caption(code: &markdown_ast::Code) -> Option<String> {
    let fence = Fence::new(code);
    if fence.title.is_some() {
        return fence.title;
    }
    specific_file_icon(Path::new(fence.file.as_ref()), 14., true)
        .is_none()
        .then_some(fence.lang)
}

pub(in crate::ui) fn code_file(lang: &str) -> String {
    let lang = lang.to_lowercase();
    let ext = match lang.as_str() {
        "dockerfile" => return "Dockerfile".into(),
        "bash" | "shell" | "shellscript" => "sh",
        "csharp" => "cs",
        "elixir" => "ex",
        "haskell" => "hs",
        "javascript" => "js",
        "kotlin" => "kt",
        "markdown" => "md",
        "plaintext" => "txt",
        "powershell" => "ps1",
        "python" => "py",
        "ruby" => "rb",
        "rust" => "rs",
        "typescript" => "ts",
        "yaml" => "yml",
        other => other,
    };
    format!("file.{ext}")
}

impl Fence {
    fn new(code: &markdown_ast::Code) -> Self {
        static LABEL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"(?i)(?:^|\s)(?:title|file(?:name)?)=(?:"([^"]+)"|'([^']+)'|(\S+))"#)
                .unwrap()
        });
        static PATH: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^[\w@][\w@./-]*\.[a-zA-Z0-9]+$").unwrap());
        let title = code.meta.as_ref().and_then(|meta| {
            LABEL
                .captures(meta)
                .and_then(|matches| {
                    matches
                        .iter()
                        .skip(1)
                        .flatten()
                        .next()
                        .map(|title| title.as_str())
                })
                .or_else(|| meta.split_whitespace().find(|word| PATH.is_match(word)))
        });
        let lang = code.lang.clone().unwrap_or_else(|| "text".into());
        let file = SharedString::from(code_file(&lang));
        Self {
            lang,
            file,
            title: title.map(String::from),
        }
    }

    // Only a fully visible, completed single line is eligible for an
    // explicit Run click. A partial command must never run during streaming.
    fn runnable(&self, node: &MarkdownNode) -> bool {
        static HIDDEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}]").unwrap());
        if !matches!(
            self.lang.as_str(),
            "sh" | "bash" | "zsh" | "fish" | "shell" | "powershell" | "pwsh"
        ) {
            return false;
        }
        let text = node.as_text();
        if HIDDEN.is_match(text) || text.trim().is_empty() || text.trim_end().ends_with('\\') {
            return false;
        }
        let mut lines = node.as_markdown().lines();
        let Some(first) = lines.next() else {
            return false;
        };
        let Some(marker @ (b'`' | b'~')) = first.bytes().next() else {
            return false;
        };
        let width = first.bytes().take_while(|&b| b == marker).count();
        let (Some(body), Some(end), None) = (lines.next(), lines.next(), lines.next()) else {
            return false;
        };
        let end = end.trim();
        width >= 3
            && end.len() >= width
            && end.bytes().all(|b| b == marker)
            && body.trim() == text.trim()
    }
}

impl MarkdownPlugin for CodeExamples {
    fn is_block(&self) -> bool {
        true
    }
    fn name(&self) -> &str {
        "preview-code"
    }
    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Code(code) = node else {
            return None;
        };
        if self.math && code.lang.as_deref() == Some("math") {
            return None;
        }
        let source = cx.node_source(node)?;
        Some(
            MarkdownNode::new(self.name().to_owned(), Fence::new(code))
                .text(code.value.clone())
                .markdown(source.to_owned()),
        )
    }
    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(chat) = &self.chat
            && let Some(range) = node.source_range()
        {
            chat.code_blocks.register(range);
        }
        let start = node.source_range().map_or(0, |r| r.start);
        // Highlight tags inserted earlier in the answer must not reset wrap,
        // horizontal scroll or copy feedback on this block.
        let original = self.chat.as_ref().map_or(start, |chat| {
            start - chat.inserted.partition_point(|&at| at < start)
        });
        let id = format!("example-{}-{original}", self.owner);
        let state = window.use_keyed_state(id.clone(), cx, |_, _| ExampleState::default());
        let wraps = self.chat.as_ref().and_then(|chat| chat.wraps.clone());
        let raw_text = node.as_text();
        let (wrap, copied, scroll, cached_match) = {
            let current = state.read(cx);
            let wrap = wraps
                .as_ref()
                .and_then(|all| all.read(cx).get(&original).copied())
                .or(current.wrap)
                .unwrap_or(self.wrap);
            let cached_match = (current.cached_text.as_ref() == raw_text)
                .then(|| (current.cached_text.clone(), current.longest_line));
            (
                wrap,
                current.copied.is_some(),
                current.scroll.clone(),
                cached_match,
            )
        };
        let toggle = state.clone();
        let info = node.data::<Fence>().expect("code fence");
        let shell = self.shell.as_ref().filter(|_| info.runnable(node)).cloned();
        let (copy_text, longest) = match cached_match {
            Some(pair) => pair,
            None => {
                let longest = raw_text
                    .lines()
                    .map(|l| {
                        l.chars()
                            .map(|c| if c == '\t' { 4 } else { 1 })
                            .sum::<usize>()
                    })
                    .max()
                    .unwrap_or(0);
                let cached = SharedString::from(raw_text.to_owned());
                state.update(cx, |s, _| {
                    s.cached_text = cached.clone();
                    s.longest_line = longest;
                });
                (cached, longest)
            }
        };
        let selected = self.chat.as_ref().is_some_and(|chat| chat.selected);
        let flash = self.chat.as_ref().and_then(|chat| chat.flash);
        let text_outline = window.use_keyed_state(format!("{id}-text-outline"), cx, |_, _| false);
        let quote = self.quote.as_ref().map(|source| citation::Source {
            code_outline: Some(text_outline.clone()),
            ..source.clone()
        });
        let (view, _) = reply::markdown_view(
            format!("{id}-source"),
            node.as_markdown(),
            selected.then(|| Theme::global(cx).selection).or(flash),
            quote
                .as_ref()
                .zip(self.chat.as_ref())
                .map(|(s, chat)| (s, start, &chat.inserted)),
            window,
            cx,
        );
        let mut code = TextView::new(&view);
        let mut matches = Vec::new();
        let mut mark_spans = Vec::new();
        if flash.is_some() && !selected {
            mark_spans = reply::reply_lines(node.as_markdown());
        }
        let mut active = None;
        if let Some(chat) = &self.chat
            && !chat.matches.is_empty()
        {
            let rendered = view.read(cx).rendered_text();
            let first = chat.matches.partition_point(|(span, _)| span.start < start);
            let end = start + node.as_markdown().len();
            for (span, current) in chat.matches[first..]
                .iter()
                .take_while(|(span, _)| span.start < end)
            {
                let source = span.start - start..span.end.min(end) - start;
                if let Some(range) = rendered.range_for_source(source.clone()) {
                    if *current {
                        active = Some(range.clone());
                    }
                    matches.push((range, *current));
                    if chat.matches.len() <= 256 {
                        mark_spans.push((source, *current));
                    }
                }
            }
            let workspace = chat.workspace.clone();
            code = code.on_reveal(move |line, window, cx| {
                if let Some(owner) = workspace.upgrade()
                    && owner.read(cx).finding_thread()
                {
                    find::reveal_match(&owner.read(cx).timeline, line, window);
                }
            });
        }
        if state.read(cx).revealed != active {
            if let Some(range) = &active {
                view.update(cx, |view, cx| {
                    let _ = view.reveal_range(range.clone(), cx);
                });
            }
            state.update(cx, |state, _| state.revealed = active);
        }
        let (body_focus, outlined) = local_focus(format!("{id}-body").into(), window, cx);
        // A pointer press focuses the inner TextView. It and the scrollable
        // body are a single Tab stop, including on the way back to Copy.
        let in_text = view.read(cx).focus_handle().is_focused(window);
        // Copying a pointer selection leaves its focus styling alone.
        // Navigating from inside the text outlines the whole scroll region.
        if !in_text && *text_outline.read(cx) {
            text_outline.update(cx, |show, _| *show = false);
        }
        let outlined = outlined || in_text && *text_outline.read(cx);
        let theme = Theme::global(cx);
        let dark = theme.is_dark();
        let selection = view
            .read(cx)
            .selected_source_range()
            .and_then(|range| view.read(cx).rendered_text().range_for_source(range));
        let selected_match = selection.as_ref().is_some_and(|range| {
            matches
                .iter()
                .any(|(hit, _)| hit.start <= range.start && hit.end >= range.end)
        });
        let code = if selected {
            // Use a single high-contrast foreground on the selection.
            code.code_block_highlighter(|_| Vec::new())
        } else {
            // Keep syntax colors synchronized with the workspace palette,
            // Find highlights, and active selections.
            let quoted = self
                .chat
                .as_ref()
                .filter(|_| !matches.is_empty())
                .and_then(|chat| chat.workspace.upgrade())
                .and_then(|owner| owner.read(cx).citations.pending_quote(&view))
                .and_then(|source| view.read(cx).rendered_text().range_for_source(source));
            let cached = state
                .read(cx)
                .highlighter
                .as_ref()
                .and_then(|(old, highlighter)| {
                    (old.dark == dark
                        && Arc::ptr_eq(&old.theme, &theme.highlight_theme)
                        && old.file == info.file
                        && old.selection == selection
                        && old.quoted == quoted
                        && old.matches == matches)
                        .then(|| highlighter.clone())
                });
            let highlighter = match cached {
                Some(highlighter) => highlighter,
                None => {
                    let key = HighlightKey {
                        dark,
                        theme: theme.highlight_theme.clone(),
                        file: info.file.clone(),
                        selection,
                        quoted,
                        matches,
                    };
                    let highlighter = code_highlighter(key.clone(), theme);
                    state.update(cx, |state, _| {
                        state.highlighter = Some((key, highlighter.clone()))
                    });
                    highlighter
                }
            };
            code.shared_code_block_highlighter(highlighter)
        };
        let theme = Theme::global(cx);
        let bg = rgb(if dark { 0x090909 } else { 0xfafafa });
        let hover = rgb(if dark { 0x111111 } else { 0xf4f4f5 });
        let active = if dark {
            theme.foreground
        } else {
            rgb(0x18181b).into()
        };
        let font_size = theme.mono_font_size;
        let font_id = cx
            .text_system()
            .resolve_font(&font(theme.mono_font_family.clone()));
        let advance = cx
            .text_system()
            .advance(font_id, font_size, 'M')
            .map_or(font_size * 0.6, |size| size.width);
        let scrollbar = !wrap && scroll.max_offset().x > px(0.);
        let run = shell.map(|(view, thread)| (view, thread, copy_text.clone()));
        let label = if dark {
            theme.muted_foreground
        } else {
            rgb(0x71717b).into()
        };
        let size = if window.viewport_size().width < px(640.) {
            28.
        } else {
            24.
        };
        let action = move |name: &'static str| {
            row()
                .id(name)
                .size(px(size))
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
        };
        let code_action = move |button, name, title| {
            let enabled = name == "text-wrap" && wrap;
            ChatAction {
                button,
                label: title,
                focus: ActionFocus::Code(ActionIcon {
                    name,
                    color: if enabled {
                        active
                    } else if dark {
                        rgb(0x969696).into()
                    } else {
                        label
                    },
                    active,
                    hover: if enabled {
                        if dark { rgb(0x0e0e0e) } else { bg }
                    } else {
                        hover
                    },
                }),
            }
        };
        let header = row()
            .min_w_0()
            .gap(px(6.))
            .text_color(if dark { rgb(0xb7b7b7) } else { rgb(0x5b5b5d) })
            .font_family(theme.mono_font_family.clone())
            .text_size(px(11.))
            .line_height(px(16.));
        let caption = |text: &str| {
            div()
                .min_w_0()
                .truncate()
                .line_height(px(12.))
                .when_some(flash, |s, shade| s.bg(shade))
                .child(text.to_owned())
        };
        let header = if let Some(title) = &info.title {
            header
                .child(file_icon(Path::new(title), 14., dark))
                .child(caption(title))
        } else if let Some(icon) = specific_file_icon(Path::new(info.file.as_ref()), 14., dark) {
            let name = info.lang.clone();
            header.child(
                icon.id("language")
                    .aria_label(format!("Language: {name}"))
                    .map(|s| action_hint(s, name)),
            )
        } else {
            header.child(caption(&info.lang))
        };
        let (left, top) = if self.chat.is_some() {
            (14., 14.)
        } else {
            (15., 13.)
        };
        let right = px(15.);
        let width = advance * longest as f32 + px(left + 2.) + right;
        // GPUI counts the final space when deciding where to break a line.
        // Let that space fall in the right padding like the desktop renderer.
        let right = if wrap {
            (right - advance).max(px(0.))
        } else {
            right
        };
        let code = code
            .selectable(true)
            .style(
                TextViewStyle::default()
                    .with_foreground(if selected && dark {
                        gpui::white()
                    } else if !selected && self.chat.is_some() {
                        window.text_style().color
                    } else {
                        theme.foreground
                    })
                    .with_dark(dark)
                    .with_code_background(bg.into())
                    .with_selection(if selected_match {
                        find::selected_mark_color().into()
                    } else if cfg!(target_os = "linux") && !dark {
                        rgb(0x3367d1).into()
                    } else {
                        theme.selection
                    })
                    .with_code_block(
                        StyleRefinement::default()
                            .border_0()
                            .pl(px(left))
                            .pr(right)
                            .pt(px(top))
                            .pb(px(26. - top))
                            .font_family(theme.mono_font_family.clone())
                            .text_size(font_size)
                            .line_height(font_size * 1.375),
                    ),
            )
            .code_block_actions(|_, _, _| div());
        col()
            .id(id)
            .when_some(self.chat.as_ref(), |s, chat| {
                s.relative().top(-chat.prose_offset)
            })
            .when(self.chat.is_none(), |s| s.my(px(-1.)))
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .bg(bg)
            .border_1()
            .border_color(if dark { bg } else { rgb(0xebebed) })
            .rounded(px(8.))
            .child(
                row()
                    .h(px(size + 6.))
                    .pt(px(6.))
                    .pl(px(12.))
                    .pr(px(6.))
                    .gap(px(2.))
                    .text_color(label)
                    .child(header)
                    .child(spacer())
                    .child(
                        action("text-wrap")
                            .when(wrap && dark, |s| s.bg(rgb(0x101010)))
                            .on_click(move |_, _, cx| {
                                if let Some(wraps) = &wraps {
                                    wraps.update(cx, |all, cx| {
                                        all.insert(original, !wrap);
                                        cx.notify();
                                    });
                                    return;
                                }
                                toggle.update(cx, |s, cx| {
                                    s.wrap = Some(!wrap);
                                    cx.notify();
                                })
                            })
                            .map(|button| {
                                code_action(
                                    button,
                                    "text-wrap",
                                    if wrap {
                                        "Disable line wrap"
                                    } else {
                                        "Wrap lines"
                                    },
                                )
                            }),
                    )
                    .when_some(run, |bar, (view, thread, command)| {
                        bar.child(
                            action("play")
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    let _ = view.update(cx, |workspace, cx| {
                                        if workspace.selected != Some(thread) {
                                            return;
                                        }
                                        let previous = workspace.console;
                                        let follow = workspace.near_bottom();
                                        workspace.open_terminal(true, false, window, cx);
                                        if workspace.console != previous {
                                            if follow {
                                                workspace.timeline.scroll_to_bottom();
                                            }
                                            workspace.write_terminal(
                                                format!("{}\r", command.trim()).into_bytes(),
                                            );
                                        }
                                        cx.notify();
                                    });
                                })
                                .map(|button| code_action(button, "play", "Run in terminal")),
                        )
                    })
                    .child(
                        action("copy")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    copy_text.to_string(),
                                ));
                                let now = std::time::Instant::now();
                                state.update(cx, |s, cx| {
                                    s.copied = Some(now);
                                    cx.notify();
                                    cx.spawn(async move |weak, cx| {
                                        cx.background_executor()
                                            .timer(std::time::Duration::from_millis(1200))
                                            .await;
                                        let _ = weak.update(cx, |s, cx| {
                                            if s.copied == Some(now) {
                                                s.copied = None;
                                                cx.notify();
                                            }
                                        });
                                    })
                                    .detach();
                                });
                            })
                            .map(|button| {
                                code_action(
                                    button,
                                    if copied { "check" } else { "copy" },
                                    if copied { "Copied" } else { "Copy code" },
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .id("example-body")
                    .track_focus(&body_focus.tab_stop(!in_text))
                    .capture_key_down(move |event, window, cx| {
                        if in_text
                            && matches!(
                                event.keystroke.key.as_str(),
                                "left"
                                    | "right"
                                    | "up"
                                    | "down"
                                    | "home"
                                    | "end"
                                    | "pageup"
                                    | "pagedown"
                                    | "escape"
                                    | "menu"
                                    | "contextmenu"
                                    | "f10"
                            )
                            && !*text_outline.read(cx)
                        {
                            text_outline.update(cx, |show, _| *show = true);
                            window.refresh();
                        }
                    })
                    .when(scrollbar, |body| {
                        let scroll = scroll.clone();
                        body.on_key_down(move |event, window, cx| {
                            if event.keystroke.modifiers.modified() {
                                return;
                            }
                            let direction = match event.keystroke.key.as_str() {
                                "left" => -1.,
                                "right" => 1.,
                                _ => return,
                            };
                            scroll_line(&scroll, direction, window);
                            cx.stop_propagation();
                        })
                    })
                    .relative()
                    .min_w_0()
                    .w_full()
                    .child(
                        row()
                            .on_children_prepainted({
                                let scroll = scroll.clone();
                                move |_, window, _| {
                                    if !wrap && scrollbar != (scroll.max_offset().x > px(0.)) {
                                        window.request_animation_frame();
                                    }
                                }
                            })
                            .id("example-text")
                            .min_w_0()
                            .w_full()
                            .track_scroll(&scroll)
                            .overflow_x_scroll()
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .when(!wrap, |s| s.flex_none().min_w(width))
                                    .child(code)
                                    .when(!mark_spans.is_empty(), |s| {
                                        s.child(find::mark_overlay(
                                            &view, mark_spans, bg, font_size, None, None,
                                        ))
                                    })
                                    .map(|body| {
                                        broadcast::cover(
                                            body,
                                            &view,
                                            Default::default(),
                                            window,
                                            cx,
                                        )
                                    })
                                    .when_some(self.chat.as_ref(), |body, chat| {
                                        let followed = node
                                            .source_range()
                                            .is_some_and(|r| r.end < chat.source_len);
                                        chat.menu(body, &view, Some(followed), window, cx)
                                    }),
                            ),
                    )
                    .when(scrollbar, |s| s.child(code_scrollbar(&scroll)))
                    // Keep the ring above the opaque code background and fixed
                    // to the visible viewport when horizontal scrolling is on.
                    .when(outlined, |s| {
                        s.child(
                            div()
                                .absolute()
                                .inset(px(1.))
                                .rounded(px(4.))
                                .border_2()
                                .border_color(rgba(0x346bf180)),
                        )
                    }),
            )
    }
}
