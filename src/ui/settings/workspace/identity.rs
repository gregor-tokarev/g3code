use super::*;
use crate::ui::chrome::project_icons;
use crate::ui::sidebar::{project_color, project_mark};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::sync::{Arc, LazyLock};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;
mod files;

const COLORS: [(&str, u32); 18] = [
    ("gray", 0x6a7282),
    ("red", 0xfb2c36),
    ("orange", 0xff6900),
    ("amber", 0xfe9a00),
    ("yellow", 0xf0b100),
    ("lime", 0x7ccf00),
    ("green", 0x00c950),
    ("emerald", 0x00bc7d),
    ("teal", 0x00bba7),
    ("cyan", 0x00b8db),
    ("sky", 0x00a6f4),
    ("blue", 0x2b7fff),
    ("indigo", 0x615fff),
    ("violet", 0x8e51ff),
    ("purple", 0xad46ff),
    ("fuchsia", 0xe12afb),
    ("pink", 0xf6339a),
    ("rose", 0xff2056),
];
const POPULAR: [&str; 24] = [
    "folder-code",
    "code-2",
    "terminal",
    "globe-2",
    "server",
    "database",
    "bot",
    "sparkles",
    "smartphone",
    "monitor",
    "cloud-cog",
    "package",
    "book-open",
    "flask-conical",
    "shield-check",
    "rocket",
    "gamepad-2",
    "music",
    "image",
    "shopping-bag",
    "git-branch",
    "workflow",
    "wrench",
    "layers-3",
];
const EMOJI: [&str; 30] = [
    "💻", "🛠️", "🚀", "🤖", "✨", "⚡", "🌐", "📱", "🖥️", "⌨️", "⚙️", "🗄️", "☁️", "📦", "📚", "🧪",
    "🔒", "🎮", "🎵", "🎬", "🖼️", "🛍️", "🔥", "💡", "🧩", "📊", "🧠", "🦄", "🐙", "🌱",
];
// Keep rendering older overrides that were selected from the full kit.
static CATALOG: LazyLock<Vec<String>> = LazyLock::new(|| {
    let mut names: Vec<_> = kit::assets::AllAssets
        .list("icons/")
        .unwrap_or_default()
        .iter()
        .filter_map(|s| Some(s.strip_prefix("icons/")?.strip_suffix(".svg")?.to_owned()))
        .chain(POPULAR.into_iter().map(str::to_owned))
        .chain(project_icons::names().map(str::to_owned))
        .collect();
    names.sort();
    names.dedup();
    names
});
fn emoji(raw: &str) -> Option<String> {
    static VALID: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"\p{Extended_Pictographic}|^\p{Regional_Indicator}{2}$|^[#*0-9]\x{fe0f}?\x{20e3}$",
        )
        .unwrap()
    });
    raw.trim()
        .graphemes(true)
        .next()
        .filter(|s| VALID.is_match(s))
        .map(str::to_owned)
}
fn monogram(raw: &str) -> Option<String> {
    let upper = raw.nfkc().collect::<String>().trim().to_uppercase();
    static VALID: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^[\p{L}\p{N}][\p{L}\p{M}\p{N}\u{200d}]*$").unwrap());
    (upper.len() <= 64 && upper.graphemes(true).count() <= 2 && VALID.is_match(&upper))
        .then_some(upper)
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Mark {
    Lucide(String, usize),
    Emoji(String),
    Monogram(String, usize),
    Image { label: String, png: String },
}
impl Mark {
    fn group_icon(&self) -> Option<GroupIcon> {
        match self {
            Self::Lucide(name, c) => Some(GroupIcon::Lucide(name.clone(), *c)),
            Self::Emoji(s) => Some(GroupIcon::Emoji(s.clone())),
            Self::Monogram(s, c) => Some(GroupIcon::Monogram(s.clone(), *c)),
            Self::Image { .. } => None,
        }
    }

    fn description(&self) -> String {
        match self {
            Self::Emoji(s) => s.clone(),
            Self::Monogram(s, c) | Self::Lucide(s, c) => {
                format!("{} · {}", s, COLORS[*c % COLORS.len()].0)
            }
            Self::Image { label, .. } => label.clone(),
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Icons,
    Emoji,
    Monogram,
    File,
}
pub(in crate::ui::settings) struct IconPicker {
    id: Id,
    no_icon: bool,
    mode: Mode,
    icon: String,
    emoji: String,
    color: usize,
    letters: Entity<InputState>,
    custom: Entity<InputState>,
    search: Entity<InputState>,
    scroll: ScrollHandle,
    files: files::Files,
}
impl IconPicker {
    fn selection(&self, cx: &App) -> Option<Mark> {
        match self.mode {
            Mode::Icons => Some(Mark::Lucide(self.icon.clone(), self.color)),
            Mode::Monogram => Some(Mark::Monogram(
                monogram(&self.letters.read(cx).value())?,
                self.color,
            )),
            Mode::Emoji => {
                let custom = self.custom.read(cx).value();
                Some(Mark::Emoji(if custom.trim().is_empty() {
                    self.emoji.clone()
                } else {
                    emoji(&custom)?
                }))
            }
            Mode::File => None,
        }
    }
    fn names(&self, cx: &App) -> Vec<&str> {
        let query = self
            .search
            .read(cx)
            .value()
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("-");
        if !query.is_empty() {
            return project_icons::names()
                .filter(|n| n.contains(&query))
                .take(60)
                .collect();
        }
        // T3 Code 0.1.15 keeps the grid in place when clearing a search.
        // The selected icon is retained even when it isn't a popular icon.
        POPULAR.to_vec()
    }
}
impl Workspace {
    pub(in crate::ui) fn project_monogram(&self, text: &str, size: f32, tint: Rgba) -> Div {
        // The original 16-unit tile centers one or two 6-unit cells.
        // Keep each combining sequence together when spacing the letters.
        let scale = size / 16.;
        row()
            .justify_center()
            .size(px(size))
            .flex_none()
            .overflow_hidden()
            .bg(tint.opacity(0.14))
            .rounded(px(size / 4.))
            .text_color(tint)
            .font_family(self.code_font().to_owned())
            .font_weight(FontWeight::BOLD)
            .text_size(px(8.75 * scale))
            .line_height(px(size))
            .children(text.graphemes(true).map(|letter| {
                div()
                    .flex_none()
                    .mt(px(1.5 * scale))
                    .w(px(6. * scale))
                    .text_center()
                    .child(letter.to_owned())
            }))
    }

    fn stored_mark(&self, id: Id) -> Option<Mark> {
        let data = self
            .state
            .options
            .preferences
            .get(&format!("project.icon.{id}"))?;
        if data.len() > 32 * 1024 {
            return None;
        }
        serde_json::from_str(data).ok()
    }
    // A short project menu includes the text of its badge in typeahead.
    // An image, vector icon or scratch placeholder contributes no text.
    pub(in crate::ui::settings) fn project_badge_text(&self, id: Id, label: &str) -> String {
        match self.stored_mark(id) {
            Some(Mark::Monogram(s, _)) | Some(Mark::Emoji(s)) => s,
            Some(_) => String::new(),
            None if id.is_nil() => String::new(),
            None => self
                .state
                .projects
                .iter()
                .find(|p| p.id == id)
                .and_then(|p| p.badge.as_ref())
                .map_or_else(|| project_mark(label).0, |icon| icon.initials.clone()),
        }
    }

    pub(in crate::ui) fn project_badge_override(
        &self,
        id: Id,
        size: f32,
        muted: bool,
    ) -> Option<Div> {
        let badge = row().size(px(size)).flex_none().justify_center();
        let tint = |index| {
            crate::ui::sidebar::badge_tint(project_color(index, self.state.options.light), muted)
        };
        Some(match self.stored_mark(id)? {
            Mark::Lucide(name, c) if CATALOG.binary_search(&name).is_ok() => badge.child(
                svg()
                    .path(project_icons::path(&name))
                    .size(px(size))
                    .text_color(tint(c)),
            ),
            Mark::Emoji(s) => badge
                .text_size(px(size * 0.9))
                .line_height(px(size))
                .child(emoji(&s)?),
            Mark::Monogram(s, c) => self.project_monogram(&monogram(&s)?, size, tint(c)),
            Mark::Image { png, .. } => {
                let raw = STANDARD.decode(png).ok()?;
                if !raw.starts_with(b"\x89PNG\r\n\x1a\n")
                    || raw.get(16..24)? != [0, 0, 0, 64, 0, 0, 0, 64]
                {
                    return None;
                }
                badge.child(
                    img(Arc::new(Image::from_bytes(ImageFormat::Png, raw)))
                        .grayscale(muted)
                        .size(px(size))
                        .rounded(px(size / 5.)),
                )
            }
            _ => return None,
        })
    }

    fn project_name_control(
        &mut self,
        p: &Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = p.id;
        let input = if let Some((_, _, input)) = self
            .preferences
            .project_name
            .as_ref()
            .filter(|(key, title, _)| *key == id && *title == p.name)
        {
            input.clone()
        } else {
            let initial = p.name.clone();
            let field = cx.new(|cx| InputState::new(window, cx).default_value(initial.clone()));
            cx.subscribe_in(
                &field,
                window,
                move |this, field, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Focus) && window.last_input_was_keyboard() {
                        field.update(cx, |input, cx| input.select_all(window, cx));
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.focus.focus(window, cx);
                        return;
                    }
                    if !matches!(event, InputEvent::Blur) {
                        return;
                    }
                    let name = field.read(cx).value().trim().to_owned();
                    let Some(mut p) = this.settings_project(id) else {
                        return;
                    };
                    p.name = this.settings_project_label(id, cx).to_owned();
                    if name.is_empty()
                        || p.name != initial
                        || name != field.read(cx).value().as_ref()
                    {
                        let title = if name.is_empty() || p.name != initial {
                            p.name.clone()
                        } else {
                            name.clone()
                        };
                        field.update(cx, |field, cx| field.set_value(title, window, cx));
                    }
                    if name.is_empty() {
                        this.toast = Some("Project title cannot be empty".into());
                    } else if p.name == initial && name != initial {
                        if id.is_nil() {
                            if name == "No project" {
                                this.state
                                    .options
                                    .preferences
                                    .remove("project.scratch-name");
                            } else {
                                this.state
                                    .options
                                    .preferences
                                    .insert("project.scratch-name".into(), name);
                            }
                            this.save_settings();
                        } else {
                            for member in this.settings_checkout_ids(id) {
                                this.request(Request::RenameProject(member, name.clone()));
                            }
                        }
                    }
                    cx.notify();
                },
            )
            .detach();
            self.preferences.project_name = Some((id, p.name.clone(), field.clone()));
            field
        };
        self.mark_input(&input, "Project name", false, window, cx)
            .when(!self.preferences.stacked, |s| s.w(px(256.)))
            .when(!self.preferences.phone, |s| s.h(px(28.)))
    }

    fn mark_input(
        &self,
        field: &Entity<InputState>,
        label: &'static str,
        invalid: bool,
        window: &Window,
        cx: &App,
    ) -> Div {
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let in_dialog = self.preferences.project_icon.is_some();
        let border = if invalid {
            rgb(0xff6467)
        } else if focused {
            self.settings_accent()
        } else if self.state.options.light {
            self.edge()
        } else {
            rgb(0x2a2a2a)
        };
        row()
            .w_full()
            .h(px(32.))
            .flex_none()
            .border_1()
            .border_color(border)
            .rounded(px(8.))
            .bg(if in_dialog && !self.state.options.light {
                self.scheme_color("surface", rgb(0x090909))
            } else {
                self.surface()
            })
            .when(focused, |s| {
                s.shadow(vec![BoxShadow {
                    color: border.opacity(0.24).into(),
                    offset: Point::default(),
                    blur_radius: px(0.),
                    spread_radius: px(4.),
                    inset: true,
                }])
            })
            .child(
                Input::new(field)
                    .aria_label(label)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .text_size(px(if self.preferences.phone { 16. } else { 14. })),
            )
    }

    pub(super) fn project_identity(
        &mut self,
        p: &Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = p.id;
        let name = self.project_name_control(p, window, cx);
        let archived = self.project_archived(id);
        let mark = self.stored_mark(id);
        let detail = mark.as_ref().map(|m| m.description()).or_else(|| {
            id.is_nil()
                .then(|| "message-square-dashed · gray".to_string())
        });
        let reset = mark.is_some().then(|| {
            self.settings_click("reset-project-icon", cx, move |this, _, _| {
                for member in this.settings_checkout_ids(id) {
                    this.state
                        .options
                        .preferences
                        .remove(&format!("project.icon.{member}"));
                }
                this.save_settings()
            })
            .aria_label("Reset project icon to default")
            .size(px(18.))
            .child(icon("undo-2").size(px(12.)))
        });
        let choices = row()
            .gap(px(8.))
            .flex_wrap()
            .child(self.project_badge_at(Some(id), 24.))
            .child(
                self.settings_button("pick-project-icon", cx, move |this, w, cx| {
                    this.edit_project_icon(id, false, w, cx)
                })
                .tab_index(0)
                .when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.)))
                .aria_label("Choose a project icon")
                .child("Choose icon"),
            )
            .child(
                self.settings_button("pick-project-file", cx, move |this, w, cx| {
                    this.edit_project_icon(id, true, w, cx)
                })
                .tab_index(0)
                .when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.)))
                .aria_label("Choose a project icon file")
                .child("Choose file"),
            );
        col().flex_none().w_full().gap(px(24.)).mt(px(-8.)).mb(px(-8.))
            .child(row().gap(px(8.)).px(px(14.)).py(px(12.)).rounded(px(12.)).border_1().border_color(rgb(0x2b7fff).opacity(0.38)).bg(rgb(0x2b7fff).opacity(0.04))
                 .child(icon("info").size(px(16.)).text_color(rgb(0x2b7fff)))
                 .child(div().flex_1().min_w_0().text_color(self.dim()).child("Can't find a setting? Keep this project picked above and hop to any other settings page.")))
            .child(self.settings_destination(self.group(vec![
                self.settings_row_with_reset("Name","The shared name for this project group in the sidebar and thread lists.",name,
                   (id.is_nil() && p.name!="No project").then(||self.settings_click("reset-scratch-name",cx,|this,_,_|{
                       this.state.options.preferences.remove("project.scratch-name");
                       this.save_settings();
                   }).aria_label("Reset project name").size(px(18.)).child(icon("undo-2").size(px(12.))))),
                self.settings_row_with_reset("Project icon",detail.unwrap_or_else(||"Automatic".into()),choices,reset),
                self.settings_row("Pin","Pinned projects come first in project pickers.",
                    self.settings_control("project-pin",cx,move|this,_,_|this.toggle_project_pin(id)).tab_index(0).aria_label("Pin project").rounded_full().child(self.toggle_track(self.project_pinned(id)))),
                self.settings_row("Archive",if archived{"Hidden from project pickers. Threads and files are kept."}else{"Hides the project from project pickers. Threads and files are kept."},
                    self.settings_button("project-archive",cx,move|this,_,_|{
                        for id in this.project_members(id) {
                            let key=format!("project.archived.{id}");
                            if archived{this.state.options.preferences.remove(&key);}else{this.state.options.preferences.insert(key,"true".into());}
                        }
                        this.save_settings();
                    }).tab_index(0).when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.))).child(if archived{"Unarchive"}else{"Archive"})),
            ]), "Project overview"))
    }

    fn edit_project_icon(
        &mut self,
        id: Id,
        file: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.stored_mark(id).or_else(|| {
            id.is_nil()
                .then(|| Mark::Lucide("message-square-dashed".into(), 0))
        });
        self.start_icon_picker(id, self.project_name(Some(id)), current, file, window, cx);
        self.preferences.dialog = Some(Dialog::ProjectIcon);
        if file {
            if let Some(p) = &self.preferences.project_icon {
                p.search.update(cx, |s, cx| s.focus(window, cx));
            }
            self.load_project_icons(id, cx);
        } else {
            self.focus.focus(window, cx);
        }
    }

    pub(in crate::ui) fn start_group_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = self.group_dialog.group.clone() else {
            return;
        };
        let mark = group.icon.map(|icon| match icon {
            GroupIcon::Lucide(s, c) => Mark::Lucide(s, c),
            GroupIcon::Emoji(s) => Mark::Emoji(s),
            GroupIcon::Monogram(s, c) => Mark::Monogram(s, c),
        });
        self.start_icon_picker(group.id, group.name, mark, false, window, cx);
    }

    fn start_icon_picker(
        &mut self,
        id: Id,
        name: String,
        current: Option<Mark>,
        file: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (initials, auto_color) = project_mark(&name);
        let (mode, color) = match &current {
            Some(Mark::Monogram(_, c)) => (Mode::Monogram, *c),
            Some(Mark::Emoji(_)) => (Mode::Emoji, auto_color),
            Some(Mark::Lucide(_, c)) => (Mode::Icons, *c),
            _ => (Mode::Icons, auto_color),
        };
        let saved = if let Some(Mark::Lucide(name, _)) = &current {
            Some(name.clone())
        } else {
            None
        };
        let glyph = if let Some(Mark::Emoji(g)) = &current {
            g.clone()
        } else {
            "💻".into()
        };
        let mut field = |text: String, placeholder: &'static str| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(text)
                    .placeholder(placeholder)
            });
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Some(picker) = &mut this.preferences.project_icon {
                        picker.scroll.set_offset(Point::default());
                        picker.files.cursor = 0;
                    }
                    this.refresh_icon_previews(cx);
                    cx.notify();
                }
            })
            .detach();
            input
        };
        let letters = field(
            if let Some(Mark::Monogram(s, _)) = &current {
                s.clone()
            } else {
                initials
            },
            "",
        );
        let custom = field(
            if EMOJI.contains(&glyph.as_str()) {
                String::new()
            } else {
                glyph.clone()
            },
            "Paste an emoji",
        );
        let search = field(
            String::new(),
            if file {
                "Search image files…"
            } else {
                "Search all Lucide icons"
            },
        );
        self.preferences.project_icon = Some(IconPicker {
            id,
            no_icon: current.is_none() && self.menu == Some(Menu::Group(GroupMenu::Edit)),
            mode: if file { Mode::File } else { mode },
            color: color % COLORS.len(),
            icon: saved.unwrap_or_else(|| "folder-code".into()),
            emoji: glyph,
            letters,
            custom,
            search,
            scroll: Default::default(),
            files: Default::default(),
        });
    }

    fn close_project_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu == Some(Menu::Group(GroupMenu::Edit)) {
            self.act(Act::Dismiss, window, cx);
            return;
        }
        self.preferences.dialog = None;
        self.preferences.project_icon = None;
        self.focus.focus(window, cx);
        cx.notify();
    }
    pub(in crate::ui) fn finish_group_editor(&mut self) {
        self.preferences.project_icon = None;
    }

    pub(in crate::ui) fn edited_group(&self, cx: &App) -> Option<ThreadGroup> {
        let p = self.preferences.project_icon.as_ref()?;
        let name = ThreadGroup::normalized_name(&self.query.read(cx).value());
        if name.is_empty() {
            return None;
        }
        let icon = if p.no_icon {
            None
        } else {
            Some(p.selection(cx)?.group_icon()?)
        };
        Some(ThreadGroup {
            id: p.id,
            name,
            icon,
        })
    }

    pub(in crate::ui) fn group_editor_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match key.key.as_str() {
            "escape" => self.project_icon_key("escape", false, window, cx),
            "enter" => {
                if let Some(p) = self.preferences.project_icon.as_mut()
                    && p.search.read(cx).focus_handle(cx).is_focused(window)
                    && !p.search.read(cx).value().is_empty()
                    && let Some(name) = p.names(cx).first().map(|s| s.to_string())
                {
                    p.icon = name;
                    p.no_icon = false;
                    self.query.update(cx, |q, cx| q.focus(window, cx));
                    cx.notify();
                } else if let Some(group) = self.edited_group(cx) {
                    self.act(GroupAction::Apply(Some(group)).into(), window, cx);
                }
                true
            }
            _ => false,
        }
    }
    fn commit_mark(&mut self, mark: Mark, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = &self.preferences.project_icon
            && self.preferences.scope == Some(p.id)
            && self.settings_project(p.id).is_some()
            && let Ok(data) = serde_json::to_string(&mark)
        {
            for member in self.settings_checkout_ids(p.id) {
                self.state
                    .options
                    .preferences
                    .insert(format!("project.icon.{member}"), data.clone());
            }
            self.save_settings();
        }
        self.close_project_icon(window, cx);
    }
    pub(in crate::ui::settings) fn project_icon_key(
        &mut self,
        key: &str,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(p) = &mut self.preferences.project_icon else {
            return false;
        };
        if key == "escape" {
            if p.mode == Mode::Icons
                && !p.search.read(cx).value().is_empty()
                && p.search.read(cx).focus_handle(cx).is_focused(window)
            {
                p.search.update(cx, |s, cx| s.set_value("", window, cx));
            } else {
                self.close_project_icon(window, cx);
            }
            return true;
        }
        if p.mode == Mode::File && !primary {
            return self.project_file_key(key, window, cx);
        }
        false
    }
    fn mark_grid(&self, p: &IconPicker, width: f32, cx: &Context<Self>) -> Div {
        let is_emoji = p.mode == Mode::Emoji;
        let names = if is_emoji {
            EMOJI.to_vec()
        } else {
            p.names(cx)
        };
        let cols = if self.preferences.phone { 8 } else { 10 };
        let side = (width - 4. - 4. * (cols - 1) as f32) / cols as f32;
        let height = if is_emoji {
            (names.len().div_ceil(cols) as f32 * (side + 4.)).min(256.)
        } else {
            256.
        };
        let mut grid = col()
            .id("project-choices")
            .h_full()
            .w_full()
            .gap(px(4.))
            .p(px(2.))
            .overflow_y_scroll()
            .track_scroll(&p.scroll);
        if names.is_empty() {
            grid = grid.child(
                div()
                    .text_center()
                    .text_color(self.dim())
                    .py(px(32.))
                    .child("No icons found."),
            );
        }
        for line in names.chunks(cols) {
            let mut strip = row().w_full().gap(px(4.)).flex_none();
            for &name in line {
                let picked = !p.no_icon
                    && if is_emoji {
                        p.emoji == name
                    } else {
                        p.icon == name
                    };
                let key = name.to_owned();
                let button = self
                    .settings_click(
                        format!("project-choice-{name}"),
                        cx,
                        move |this, window, cx| {
                            if let Some(picker) = &mut this.preferences.project_icon {
                                picker.no_icon = false;
                                if is_emoji {
                                    picker.emoji = key.clone();
                                    picker
                                        .custom
                                        .update(cx, |s, cx| s.set_value("", window, cx));
                                } else {
                                    picker.icon = key.clone();
                                }
                            }
                        },
                    )
                    .size(px(side))
                    .tab_index(0)
                    .aria_label(name.to_owned())
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|s| s.border_color(self.settings_accent()))
                    .when(picked, |s| s.bg(self.surface()).border_color(self.edge()));
                strip = strip.child(if is_emoji {
                    button.text_size(px(20.)).child(name.to_string())
                } else {
                    button.child(
                        svg()
                            .path(project_icons::path(name))
                            .size(px(20.))
                            .text_color(project_color(p.color, self.state.options.light)),
                    )
                });
            }
            grid = grid.child(strip);
        }
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(height))
            .child(grid)
            .child(settings_scrollbar(&p.scroll))
    }

    pub(in crate::ui) fn project_icon_dialog(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(p) = self.preferences.project_icon.as_ref() else {
            return div().id("project-icon-closed");
        };
        if p.mode == Mode::File {
            return self.project_file_dialog(p, window, cx);
        }
        let group = self.menu == Some(Menu::Group(GroupMenu::Edit));
        let phone = if group {
            unscale_px(window.viewport_size().width) < 544.
        } else {
            self.preferences.phone
        };
        let width = if phone {
            unscale_px(window.viewport_size().width)
        } else {
            512.
        };
        let selected = p.selection(cx);
        let valid = if group {
            self.edited_group(cx).is_some()
        } else {
            selected.is_some()
        };
        let mut tabs = row()
            .flex_none()
            .p(px(2.))
            .rounded(px(8.))
            .bg(self.surface())
            .h(px(28.));
        for (name, mode) in [
            ("Icons", Mode::Icons),
            ("Emoji", Mode::Emoji),
            ("Monogram", Mode::Monogram),
        ] {
            tabs = tabs.child(
                self.settings_control(name, cx, move |this, w, cx| {
                    if let Some(picker) = &mut this.preferences.project_icon {
                        if group && mode != picker.mode && mode != Mode::Icons {
                            picker.no_icon = false;
                        }
                        picker.mode = mode;
                        picker.scroll.set_offset(Point::default());
                    }
                    this.focus.focus(w, cx);
                })
                .tab_index(0)
                .when(group, |s| s.flex_1())
                .h(px(24.))
                .px(px(11.))
                .rounded(px(6.))
                .text_color(self.dim())
                .when(mode == p.mode, |s| s.bg(self.over()).text_color(self.fg()))
                .child(name),
            );
        }
        let mut body = col()
            .id("project-icon-options")
            .when(phone, |s| s.flex_1())
            .w_full()
            .min_h_0()
            .gap(px(16.))
            .overflow_y_scroll()
            .px(px(24.))
            .py(px(24.))
            .items_start()
            .child(
                col()
                    .gap(px(8.))
                    .flex_none()
                    .child(
                        title(if group {
                            "Edit group"
                        } else {
                            "Choose project icon"
                        })
                        .text_size(px(20.))
                        .line_height(px(28.)),
                    )
                    .child(div().text_color(self.dim()).child(if group {
                        "Change the group's name, icon, and color."
                    } else {
                        "Choose an icon, emoji, or monogram."
                    })),
            )
            .when(group, |s| {
                let name = ThreadGroup::normalized_name(&self.query.read(cx).value());
                s.child(
                    col()
                        .w_full()
                        .flex_none()
                        .gap(px(8.))
                        .child(div().font_weight(weight()).child("Name"))
                        .child(self.mark_input(&self.query, "Name", name.is_empty(), window, cx)),
                )
                .child(
                    col()
                        .w_full()
                        .flex_none()
                        .gap(px(8.))
                        .child(row().w_full().child("Preview").child(spacer()).when(
                            !p.no_icon,
                            |r| {
                                r.child(
                                    self.settings_click("clear-group-icon", cx, |this, _, _| {
                                        if let Some(picker) = &mut this.preferences.project_icon {
                                            picker.no_icon = true;
                                            picker.mode = Mode::Icons;
                                        }
                                    })
                                    .text_size(px(12.))
                                    .text_color(self.dim())
                                    .child("Remove icon"),
                                )
                            },
                        ))
                        .child(
                            row()
                                .w_full()
                                .gap(px(8.))
                                .px(px(8.))
                                .h(px(36.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(self.edge())
                                .when(!p.no_icon, |r| {
                                    r.child(self.group_icon(
                                        selected.as_ref().and_then(Mark::group_icon).as_ref(),
                                        16.,
                                    ))
                                })
                                .child(div().min_w_0().flex_1().truncate().child(name))
                                .child(
                                    small()
                                        .text_color(self.dim())
                                        .child(self.group_dialog.count().to_string()),
                                ),
                        ),
                )
            })
            .child(tabs.when(group, |s| s.w_full()));
        if p.mode != Mode::Emoji {
            let mut swatches =
                row()
                    .flex_none()
                    .w_full()
                    .flex_wrap()
                    .gap(px(if group { 0. } else { 6. }));
            for (index, (name, swatch)) in COLORS.into_iter().enumerate() {
                swatches = swatches.child(
                    self.settings_control(format!("color-{name}"), cx, move |this, _, _| {
                        if let Some(picker) = &mut this.preferences.project_icon {
                            picker.color = index;
                        }
                    })
                    .aria_label(name)
                    .tab_index(0)
                    .size(px(24.))
                    .rounded_full()
                    .border_1()
                    .border_color(transparent_black())
                    .when(index == p.color, |s| {
                        s.border_color(self.fg().opacity(0.64))
                    })
                    .focus_visible(|s| s.border_color(self.settings_accent()))
                    .child(div().size(px(16.)).rounded_full().bg(rgb(swatch))),
                );
            }
            body = body.child(
                col()
                    .flex_none()
                    .gap(px(8.))
                    .w_full()
                    .child(
                        small()
                            .font_weight(weight())
                            .text_color(self.dim())
                            .child("Color"),
                    )
                    .child(swatches),
            );
        }
        let content_width = width - if phone { 48. } else { 50. };
        body = match p.mode {
            Mode::Icons => body
                .child(self.mark_input(&p.search, "Search Lucide icons", false, window, cx))
                .child(self.mark_grid(p, content_width, cx)),
            Mode::Emoji => body.child(self.mark_grid(p, content_width, cx)).child(
                col()
                    .flex_none()
                    .w_full()
                    .gap(px(8.))
                    .child(
                        small()
                            .font_weight(weight())
                            .text_color(self.dim())
                            .child("Or paste any emoji"),
                    )
                    .child(self.mark_input(&p.custom, "Custom emoji", !valid, window, cx)),
            ),
            Mode::Monogram => {
                let mark = monogram(&p.letters.read(cx).value()).unwrap_or_else(|| {
                    if group {
                        project_mark(&self.query.read(cx).value()).0
                    } else {
                        project_mark(&self.project_name(Some(p.id))).0
                    }
                });
                body.child(
                    row()
                        .w_full()
                        .flex_none()
                        .gap(px(16.))
                        .py(px(8.))
                        .child(self.project_monogram(
                            &mark,
                            48.,
                            project_color(p.color, self.state.options.light),
                        ))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(6.))
                                .child(div().font_weight(weight()).child("Letters"))
                                .child(self.mark_input(&p.letters, "Letters", !valid, window, cx))
                                .child(
                                    small()
                                        .text_color(self.dim())
                                        .child("One or two letters or numbers."),
                                ),
                        ),
                )
            }
            Mode::File => unreachable!(),
        };
        let cancel = self
            .settings_button("icon-cancel", cx, Self::close_project_icon)
            .tab_index(0)
            .px(px(12.))
            .h(px(32.))
            .when(phone, |s| s.w_full().h(px(36.)))
            .child("Cancel");
        let save = self
            .settings_control("icon-save", cx, move |this, w, cx| {
                if group {
                    if let Some(group) = this.edited_group(cx) {
                        this.act(GroupAction::Apply(Some(group)).into(), w, cx);
                    }
                } else if let Some(mark) = selected.clone() {
                    this.commit_mark(mark, w, cx)
                }
            })
            .when(valid, |s| s.tab_index(0))
            .when(!valid, |s| s.opacity(0.5).cursor_default())
            .px(px(12.))
            .h(px(32.))
            .when(phone, |s| s.w_full().h(px(36.)))
            .bg(self.settings_accent())
            .text_color(rgb(0xffffff))
            .child(if group { "Save" } else { "Save icon" });
        let footer = (if phone {
            col().child(save).child(cancel)
        } else {
            row().justify_end().child(cancel).child(save)
        })
        .flex_none()
        .border_t_1()
        .border_color(self.settings_line())
        .bg(self.bg())
        .gap(px(8.))
        .px(px(24.))
        .py(px(16.));
        let panel = col()
            .id("project-icon-panel")
            .relative()
            .w(px(width))
            .max_h_full()
            .rounded(px(16.))
            .overflow_hidden()
            .border_1()
            .border_color(self.settings_line())
            .when(phone, |s| s.rounded_none().border_0().border_t_1().h_full())
            .bg(self.bg())
            .text_size(px(14.))
            .line_height(px(20.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(body)
            .child(
                self.settings_click("project-icon-close", cx, Self::close_project_icon)
                    .aria_label("Close")
                    .size(px(24.))
                    .absolute()
                    .top(px(12.))
                    .right(px(12.))
                    .child(icon("x")),
            )
            .child(footer);
        self.project_icon_overlay(cx)
            .when(phone, |s| s.p_0().pt(px(48.)))
            .justify_center()
            .child(panel)
    }
    fn project_icon_overlay(&self, cx: &Context<Self>) -> Stateful<Div> {
        col()
            .id("project-icon-overlay")
            .absolute()
            .inset_0()
            .items_center()
            .p(px(16.))
            .occlude()
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.close_project_icon(window, cx);
            }))
    }
}
