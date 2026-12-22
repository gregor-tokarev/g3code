use super::*;
mod expand;
pub(super) use expand::Expansions;
use kit::component::input::{InlineToken, InlineTokenContext, InputContent};

// Rank commands and skills together. A short name wins over a loose
// description hit. Positions use UTF-16 offsets, as in the desktop picker.
fn score(value: &str, query: &str, base: usize, fuzzy: Option<usize>) -> Option<usize> {
    use unicode_normalization::UnicodeNormalization;
    let text = value.to_lowercase().nfc().collect::<String>();
    if text.is_empty() || query.is_empty() {
        return None;
    }
    if text == query {
        return Some(base);
    }
    let penalty = text
        .encode_utf16()
        .count()
        .saturating_sub(query.encode_utf16().count())
        .min(64);
    if text.starts_with(query) {
        return Some(base + 2 + penalty);
    }
    for (start, _) in text.match_indices(query) {
        if base != 40
            && (text[..start].ends_with(['-', '_', '/'])
                || base != 0 && text[..start].ends_with(' '))
        {
            return Some(base + 4 + penalty + 2 * text[..start].encode_utf16().count());
        }
    }
    if let Some(start) = text.find(query) {
        return Some(
            base + if base == 40 { 4 } else { 6 }
                + penalty
                + 2 * text[..start].encode_utf16().count(),
        );
    }
    let mut rank = fuzzy? + penalty;
    let mut chars = text.encode_utf16();
    for (i, ch) in query.encode_utf16().enumerate() {
        rank += chars.position(|c| c == ch)? * if i == 0 { 2 } else { 4 };
    }
    Some(rank)
}

fn skill_rank(s: &SkillInfo, q: &str, slash: bool) -> Option<usize> {
    if slash && (q == "skill" || q == "skill:") {
        return Some(0);
    }
    let needle = if slash {
        q.strip_prefix("skill:").unwrap_or(q)
    } else {
        q
    };
    let scope = if s.source == "Personal" {
        "user"
    } else {
        s.source.as_str()
    };
    [
        score(&s.name, needle, 0, Some(100)),
        score(&s.label, needle, 1, Some(110)),
        score(
            &s.description,
            needle,
            if s.details.is_empty() { 30 } else { 20 },
            None,
        ),
        score(&s.details, needle, 30, None),
        score(scope, needle, 40, None),
    ]
    .into_iter()
    .flatten()
    .min()
    .or_else(|| (slash && "skill".starts_with(q)).then_some(usize::MAX))
}

pub(super) fn suggestions(
    rows: &mut Vec<(String, String, Choice)>,
    skills: &[SkillInfo],
    prefix: char,
    needle: &str,
) {
    use unicode_normalization::UnicodeNormalization;
    let q = needle.trim_start_matches(prefix).nfc().collect::<String>();
    let slash = prefix == '/';
    let mut found = vec![];
    if !q.is_empty() {
        for (label, hint, action) in rows.drain(..) {
            let name = label.trim_start_matches('/');
            let Some(rank) = [score(name, &q, 0, Some(100)), score(&hint, &q, 20, None)]
                .into_iter()
                .flatten()
                .min()
            else {
                continue;
            };
            let group = usize::from(!matches!(name, "model" | "side" | "btw" | "clear"));
            found.push((rank, group, name.to_owned(), (label, hint, action)));
        }
    }
    for skill in skills {
        if prefix == ':' && skill.instructions.is_none() {
            continue;
        }
        let rank = if q.is_empty() {
            0
        } else if let Some(rank) = skill_rank(skill, &q, slash) {
            rank
        } else {
            continue;
        };
        let label = if slash {
            format!("/skill:{}", skill.label)
        } else {
            skill.label.clone()
        };
        let key = if slash {
            skill.name.to_lowercase()
        } else {
            format!("{}\0{}", skill.label.to_lowercase(), skill.name)
        };
        found.push((
            rank,
            2,
            key,
            (
                label,
                skill.description.clone(),
                Choice::Command(Act::Insert(format!("${}", skill.name))),
            ),
        ));
    }
    if !q.is_empty() {
        found.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    }
    rows.extend(found.into_iter().map(|(_, _, _, row)| row));
}

pub(super) fn tokens(
    mut content: InputContent,
    skills: &[SkillInfo],
    include_last: bool,
) -> InputContent {
    if skills.is_empty() || !trigger::has_symbol(content.text()) {
        return content;
    }
    let text = content.text().clone();
    for (start, after) in trigger::skill_symbols(&text) {
        if content.tokens().len() >= 128 {
            break;
        }
        if start != 0 && !text[..start].ends_with(trigger::boundary) {
            continue;
        }
        let end = text[after..]
            .find(trigger::boundary)
            .map_or(text.len(), |n| after + n);
        if (!include_last && end == text.len())
            || content
                .tokens()
                .iter()
                .any(|t| t.range().start < end && start < t.range().end)
        {
            continue;
        }
        let name = &text[after..end];
        if let Some(skill) = skills.iter().find(|s| s.name == name) {
            let token = InlineToken::new(format!("skill:{name}"), text[start..end].to_owned())
                .with_label(skill.label.clone());
            if let Ok(next) = content.clone().with_token(start..end, token) {
                content = next;
            }
        }
    }
    content
}

pub(in crate::ui) fn chip(token: &InlineTokenContext, hovered: Option<usize>, cx: &App) -> Div {
    let color = rgb(if Theme::global(cx).is_dark() {
        0xde6fea
    } else {
        0x9725aa
    });
    row()
        .h(token.line_height())
        .max_w(token.available_width())
        .cursor_pointer()
        .gap(px(3.))
        .text_color(color)
        .font_weight(FontWeight::NORMAL)
        .when(token.is_selected(), |s| {
            let inset = (token.line_height() - px(18.)) * 0.5;
            s.relative().underline().child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(inset)
                    .h(px(18.))
                    .rounded(px(5.))
                    .border_2()
                    .border_color(rgb(0x346bf1)),
            )
        })
        .child(icon("box").size(px(14.)).text_color(color))
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(hovered == Some(token.range().start), |s| s.underline())
                .child(token.token().label().clone()),
        )
}

impl Workspace {
    pub(in crate::ui) fn hovered_skill(&self, id: Id) -> Option<usize> {
        self.skill_hover
            .filter(|(owner, _)| *owner == id)
            .map(|(_, start)| start)
    }

    pub(in crate::ui) fn hover_skill(
        &mut self,
        id: Id,
        event: &kit::component::input::InlineTokenHoverEvent,
        cx: &mut Context<Self>,
    ) {
        if event.token().id().starts_with("skill:") {
            let key = (id, event.range().start);
            if event.is_hovered() {
                self.skill_hover = Some(key);
            } else if self.skill_hover == Some(key) {
                self.skill_hover = None;
            }
            cx.notify();
        }
    }
    pub(in crate::ui) fn skill_overlay(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let (owner, name, bounds) = self.skill_preview.as_ref()?;
        let skill = self
            .skills_for(Some(*owner))
            .iter()
            .find(|s| &s.name == name)?;
        let details = if skill.details.is_empty() {
            &skill.description
        } else {
            &skill.details
        };
        let viewport = window.viewport_size();
        let w = px(384.).min(viewport.width - px(16.));
        let max_h = px(320.).min((viewport.height - px(132.)).max(px(20.)));
        let phone = viewport.width < px(640.);
        let provider = self.skill_provider(*owner).to_owned();
        let button = row()
            .id("skill-instructions")
            .h(px(if phone { 32. } else { 28. }))
            .text_size(px(if phone { 16. } else { 14. }))
            .px(px(10.))
            .border_1()
            .border_color(self.fg().opacity(0.13))
            .rounded(px(8.))
            .font_weight(weight())
            .child("View instructions");
        let button = if let (Some(path), Some(id)) = (skill.instructions.clone(), self.selected) {
            button
                .cursor_pointer()
                .bg(self.fg().opacity(0.035))
                .hover(|s| s.bg(self.over()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.skill_preview = None;
                    if this.selected == Some(id) && this.guard_document(id, window, cx) {
                        this.request_file_from(id, path.clone(), false, provider.clone());
                    }
                    cx.notify();
                }))
        } else {
            self.with_hint(
                button.text_color(self.dim()),
                "skill-instructions",
                "Instructions are outside this workspace.".into(),
                true,
                cx,
            )
        };
        let card = col()
            .id("skill-preview")
            .occlude()
            .w(w)
            .px(px(20.))
            .py(px(16.))
            .gap(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(self.edge())
            .child(self.reference_background())
            .text_color(self.fg())
            .text_size(px(14.))
            .line_height(px(20.))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.skill_preview = None;
                cx.notify();
            }))
            .child(
                div()
                    .font_weight(weight())
                    .truncate()
                    .child(super::format_skill_label(skill)),
            )
            .child(
                div()
                    .id("skill-description")
                    .max_h(max_h)
                    .overflow_y_scroll()
                    .whitespace_normal()
                    .child(details.clone()),
            )
            .child(row().child(button));
        Some(
            anchored()
                .anchor(Anchor::BottomCenter)
                .attach(*bounds, Anchor::TopCenter)
                .offset(point(px(0.), px(-2.)))
                .snap_to_window_with_margin(px(5.))
                .child(card)
                .into_any_element(),
        )
    }
}

#[derive(Default)]
pub(in crate::ui) struct Catalog {
    provider: String,
    request: Option<u64>,
    entries: Vec<SkillInfo>,
}

impl Workspace {
    fn skill_provider(&self, owner: Id) -> &str {
        &self
            .side_selection(owner)
            .unwrap_or_else(|| self.composer_selection())
            .provider
    }

    pub(in crate::ui) fn skills_for(&self, owner: Option<Id>) -> &[SkillInfo] {
        let Some(id) = owner.or(self.selected) else {
            return &[];
        };
        self.catalogs
            .get(&id)
            .filter(|catalog| catalog.provider == self.skill_provider(id))
            .map_or(&[], |catalog| catalog.entries.as_slice())
    }

    pub(super) fn skills_pending(&self, id: Id) -> bool {
        self.catalogs.get(&id).is_some_and(|s| s.request.is_some())
    }

    pub(in crate::ui) fn discover_skills(&mut self, id: Id) {
        let thread = self.queue.thread(id).unwrap_or(id);
        let provider = self.skill_provider(id).to_owned();
        if self
            .catalogs
            .get(&id)
            .is_some_and(|s| s.provider == provider && s.request.is_some())
        {
            return;
        }
        let action = if self.state.client_scopes.is_some() {
            WorkspaceAction::SkillCatalog
        } else {
            WorkspaceAction::ProviderSkills {
                provider: provider.clone(),
                instructions: None,
            }
        };
        match self.client.send(Request::Workspace(thread, action)) {
            Ok(serial) => {
                // Keep at most the visible main/side catalogs, including empty results.
                self.catalogs
                    .retain(|key, _| Some(*key) == self.selected || *key == id);
                let catalog = self.catalogs.entry(id).or_default();
                if catalog.provider != provider {
                    catalog.entries.clear();
                    catalog.provider = provider;
                }
                catalog.request = Some(serial);
            }
            Err(e) => self.toast = Some(e.to_string()),
        }
    }

    pub(in crate::ui) fn completion_result(
        &mut self,
        serial: u64,
        event: &mut api::Event,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.pending_paths == Some(serial) {
            self.pending_paths = None;
            if let api::Event::Workspace(id, WorkspaceResult::MentionPaths(paths)) = event
                && self.selected == Some(*id)
            {
                self.mention_paths = std::mem::take(paths);
                self.suggest(false, cx);
                return true;
            }
        }
        let Some((&owner, catalog)) = self
            .catalogs
            .iter_mut()
            .find(|(_, c)| c.request == Some(serial))
        else {
            return false;
        };
        catalog.request = None;
        let api::Event::Workspace(id, WorkspaceResult::SkillCatalog(skills)) = event else {
            return false;
        };
        if self.queue.thread(owner).unwrap_or(owner) != *id {
            return true;
        }
        catalog.entries = std::mem::take(skills);
        let skills = self.skills_for(Some(owner));
        if !skills.is_empty()
            && let Some((_, _, input)) = self.reply_context(owner)
        {
            let state = input.read(cx);
            if trigger::has_symbol(&state.value()) {
                let content = tokens(state.content(), skills, false);
                input.update(cx, |s, cx| {
                    let _ = s.set_tokens(content, cx);
                });
            }
        }
        if self.completing(owner) {
            self.suggest(false, cx);
        }
        true
    }
}
