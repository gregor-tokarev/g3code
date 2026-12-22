//! Display-only masking. Keep the original data in inputs, the terminal,
//! the selection and clipboard, and on the wire.
use super::*;
use kit::base::text::{CaretAffinity, RenderedText, TextViewState};
use kit::component::input::TextDecoration;
use regex::Regex;
use std::sync::LazyLock;
use std::{
    ops::Range,
    sync::{Arc, Mutex},
};

struct Mode {
    active: bool,
    selection: std::cell::Cell<Option<(Hsla, Hsla)>>,
}
impl Global for Mode {}

pub(super) fn enabled(cx: &App) -> bool {
    cx.try_global::<Mode>().is_some_and(|mode| mode.active)
}

pub(super) fn refresh(cx: &mut App) {
    let next = cx
        .global::<sidebar::device::DeviceSidebar>()
        .enabled("broadcast-mode");
    if next != enabled(cx) {
        if let Some((original, installed)) = cx
            .try_global::<Mode>()
            .and_then(|mode| mode.selection.get())
            && Theme::global(cx).selection == installed
        {
            Theme::global_mut(cx).selection = original;
        }
        cx.set_global(Mode {
            active: next,
            selection: Default::default(),
        });
        cx.refresh_windows();
    }
}

// Diff paints a live drag's selection background after all span styles,
// retaining the foreground. Use the same solid ink for both, flattening
// translucent selection colors against the theme once in Broadcast mode.
// A theme change installs its own selection color. Only restore our own.
pub(super) fn diff_ink(cx: &mut App) -> Hsla {
    let theme = Theme::global(cx);
    let color = theme.selection;
    if !enabled(cx) || color.a >= 1. {
        return color;
    }
    let opaque = Hsla {
        a: 1.,
        ..theme.background.blend(color)
    };
    cx.global::<Mode>().selection.set(Some((color, opaque)));
    Theme::global_mut(cx).selection = opaque;
    opaque
}

// Keep in sync with T3 Code's useBroadcastMode. In particular JavaScript's
// \w and word boundaries are ASCII, and currency amounts accept narrow spaces.
static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
    r"(?i)",
    r"(?-u:[\w.+%\-]{1,64}@[\w.\-]+\.[a-z]{2,})",
    r"|(?-u:\b(?:\d{1,3}\.){3}\d{1,3}\b)",
    r"|(?-u:(?:[\da-f]{0,4}:){3,7}[\da-f]{0,4}|[\da-f]{0,4}::[\da-f]{1,4}\b)",
    r"|(?-u:\b(?:sk[-_]|gh[pousr]_|github_pat_|glpat-|xox[baprs]-|AIza|AKIA|npm_|hf_)[\w-]{8,})",
    r#"|(?-u:\b(?:bearer\s+|[\w-]{0,64}(?:api[_-]?key|token|password|secret)\b["']?\s*[:=]\s*["']?)[\w.+/%=~-]{6,})"#,
    r"|(?:US\$|[$€£])\s?[0-9][0-9,.\x{a0}\x{202f}]*",
    r"|(?-u:\b)[0-9][0-9,.\x{a0}\x{202f}]{0,32}\s?(?:US\$|\$US\b|[$€£]|USD\b)"
)).expect("broadcast patterns")
});

fn mask_style() -> HighlightStyle {
    HighlightStyle {
        color: Some(rgb(0x808080).into()),
        background_color: Some(rgb(0x808080).into()),
        fade_out: Some(1.),
        ..Default::default()
    }
}

pub(super) fn is_mask(mark: &TextDecoration) -> bool {
    mark.style == mask_style()
}

fn marks(text: &str, whole: bool) -> Vec<TextDecoration> {
    let mark = |range| TextDecoration::new(range, mask_style());
    if whole {
        if SENSITIVE.is_match(text) {
            vec![mark(0..text.len())]
        } else {
            vec![]
        }
    } else {
        SENSITIVE.find_iter(text).map(|s| mark(s.range())).collect()
    }
}

// A device setting applies to existing windows as well as newly created
// ones. Observe the fields themselves since programmatic edits (opening
// another thread, pasting an attachment, etc.) don't all emit Change.
pub(super) fn init(cx: &mut App) {
    refresh(cx);
    cx.observe_new::<Workspace>(|_, _, cx| {
        cx.observe_global::<Mode>(|this, cx| {
            this.refresh_diff_masks(cx);
            cx.notify();
        })
        .detach();
    })
    .detach();
    macro_rules! watch_input {
        ($kind:ty,$whole:expr) => {
            cx.observe_new::<$kind>(|state, _, cx| {
                let update = |field: &mut $kind, cx: &mut Context<$kind>| {
                    let active = enabled(cx) && !field.context_menu_capabilities().is_masked();
                    if !active && !field.decorations().iter().any(is_mask) {
                        return;
                    }
                    let mut next = if active {
                        marks(&field.value(), $whole)
                    } else {
                        Vec::new()
                    };
                    next.extend(field.decorations().iter().filter(|d| !is_mask(d)).cloned());
                    // set_decorations compares against the normalized ranges
                    // before notifying. An unchanged field causes no redraw.
                    field.set_decorations(next, cx);
                };
                update(state, cx);
                cx.observe_self(update).detach();
                cx.observe_global::<Mode>(update).detach();
            })
            .detach();
        };
    }
    watch_input!(InputState, true);
    watch_input!(TextareaState, false);

    cx.observe_new::<EditorState>(|state, _, cx| {
        let collection = state.create_decorations_collection(Vec::new(), cx);
        let mut last = None;
        cx.observe_self(move |state, cx| {
            let active = enabled(cx);
            if active && last.as_ref() == Some(state.text()) || !active && last.is_none() {
                return;
            }
            last = active.then(|| state.text().clone());
            let next = if active {
                marks(&state.value(), false)
            } else {
                Vec::new()
            };
            let collection = collection.clone();
            cx.defer(move |cx| collection.set(next, cx));
        })
        .detach();
        cx.observe_global::<Mode>(|_, cx| cx.notify()).detach();
        if enabled(cx) {
            cx.notify();
        }
    })
    .detach();
}

/// For short, non-editable labels only. Do not use this for command values,
/// text ranges, clipboard callbacks, or a path used to open a file.
pub(super) fn label(text: String, cx: &App) -> String {
    if !enabled(cx) {
        return text;
    }
    masked(&text).unwrap_or(text)
}

// Use the same device preference in label builders without an App context.
// Leave the original SharedString allocated when there is no match.
impl Workspace {
    pub(super) fn screen_label(&self, value: SharedString) -> SharedString {
        if self.device_sidebar.enabled("broadcast-mode")
            && let Some(masked) = masked(&value)
        {
            return masked.into();
        }
        value
    }
}

fn masked(text: &str) -> Option<String> {
    match SENSITIVE.replace_all(text, |c: &regex::Captures| "█".repeat(c[0].chars().count())) {
        std::borrow::Cow::Owned(masked) => Some(masked),
        std::borrow::Cow::Borrowed(_) => None,
    }
}

pub(super) fn sensitive(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    SENSITIVE.find_iter(text).map(|found| found.range())
}

// TextView addresses carets by Markdown source byte, while the scanner sees
// the rendered text. Find the first source prefix containing a visible byte,
// even when it is split across emphasis or syntax highlighting.
fn source_end(text: &RenderedText, byte: usize) -> usize {
    let source = text.source();
    let (mut low, mut high) = (0, source.len());
    while low < high {
        let mid = source.floor_char_boundary(low + (high - low) / 2);
        if text.range_for_source(0..mid).is_some_and(|r| r.end > byte) {
            high = mid;
        } else {
            low = source.ceil_char_boundary(mid + 1);
        }
    }
    low
}

// The outer Markdown reports the text inside a custom code block but has
// no individual glyph positions for it. The nested view masks that range.
#[derive(Clone, Default)]
pub(super) struct CodeBlocks(Option<Arc<Mutex<Vec<Range<usize>>>>>);

impl CodeBlocks {
    pub(super) fn new(cx: &App) -> Self {
        Self(enabled(cx).then(Default::default))
    }

    pub(super) fn register(&self, range: Range<usize>) {
        if let Some(ranges) = &self.0 {
            let Ok(mut ranges) = ranges.lock() else {
                return;
            };
            if !ranges.contains(&range) {
                ranges.push(range);
            }
        }
    }
}

// Reuse source ranges until the parser advances. A selection, a Find
// highlight, or moving the window changes geometry but not the conversion.
#[derive(Default)]
struct MaskCache {
    revision: Option<RenderedText>,
    ranges: Vec<Range<usize>>,
}

impl MaskCache {
    fn ranges(&mut self, text: &RenderedText) -> &[Range<usize>] {
        if self.revision.as_ref() != Some(text) {
            self.revision = Some(text.clone());
            self.ranges.clear();
            let source = text.source();
            let identity = source == text.as_str();
            self.ranges
                .extend(sensitive(text.as_str()).take(513).map(|bytes| {
                    if identity {
                        return bytes;
                    }
                    let from =
                        source.floor_char_boundary(source_end(text, bytes.start).saturating_sub(1));
                    from..source_end(text, bytes.end - 1)
                }));
        }
        &self.ranges
    }
}

/// Paint over selectable Markdown after its glyphs, selection and Find
/// highlights. The original source stays available for Copy and Reply.
pub(super) fn cover(
    body: Div,
    view: &Entity<TextViewState>,
    code: CodeBlocks,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    if !enabled(cx) {
        return body;
    }
    let cache = window.use_keyed_state(("broadcast", view.entity_id()), cx, |_, _| {
        std::cell::RefCell::new(MaskCache::default())
    });
    let view = view.clone();
    body.child(
        canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                let view = view.read(cx);
                let text = view.rendered_text();
                let source = text.source();
                let gray = rgb(0x808080);
                let mut cover_range = |from: usize, to: usize| {
                    let Some(a) = view.bounds_for_source_offset(from, CaretAffinity::Downstream)
                    else {
                        return false;
                    };
                    let Some(b) = view.bounds_for_source_offset(to, CaretAffinity::Upstream) else {
                        return false;
                    };
                    if a.top() != b.top() || b.left() <= a.left() {
                        return false;
                    }
                    let origin = point(a.left().floor(), a.top());
                    w.paint_quad(fill(
                        Bounds::new(
                            origin,
                            size(b.left().ceil() - origin.x, a.size.height.max(b.size.height)),
                        ),
                        gray,
                    ));
                    true
                };
                let mut cache = cache.read(cx).borrow_mut();
                let code_ranges = code.0.as_ref().and_then(|ranges| ranges.lock().ok());
                for (n, bytes) in cache.ranges(&text).iter().enumerate() {
                    let (from, to) = (bytes.start, bytes.end);
                    if n >= 512 {
                        w.paint_quad(fill(bounds, gray));
                        break;
                    }
                    if code_ranges
                        .as_ref()
                        .is_some_and(|v| v.iter().any(|r| r.start <= from && r.end >= to))
                    {
                        continue;
                    }
                    if to <= from {
                        w.paint_quad(fill(bounds, gray));
                        break;
                    }
                    if cover_range(from, to) {
                        continue;
                    }
                    // Soft wraps span multiple rows. Never leave the wrapped tail
                    // visible, including while the Markdown parser is catching up.
                    if to - from > 4096 {
                        w.paint_quad(fill(bounds, gray));
                        break;
                    }
                    let mut painted = false;
                    for (offset, ch) in source[from..to].char_indices() {
                        let start = from + offset;
                        painted |= cover_range(start, start + ch.len_utf8());
                    }
                    if !painted {
                        w.paint_quad(fill(bounds, gray));
                        break;
                    }
                }
            },
        )
        .absolute()
        .inset_0(),
    )
}
