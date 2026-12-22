use super::*;
use serde::{Deserialize, Serialize};

pub(in crate::ui) const PREF: &str = "sidebar-rows";
pub(in crate::ui) const HIDDEN: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::ui) enum Item {
    Mark,
    Project,
    Time,
    Title,
    Host,
    Branch,
    Terminals,
    Subagents,
    Pull,
    Issues,
    Provider,
    Space,
}

use Item::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CardMode {
    Standard,
    Draft,
    Group,
    Folder { multiline: bool },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::ui) struct RowLayout {
    pub lines: [Vec<Item>; 4],
    pub fixed: bool,
    pub wrap: bool,
    pub compact_host: bool,
    pub compact_branch: bool,
}

impl Default for RowLayout {
    fn default() -> Self {
        Self {
            lines: [
                vec![Mark, Project, Space, Time],
                vec![Title],
                vec![Host, Space, Terminals, Subagents, Pull, Issues, Provider],
                vec![Branch],
            ],
            fixed: false,
            wrap: false,
            compact_host: false,
            compact_branch: false,
        }
    }
}

impl RowLayout {
    // Drafts always show the project and one preview line. Reserve the space
    // the configured thread card would use if all its tokens were present.
    pub fn draft_height(&self) -> f32 {
        let has =
            |index: usize| self.fixed || self.lines[index].iter().any(|token| *token != Space);
        let middle = if has(1) { 24. } else { 0. };
        let bottom = if !has(2) {
            0.
        } else if self.lines[2].contains(&Title) {
            22.
        } else {
            18.
        };
        let wrap = if self.wrap && (self.fixed || self.lines[0].contains(&Title)) {
            20.
        } else {
            0.
        };
        (36_f32 + middle + bottom + wrap).max(60.)
    }

    pub fn read(state: &Workspace) -> Self {
        let Some(value) = state.state.options.preferences.get(PREF) else {
            return Self::default();
        };
        let Ok(mut layout) = serde_json::from_str::<Self>(value) else {
            return Self::default();
        };
        // A workspace can have older clients, or a preference saved with a different set of items.
        let mut seen = vec![];
        for (n, line) in layout.lines.iter_mut().enumerate() {
            line.retain(|item| {
                if *item == Space {
                    return n != HIDDEN;
                }
                if (n == HIDDEN && *item == Title) || seen.contains(item) {
                    return false;
                }
                seen.push(*item);
                true
            });
        }
        for (n, items) in Self::default().lines.into_iter().enumerate() {
            layout.lines[n].extend(
                items
                    .into_iter()
                    .filter(|i| *i != Space && !seen.contains(i)),
            );
        }
        layout
    }

    pub fn save(&self, state: &mut Workspace) {
        if *self == Self::default() {
            state.state.options.preferences.remove(PREF);
        } else if let Ok(value) = serde_json::to_string(self) {
            state.state.options.preferences.insert(PREF.into(), value);
        }
        state.save_sidebar_preferences();
    }

    pub fn title(&self, title: String, color: Rgba) -> Div {
        div()
            .min_w(px(48.))
            .flex_1()
            .font_weight(weight())
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(color)
            .when(self.wrap, |s| {
                s.text_ellipsis().line_clamp(2).max_h(px(40.))
            })
            .when(!self.wrap, |s| s.truncate())
            .child(title)
    }

    pub fn label(&self, item: Item, glyph: &'static str, text: String) -> Div {
        let compact = if item == Host {
            self.compact_host
        } else {
            self.compact_branch
        };
        row()
            .min_w_0()
            .gap(px(6.))
            .child(icon(glyph).size(px(14.)).flex_none())
            .when(!compact, |r| r.child(div().truncate().child(text)))
    }

    // The preview and live cards share spacing, empty-line behavior, and token order.
    pub fn draw(
        &self,
        color: Rgba,
        prefix: Option<Div>,
        render: impl FnMut(Item) -> Option<AnyElement>,
    ) -> Div {
        self.draw_card(color, prefix, CardMode::Standard, render)
    }

    // Project folders already identify the project. Thread groups need a
    // project icon on each row, as their members can span projects.
    fn draw_compact(
        &self,
        color: Rgba,
        prefix: Option<Div>,
        mode: CardMode,
        mut render: impl FnMut(Item) -> Option<AnyElement>,
    ) -> Div {
        let shown = &self.lines[..HIDDEN];
        let title_line = shown
            .iter()
            .position(|line| line.contains(&Title))
            .unwrap_or(1);
        let mut title = row()
            .w_full()
            .min_w_0()
            .h(px(24.))
            .gap(px(9.))
            .when(
                mode == CardMode::Group && !self.lines[HIDDEN].contains(&Mark),
                |r| r.children(render(Mark)),
            )
            .children(prefix)
            .children(render(Title));
        let block = col()
            .w_full()
            .flex_none()
            .text_color(color)
            .text_size(px(12.))
            .line_height(px(16.));
        if matches!(mode, CardMode::Folder { multiline: false }) {
            for item in [Terminals, Issues] {
                if !self.lines[HIDDEN].contains(&item) {
                    title = title.children(render(item));
                }
            }
            return block.child(title.children(render(Time)));
        }
        let mut details = row()
            .w_full()
            .min_w_0()
            .gap(px(6.))
            .h(px(16.))
            .mt(px(2.))
            .overflow_hidden();
        let mut has_details = false;
        let mut spaced = false;
        let mut pending_space = false;
        for (index, line) in shown.iter().enumerate() {
            let mut has_item = false;
            for &item in line {
                match item {
                    Mark | Project | Title | Time | Provider | Pull => continue,
                    Space => {
                        pending_space |= has_item;
                        continue;
                    }
                    _ => {}
                }
                if let Some(view) = render(item) {
                    if index == title_line {
                        title = title.child(view);
                    } else {
                        if pending_space && !spaced {
                            details = details.child(spacer());
                            spaced = true;
                        }
                        details = details.child(view);
                        has_details = true;
                        has_item = true;
                    }
                }
            }
        }
        for token in [Pull, Provider] {
            if let Some(line) = shown.iter().find(|line| line.contains(&token))
                && let Some(view) = render(token)
            {
                if !spaced
                    && (pending_space
                        || line
                            .iter()
                            .take_while(|&&i| i != token)
                            .any(|i| matches!(i, Title | Space)))
                {
                    details = details.child(spacer());
                    spaced = true;
                }
                details = details.child(view);
                has_details = true;
            }
        }
        block
            .child(title.children(render(Time)))
            .when(has_details, |b| b.child(details))
    }

    pub(super) fn draw_card(
        &self,
        color: Rgba,
        prefix: Option<Div>,
        mode: CardMode,
        mut render: impl FnMut(Item) -> Option<AnyElement>,
    ) -> Div {
        if matches!(mode, CardMode::Group | CardMode::Folder { .. }) {
            return self.draw_compact(color, prefix, mode, render);
        }
        let draft = mode == CardMode::Draft;
        let mut block = col()
            .w_full()
            .flex_none()
            .text_color(color)
            .text_size(px(12.))
            .line_height(px(16.));
        let mut prefix = prefix;
        for (n, line) in self.lines[..HIDDEN].iter().enumerate() {
            // The action buttons and their focus rings extend beyond the time label.
            let controls = line.contains(&Time) || (n == 0 && self.lines[HIDDEN].contains(&Time));
            let mut content = row()
                .min_w_0()
                .w_full()
                .gap(px(6.))
                .flex_none()
                .when(!controls, |s| s.overflow_hidden())
                .min_h(px(if draft || line.contains(&Title) {
                    20.
                } else {
                    16.
                }));
            let mut shown = false;
            if n == 0
                && let Some(marks) = prefix.take()
            {
                content = content.child(marks);
            }
            for item in line {
                if *item == Space {
                    content = content.child(spacer());
                } else if let Some(view) = render(*item) {
                    content = content.child(view);
                    shown = true;
                }
            }
            if n == 0
                && self.lines[HIDDEN].contains(&Time)
                && let Some(status) = render(Time)
            {
                content = content.child(spacer()).child(status);
            }
            if n == 0 || shown || self.fixed {
                let gaps = if draft { [0., 2., 0.] } else { [0., 6., 2.] };
                block = block.child(content.mt(px(gaps[n])));
            }
        }
        block
    }
}
