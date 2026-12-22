//! The @ picker interleaves workspace results and references. A reference to
//! a model names it in the prompt. It never changes the thread's selection.
use super::*;
use kit::component::input::{InlineToken, InputContent};
use std::cmp::Reverse;
use unicode_normalization::UnicodeNormalization;

fn instance(provider: &Provider) -> String {
    match provider.name.as_str() {
        "Claude" => "claudeAgent".into(),
        "Codex" => "codex".into(),
        name => name.into(),
    }
}

type Row = (String, String, Choice);

impl Workspace {
    fn model_mentions(&self, needle: &str) -> Vec<Row> {
        let spaced = needle.replace([':', '/'], " ").nfc().collect::<String>();
        let split = spaced.replace('-', " ");
        if split.chars().filter(|c| !c.is_whitespace()).take(2).count() < 2 {
            return vec![];
        }
        let providers = self.picker_providers();
        for words in [spaced.as_str(), split.as_str()] {
            let mut matches = vec![];
            for &p in &providers {
                let display = self.preference(&format!("provider-label.{}", p.name), &p.name);
                let driver = p.driver_name();
                for model in self.catalog(p) {
                    if model.hidden || !Self::current_model(p, &model.slug) {
                        continue;
                    }
                    let haystack = format!("{} {driver} {display}", model.name)
                        .to_lowercase()
                        .nfc()
                        .collect::<String>();
                    if !words.split_whitespace().all(|token| {
                        haystack
                            .match_indices(token)
                            .any(|(i, _)| !haystack[..i].ends_with(char::is_alphanumeric))
                    }) {
                        continue;
                    }
                    if let Some(rank) =
                        menus::model_rank(words, &model.name, driver, display, &model.slug, false)
                    {
                        matches.push((
                            rank,
                            (
                                model.name,
                                display.to_owned(),
                                Choice::Model {
                                    driver: driver.into(),
                                    source: format!("model:{}/{}", instance(p), model.slug),
                                },
                            ),
                        ));
                    }
                }
            }
            if !matches.is_empty() {
                matches.sort_by_key(|(rank, _)| *rank);
                return matches.into_iter().take(8).map(|(_, row)| row).collect();
            }
            if spaced == split {
                break;
            }
        }
        Vec::new()
    }

    pub(super) fn mention_choices(&self, current: &Thread, needle: &str, cx: &App) -> Vec<Row> {
        let mut rows = Vec::new();
        // A bare @ opens the file list. A search puts matching thread,
        // machine, provider and project choices above the file results.
        let query = thread_search::fold(needle);
        if !query.is_empty() {
            let filter = menus::PaletteQuery::thread_filter(&query);
            let hosts = self.reference_hosts(cx).collect::<Vec<_>>();
            let hidden = sidebar::moved_copies(hosts.iter().flat_map(|&owner| {
                owner
                    .state
                    .threads
                    .iter()
                    .filter(|t| !t.unsent && !t.side_chat && t.section != Section::Archived)
                    .map(move |t| (owner, t))
            }));
            let mut matches = Vec::new();
            let mut misses = Vec::new();
            for owner in hosts {
                for t in &owner.state.threads {
                    if t.unsent
                        || t.section == Section::Archived
                        || hidden.contains(&(owner.host_id, t.id))
                        || owner.host_id == self.host_id && t.id == current.id
                        || t.side_chat
                            && (owner.host_id != self.host_id || t.parent != Some(current.id))
                    {
                        continue;
                    }
                    let title = thread_search::fold(&t.title);
                    let fields = owner
                        .thread_branch(t)
                        .map(thread_search::fold)
                        .into_iter()
                        .collect::<Vec<_>>();
                    if let Some(score) = filter.score(&title, &fields, false) {
                        matches.push((score, owner, t));
                    } else if filter.matches_thread_id(t.id) {
                        matches.push((600, owner, t));
                    } else {
                        misses.push((owner, t, title, fields));
                    }
                }
            }
            if matches.is_empty() {
                matches.extend(misses.into_iter().filter_map(|(owner, t, title, fields)| {
                    filter
                        .score(&title, &fields, true)
                        .map(|score| (score, owner, t))
                }));
            }
            let time = now();
            matches.sort_by_cached_key(|(score, owner, t)| {
                Reverse(owner.thread_search.usage.title_key(t, *score, time, None))
            });
            for (_, owner, t) in matches.into_iter().take(5) {
                let environment =
                    (owner.host_id != self.host_id).then_some(owner.state.environment_id);
                let desc = if environment.is_some() {
                    format!("Thread on {}", owner.desktop_host_name(cx))
                } else if t.side_chat {
                    "Side chat".to_owned()
                } else {
                    "Thread".to_owned()
                };
                rows.push((
                    t.title.clone(),
                    desc,
                    Choice::Thread(ThreadReference {
                        environment,
                        thread: t.id,
                    }),
                ));
            }
            if self.links_on() {
                for link in self
                    .state
                    .links
                    .iter()
                    .filter(|link| thread_search::fold(&link.name).contains(&query))
                    .take(5)
                {
                    rows.push((
                        link.name.clone(),
                        "Machine".into(),
                        Choice::Machine(link.id),
                    ));
                }
            }
            rows.extend(self.model_mentions(needle));
            for p in self
                .state
                .projects
                .iter()
                .filter(|p| {
                    thread_search::fold(&p.name).contains(&query)
                        || p.path.file_name().is_some_and(|name| {
                            thread_search::fold(&name.to_string_lossy()).contains(&query)
                        })
                })
                .take(5)
            {
                rows.push((
                    p.name.clone(),
                    p.path.display().to_string(),
                    Choice::Project(p.path.clone()),
                ));
            }
        }
        for (path, folder) in reference::matching_paths(&self.mention_paths, needle)
            .into_iter()
            .take(60)
        {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .nfc()
                .collect();
            let parent = path
                .parent()
                .map(|p| p.to_string_lossy().nfc().collect())
                .unwrap_or_default();
            rows.push((name, parent, Choice::Path(path.clone(), *folder)));
        }
        rows
    }

    // Resolve only exact model and project links belonging to this server.
    // Do not turn a pasted arbitrary path into an attachment.
    pub(in crate::ui) fn mention_tokens(&self, mut content: InputContent) -> InputContent {
        let text = content.text().clone();
        let mut insert = |start: usize, id: String, label: String, source: &str| {
            let end = start + source.len();
            if content.tokens().len() >= 128
                || content
                    .tokens()
                    .iter()
                    .any(|t| t.range().start < end && start < t.range().end)
            {
                return;
            }
            let token = InlineToken::new(id, source.to_owned()).with_label(label);
            if let Ok(next) = content.clone().with_token(start..end, token) {
                content = next;
            }
        };
        if text.contains("](/") {
            for project in &self.state.projects {
                let marker = reference::mention(&project.path);
                for (i, _) in text.match_indices(&marker) {
                    insert(
                        i,
                        format!("project:{}", project.id),
                        project.path.file_name().map_or_else(
                            || project.name.clone(),
                            |s| s.to_string_lossy().into_owned(),
                        ),
                        &marker,
                    );
                }
            }
        }
        if text.contains("model:") {
            for p in &self.state.providers {
                let prefix = format!("model:{}/", instance(p));
                if !text.contains(&prefix) {
                    continue;
                }
                let catalog = self.catalog(p);
                for (start, _) in text.match_indices(&prefix) {
                    if start != 0
                        && !text[..start]
                            .ends_with(|c: char| c.is_whitespace() || ",([\"'".contains(c))
                    {
                        continue;
                    }
                    let rest = &text[start + prefix.len()..];
                    let Some(model) = catalog
                        .iter()
                        .filter(|m| {
                            !m.slug.is_empty()
                                && rest.strip_prefix(&m.slug).is_some_and(|tail| {
                                    tail.is_empty()
                                        || tail.starts_with(|c: char| {
                                            c.is_whitespace() || ",)]\"'.;:!?".contains(c)
                                        })
                                })
                        })
                        .max_by_key(|m| m.slug.len())
                    else {
                        continue;
                    };
                    let marker = &text[start..start + prefix.len() + model.slug.len()];
                    insert(
                        start,
                        format!("model:{}", p.driver_name()),
                        model.name.clone(),
                        marker,
                    );
                }
            }
        }
        content
    }

    pub(super) fn reference_background(&self) -> Div {
        let background = self.backdrop.menu_background();
        let surface = if background.is_some() {
            self.composer_glass()
        } else {
            self.surface()
        };
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .rounded(px(8.))
            .children(background)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(8.))
                    .bg(surface)
                    .border_1()
                    .border_color(self.fg().opacity(0.09)),
            )
    }

    pub(in crate::ui) fn model_reference_overlay(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let (token, bounds) = self.model_preview.as_ref()?;
        let source = token.text();
        let (id, _) = source.strip_prefix("model:")?.split_once('/')?;
        let p = self.state.providers.iter().find(|p| instance(p) == id)?;
        let display = self.preference(&format!("provider-label.{}", p.name), &p.name);
        let below =
            bounds.top() < px(109.) && window.viewport_size().height - bounds.bottom() >= px(109.);
        let (anchor, target, offset) = if below {
            (Anchor::TopCenter, Anchor::BottomCenter, 4.)
        } else {
            (Anchor::BottomCenter, Anchor::TopCenter, -2.)
        };
        let card = col()
            .id("model-mention")
            .occlude()
            .w(px(384.).min(window.viewport_size().width - px(16.)))
            .px(px(20.))
            .py(px(16.))
            .gap(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(self.edge())
            .child(self.reference_background())
            .text_color(self.fg())
            .text_size(px(14.))
            .line_height(px(20.))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.model_preview = None;
                cx.notify();
            }))
            .child(
                div()
                    .font_weight(weight())
                    .truncate()
                    .child(token.label().clone()),
            )
            .child(
                div()
                    .text_color(self.dim())
                    .truncate()
                    .child(display.to_owned()),
            )
            .child(
                div()
                    .font_family(self.code_font().to_owned())
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(self.dim())
                    .whitespace_normal()
                    .child(source.clone()),
            );
        Some(
            anchored()
                .anchor(anchor)
                .attach(*bounds, target)
                .offset(point(px(0.), px(offset)))
                .snap_to_window_with_margin(px(8.))
                .child(card)
                .into_any_element(),
        )
    }
}
