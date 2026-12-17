use super::*;
use std::{cell::Cell, rc::Rc};
use unicode_normalization::UnicodeNormalization;

mod agents;

struct MessageLayout {
    side: bool,
    compact: bool,
    copies: MessageCopies,
    links: MessageCopies,
}

enum CopyTarget<'a> {
    Message(&'a MessageCopies),
    PromptLink(&'a MessageCopies),
}

// Group hover styles disappear on a keypress. The desktop keeps the
// message controls visible under a stationary pointer, including on Copy.
#[derive(gpui::IntoElement)]
struct MessageRow {
    id: Id,
    body: Div,
    hovered: Rc<Cell<bool>>,
}

impl RenderOnce for MessageRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = format!("message-hover-{}", self.id);
        let hover = window.use_keyed_state(id.clone(), cx, |_, _| false);
        self.hovered.set(*hover.read(cx));
        self.body
            .id(id)
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(move |inside, _, cx| {
                hover.update(cx, |value, cx| {
                    *value = *inside;
                    cx.notify();
                });
            })
    }
}

#[derive(gpui::IntoElement)]
struct MessageTools {
    message: Id,
    actions: Div,
    stamp: Stateful<Div>,
    user: bool,
    timestamps: bool,
    hovered: Rc<Cell<bool>>,
}

impl RenderOnce for MessageTools {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = format!("message-actions-{}", self.message);
        let (focus, _) = local_focus(id.clone().into(), window, cx);
        let reveal = self.hovered.get() || focus.contains_focused(window, cx);
        let actions = self.actions.when(!reveal, |s| s.opacity(0.));
        let row = row()
            .id(id)
            .track_focus(&focus)
            .w_full()
            .gap(px(8.))
            .gap_y(px(2.))
            .flex_wrap()
            .when(!self.timestamps && !reveal, |s| s.opacity(0.));
        if self.user {
            row.justify_end().child(self.stamp).child(actions)
        } else {
            row.child(actions).child(self.stamp)
        }
    }
}

// A shared prompt carries only its visible text, including the labels of
// context chips. Never include attachments, internal references or history.
pub(in crate::ui) fn link_prompt(text: &str) -> Option<&str> {
    let text = text.trim_end();
    let body = text.trim_start();
    let command = body
        .split_whitespace()
        .next()?
        .strip_prefix('/')
        .is_some_and(|name| !name.is_empty() && !name.contains('/'));
    let prompt = if text.contains('\n') && !command {
        let blank = &text[..text.len() - body.len()];
        &text[blank.rfind('\n').map_or(0, |i| i + 1)..]
    } else {
        body
    };
    if prompt.encode_utf16().take(8001).count() > 8000 {
        return None;
    }
    // The hosted app rejects links containing only invisible characters.
    prompt
        .chars()
        .any(|c| {
            !c.is_control()
                && !c.is_whitespace()
                && !matches!(c as u32,
            0xad | 0x34f | 0x61c | 0x115f..=0x1160 | 0x17b4..=0x17b5 |
            0x180b..=0x180f | 0x200b..=0x200f | 0x202a..=0x202e |
            0x2060..=0x206f | 0x3164 | 0xfe00..=0xfe0d | 0xfeff | 0xffa0 |
            0xfff0..=0xfffb | 0x1bca0..=0x1bca3 | 0x1d173..=0x1d17a |
            0xe0000..=0xe0fff)
        })
        .then_some(prompt)
}

pub(in crate::ui) fn prompt_url(
    prompt: &str,
    repo: Option<&str>,
    selection: Option<(&str, &str)>,
) -> String {
    const BASE: &str = "https://app.t3.codes/new?";
    let mut url = url::form_urlencoded::Serializer::for_suffix(BASE.to_owned(), BASE.len());
    url.append_pair("prompt", prompt);
    if let Some(repo) = repo {
        url.append_pair("repo", repo);
    }
    if let Some((provider, model)) = selection {
        url.append_pair("provider", provider);
        if !matches!(model, "" | "default") {
            url.append_pair("model", model);
        }
    }
    url.finish()
}

// A blank line inside an open Markdown fence does not end the block.
fn finished_blocks(text: &str) -> &str {
    let mut fence = None;
    let mut end = 0;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        offset += line.len();
        let trimmed = line.trim();
        if let Some((marker, len)) = fence {
            if trimmed.len() >= len && trimmed.bytes().all(|b| b == marker) {
                fence = None;
                end = offset;
            }
        } else if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let marker = trimmed.as_bytes()[0];
            fence = Some((marker, trimmed.bytes().take_while(|&b| b == marker).count()));
        } else if trimmed.is_empty() && line.ends_with('\n') {
            end = offset;
        }
    }
    text[..end].trim_end()
}

pub(in crate::ui) fn elapsed(seconds: i64) -> String {
    if seconds < 60 {
        format!("{}s", seconds.max(0))
    } else if seconds < 3600 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{}h {}m", seconds / 3600, seconds % 3600 / 60)
    }
}

fn completed_command(m: &Message) -> bool {
    matches!(m.role, api::Role::Activity) && m.text.starts_with("$ ")
}

fn selection_change(old: &Selection, new: &Selection) -> Option<String> {
    let name = |value: &Selection| {
        if value.model.is_empty() {
            value.provider.clone()
        } else {
            model_name(&value.model)
        }
    };
    let effort = |value: &str| match value {
        "" => "Default".to_string(),
        "xhigh" => "Extra High".to_string(),
        _ => {
            let mut text = value.to_owned();
            if let Some(letter) = text.get_mut(..1) {
                letter.make_ascii_uppercase()
            }
            text
        }
    };
    if old.provider != new.provider || old.model != new.model {
        Some(format!("{} → {}", name(old), name(new)))
    } else if old.effort != new.effort {
        Some(format!("{} → {}", effort(&old.effort), effort(&new.effort)))
    } else {
        None
    }
}

impl Workspace {
    pub(in crate::ui) fn prompt_color(&self) -> Rgba {
        self.scheme_color(
            "bubble",
            rgb(if self.state.options.light {
                0xebebed
            } else {
                0x1e1e1e
            }),
        )
    }

    fn prompt_content(
        &self,
        body: Div,
        m: &Message,
        content: impl IntoElement,
        scroll: &ScrollHandle,
        cx: &Context<Self>,
    ) -> Div {
        if !matches!(m.role, api::Role::User) {
            return body.child(content);
        }
        let id = m.id;
        if m.agent_origin {
            return body.child(
                div()
                    .id(format!("agent-body-{id}"))
                    .when(!self.finding_thread(), |s| {
                        s.max_h(px(384.)).overflow_y_scroll()
                    })
                    .child(content),
            );
        }
        let tall = self.tall_prompts.contains(&id);
        let expanded = self.expanded_prompts.contains(&id);
        let folded = tall && !expanded;
        let weak = cx.weak_entity();
        let fill = self.prompt_color();
        let viewport = col()
            .relative()
            .min_w_0()
            .flex_none()
            .when(folded, |s| s.max_h(px(176.)).overflow_hidden())
            // Measure the unclipped child. Wrapping, code blocks, lists and font
            // preferences can all change the height of a message after it loads.
            .child(div().flex_none().min_w_0().child(content))
            .on_children_prepainted(move |children, window, _| {
                let Some(bounds) = children.first() else {
                    return;
                };
                let measured = bounds.size.height >= px(352.);
                if measured != tall {
                    let weak = weak.clone();
                    window.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if measured {
                                this.tall_prompts.insert(id);
                            } else {
                                this.tall_prompts.remove(&id);
                            }
                            cx.notify();
                        });
                    });
                }
            })
            .when(folded, |s| {
                s.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(28.))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(fill.opacity(0.), 0.),
                            linear_color_stop(fill, 1.),
                        )),
                )
            });
        let body = body.child(viewport);
        if !tall {
            return body;
        }
        let scroll = scroll.clone();
        body.child(
            row().justify_end().child(
                row()
                    .id(format!("prompt-fold-{id}"))
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                    .aria_expanded(expanded)
                    .cursor_pointer()
                    .h(px(24.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .font_weight(weight())
                    .text_color(self.dim())
                    .hover(|s| s.bg(self.fg().opacity(0.04)).text_color(self.fg()))
                    .child(if expanded {
                        "Show less"
                    } else {
                        "Show full message"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.expanded_prompts.remove(&id) {
                            this.expanded_prompts.insert(id);
                        }
                        if scroll.max_offset().y + scroll.offset().y < px(60.) {
                            scroll.scroll_to_bottom();
                        }
                        cx.notify();
                    })),
            ),
        )
    }

    pub(in crate::ui) fn message_timeline(
        &self,
        thread: &api::Thread,
        pad: f32,
        max_width: f32,
        window: &Window,
        side: Option<(&[Message], &ScrollHandle)>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let compact = window.viewport_size().width < px(640.);
        let (messages, scroll) = side.unwrap_or((&self.messages, &self.timeline));
        let side = side.is_some();
        let transcript = reply::Transcript::default();
        let layout = MessageLayout {
            side,
            compact,
            copies: MessageCopies::default(),
            links: MessageCopies::default(),
        };
        let highlight = if side { None } else { self.highlight };
        let error_banner = !side && self.thread_failure(thread).is_some();
        let banner = thread.section != Section::Archived
            && (self.setup_banner_provider().is_some()
                || error_banner
                || self.failed_provider().is_some_and(|p| {
                    self.provider_failure(p).is_some_and(|message| {
                        !self
                            .dismissed_provider_failures
                            .contains(&(p.name.clone(), message))
                    })
                }));
        let top_fade = !side && !thread.side_chat && !self.in_workflow_transcript() && !banner;
        let has_queue = !side
            && (!thread.queue.is_empty()
                || self.queue.editing(thread.id).is_some()
                || self.saving_follow_up(thread).is_some());
        let bottom = if has_queue {
            if compact { 18. } else { 24. }
        } else if thread.running {
            38.
        } else {
            25.
        };
        // At the drawer's maximum height the timeline can be shorter than
        // its padding. Reserve the whole composer before adding those insets.
        let top = if top_fade {
            24.
        } else if compact && banner && error_banner {
            12.
        } else {
            16.
        };
        let padding = if !side && self.console.is_some() && !self.terminal_in_panel() {
            let free =
                f32::from(window.viewport_size().height - self.composer_bounds.get().size.height)
                    - self.terminal_height(window)
                    - 52.
                    - if compact { 16. } else { 20. };
            (free / (top + bottom)).clamp(0., 1.)
        } else {
            1.
        };
        let mut timeline = col()
            .id(if side { "side-timeline" } else { "timeline" })
            .track_focus(if side {
                &self.area_focus.side_transcript
            } else {
                &self.area_focus.transcript
            })
            .flex_1()
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .items_center()
            .px(px(pad))
            .pt(px(top * padding))
            .pb(px(bottom * padding))
            .when(!side, |s| {
                s.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, w, cx| {
                        if w.viewport_size().width < px(640.)
                            && this.queue_input().read(cx).focus_handle(cx).is_focused(w)
                        {
                            this.area_focus.conversation.focus(w, cx);
                            cx.notify();
                        }
                    }),
                )
            })
            .when(thread.side_chat, |s| {
                s.child(self.side_origin(thread, max_width, compact, cx))
            })
            .when(side, |s| {
                s.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        if window.viewport_size().width < px(640.)
                            && this.side_input_focused(window, cx)
                        {
                            this.area_focus.conversation.focus(window, cx);
                            cx.notify();
                        }
                    }),
                )
            })
            .children(self.workflow_thread_marker(thread.id))
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()));
        let font = match self.state.options.font_size {
            0 => 14.,
            v => v as f32,
        };
        let current_turn = messages
            .iter()
            .rposition(|m| matches!(m.role, api::Role::User) && m.steered_turn.is_none());
        let compact_request = |message: &Message| {
            matches!(message.role, api::Role::User)
                && message.files.is_empty()
                && message.text.trim().eq_ignore_ascii_case("/compact")
                && message.selection.as_ref().is_some_and(|selection| {
                    matches!(self.driver_for(&selection.provider), "Codex" | "Claude")
                })
        };
        let pending = self.questions.get(&thread.id);
        let streaming = self
            .state
            .options
            .project_setting(
                Some(thread.project.unwrap_or_else(Id::nil)),
                "response-streaming",
            )
            .unwrap_or("Show finished paragraphs");
        let activity = self.preference("activity", "Show all");
        let mut collapse_until = 0;
        let mut commands_end = 0;
        let mut after_status = None;
        let mut previous_selection = None;
        let agents = self.turn_agents(thread.id);
        for (i, m) in messages.iter().enumerate() {
            if let Some(page) = &m.html {
                let width = match self.preference("html-preview-width", "Match chat") {
                    "Wide" => max_width.max(1152.),
                    "Full" => f32::MAX,
                    _ => max_width,
                };
                timeline = timeline.child(self.html_row(m.id, page, width, cx));
                continue;
            }
            let user = matches!(m.role, api::Role::User);
            let next = messages.get(i + 1);
            let last = next.is_none();
            let mut item = col()
                .w_full()
                .max_w(px(max_width))
                .min_w_0()
                .flex_none()
                .text_size(px(font))
                .line_height(px(font * 1.625))
                .when(
                    highlight == Some(m.id)
                        && matches!(
                            m.role,
                            api::Role::Activity
                                | api::Role::Compaction
                                | api::Role::Divider
                                | api::Role::Notice
                                | api::Role::Error
                        ),
                    |s| s.bg(rgba(0xe4b33024)).rounded(px(8.)),
                );
            // Keep every byte in history. Only the live view delays text, and
            // approval context and search results must stay readable.
            let streaming_reply = thread.running
                && pending.is_none()
                && matches!(m.role, api::Role::Assistant)
                && current_turn.is_some_and(|start| i > start)
                && highlight != Some(m.id);
            // Zen shows only the final answer at each reply boundary. Keep
            // attachments, approval context and a directly revealed result.
            let zen_hidden = activity == "Zen"
                && matches!(m.role, api::Role::Assistant)
                && m.files.is_empty()
                && highlight.is_none()
                && (streaming_reply
                    || messages[i + 1..]
                        .iter()
                        .take_while(|n| !matches!(n.role, api::Role::User | api::Role::Divider))
                        .any(|n| matches!(n.role, api::Role::Assistant | api::Role::Plan)));
            let text = match streaming {
                "Wait for the full response" if streaming_reply => "",
                "Show finished paragraphs" if streaming_reply && last => finished_blocks(&m.text),
                _ => &m.text,
            };
            if zen_hidden
                || i < collapse_until
                || (streaming_reply && text.is_empty() && m.files.is_empty())
            {
                // Keep the same child indices for scroll_to_top_of_item when Find reveals a message.
                if !self.state.options.hide_activity || !matches!(m.role, api::Role::Activity) {
                    timeline = timeline.child(item);
                }
                continue;
            }
            if compact_request(m) || matches!(m.role, api::Role::Compaction) {
                // Keep one scroll target per history item, but show a single
                // divider for both the typed command and provider response.
                if !user || !next.is_some_and(|n| matches!(n.role, api::Role::Compaction)) {
                    let live = thread.running && current_turn.is_some_and(|start| start <= i);
                    let label = match (user, live, m.text.as_str()) {
                        (true, true, _) => "Compacting context",
                        (true, false, _) => "Context compaction",
                        (_, false, "Compacting context") => "Context compaction stopped",
                        (_, _, text) => text,
                    };
                    let rule = || div().flex_1().h(px(1.)).bg(self.edge());
                    item = item.pb(px(16.)).child(
                        row()
                            .gap(px(12.))
                            .py(px(4.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(self.dim())
                            .child(rule())
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(icon("minimize-2").size(px(12.)))
                                    .child(label.to_owned()),
                            )
                            .child(rule()),
                    );
                }
                timeline = timeline.child(item);
                continue;
            }
            if matches!(m.role, api::Role::Divider) {
                previous_selection = None;
            }
            if let Some(selection) = m.selection.as_deref()
                && let Some(old) = previous_selection.replace(selection)
            {
                let handoff = m.resumed_from.is_some_and(|notice| {
                    i > 0
                        && messages[i - 1].id == notice
                        && messages[i - 1].interrupted_prompt.is_some()
                        && !(last && thread.running && thread.sessions.is_empty())
                });
                if handoff {
                    item = item.child(self.context_handoff(old, selection));
                } else if let Some(change) = selection_change(old, selection) {
                    let line = || div().flex_1().h(px(1.)).bg(self.surface());
                    item = item.child(
                        row()
                            .h(px(40.))
                            .gap(px(16.))
                            .text_size(px(11.))
                            .text_color(self.dim())
                            .child(line())
                            .child(div().max_w(relative(0.8)).truncate().child(change))
                            .child(line()),
                    );
                }
            }
            match m.role {
                api::Role::Activity => {
                    if self.state.options.hide_activity {
                        continue;
                    }
                    // Keep a row for hidden activity so that thread Find can reveal it by index.
                    if highlight != Some(m.id)
                        && (activity == "Zen"
                            || (activity == "Hide successful" && !(thread.running && last)))
                    {
                        timeline = timeline.child(item);
                        continue;
                    }
                    let in_active_turn =
                        thread.running && current_turn.is_none_or(|start| i > start);
                    if i >= commands_end && !in_active_turn && completed_command(m) {
                        // Each command keeps its own scroll target, even when the group is closed.
                        let count = messages[i..]
                            .iter()
                            .take_while(|m| completed_command(m))
                            .count();
                        commands_end = i + count;
                        let key = format!("command-group-{}", m.id);
                        let expanded = self.folded.contains(&key)
                            || messages[i..commands_end]
                                .iter()
                                .any(|m| highlight == Some(m.id));
                        item = item.child(self.command_header(m, count, key, expanded, cx));
                        if !expanded {
                            collapse_until = commands_end;
                            item = item.pb(px(8.));
                        }
                    }
                    if i >= collapse_until {
                        let grouped = i < commands_end;
                        if let Some(progress) = m.text.strip_prefix("Provider retry · ") {
                            // A steer is another user message in the current run.
                            // It doesn't mean a provider retry has succeeded.
                            let outcome =
                                messages[i + 1..].iter().find(|n| n.steered_turn.is_none());
                            let label = match outcome {
                                None if in_active_turn => format!("Retrying provider ({progress})"),
                                Some(n)
                                    if matches!(n.role, api::Role::Notice)
                                        && n.text == "Turn interrupted" =>
                                {
                                    format!("Provider retry stopped ({progress})")
                                }
                                Some(n) if matches!(n.role, api::Role::Error) => {
                                    format!("Provider error after {progress} retries")
                                }
                                _ => format!("Provider recovered ({progress} retries)"),
                            };
                            let gap = if next.is_some_and(|n| n.steered_turn.is_some()) {
                                4.
                            } else {
                                8.
                            };
                            item = item.pb(px(gap)).child(
                                row()
                                    .group("work-retry")
                                    .h(px(28.))
                                    .px(px(6.))
                                    .gap(px(10.))
                                    .text_color(self.dim())
                                    .child(
                                        icon("hammer")
                                            .size(px(16.))
                                            .text_color(self.dim().opacity(0.7)),
                                    )
                                    .child(if in_active_turn && last {
                                        self.live_label(label)
                                    } else {
                                        label.into_any_element()
                                    })
                                    .child(spacer())
                                    .child(self.work_timestamp("work-retry", m)),
                            );
                            if after_status == Some(i) {
                                item = item.pt(px(8.));
                            }
                            timeline = timeline.child(item);
                            continue;
                        }
                        let gap = if !grouped {
                            8.
                        } else if i + 1 == commands_end {
                            4.
                        } else {
                            0.
                        };
                        item = item
                            .child(self.activity_row(
                                m,
                                in_active_turn,
                                grouped,
                                highlight == Some(m.id),
                                cx,
                            ))
                            .pb(px(gap));
                    }
                }
                api::Role::Divider => {
                    item = item.pb(px(16.)).child(
                        row()
                            .gap(px(12.))
                            .child(div().flex_1().h(px(1.)).bg(self.edge()))
                            .child(muted_label(m.text.clone()))
                            .child(div().flex_1().h(px(1.)).bg(self.edge())),
                    );
                }
                api::Role::Notice if m.text == "Turn interrupted" => {
                    let rule = || div().flex_1().h(px(1.)).bg(self.surface());
                    let reason = if m.interrupted_prompt.is_some() {
                        "· Run interrupted before provider start"
                    } else {
                        "· Stopped by user"
                    };
                    item = item.pb(px(16.)).child(
                        row()
                            .gap(px(16.))
                            .h(px(24.))
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .text_color(self.dim())
                            .child(rule())
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(icon("circle-stop").size(px(12.)))
                                    .child("Run interrupted")
                                    .child(div().opacity(0.7).child(reason)),
                            )
                            .child(rule()),
                    );
                }
                api::Role::User
                    if m.agent_origin
                        && agents.notifications.contains_key(&m.id)
                        && highlight != Some(m.id) =>
                {
                    // Keep the completion turn in its original position. Find
                    // can still reveal the full provider-facing notification.
                    item = item.pb(px(8.)).child(self.subagent_notification(
                        agents.notifications[&m.id],
                        m.timestamp,
                        cx,
                    ));
                }
                api::Role::User if m.resumed_from.is_some() => {
                    let stopped = next.is_some_and(|n| {
                        matches!(n.role, api::Role::Notice) && n.text == "Turn interrupted"
                    });
                    item = item.child(
                        row()
                            .group("resumed-thread")
                            .h(px(28.))
                            .when(stopped, |s| s.mb(px(16.)))
                            .px(px(6.))
                            .gap(px(10.))
                            .text_color(self.fg().opacity(0.8))
                            .child(
                                svg()
                                    .path("t3-wordmark.svg")
                                    .w(px(16.))
                                    .h(px(10.))
                                    .text_color(self.dim().opacity(0.7)),
                            )
                            .child("Resumed thread")
                            .child(spacer())
                            .child(self.work_timestamp("resumed-thread", m)),
                    );
                }
                api::Role::Error | api::Role::Notice => {
                    let error = matches!(m.role, api::Role::Error);
                    let color = if error { rgb(0xff3c45) } else { self.dim() };
                    let failure = Self::failure(m);
                    let detail = failure.text;
                    let heading = if failure.summary.is_some() {
                        "Provider error"
                    } else if detail.starts_with("The provider session could not be opened") {
                        "Provider session failed to open"
                    } else if m.text.starts_with("Scheduled task paused.") {
                        "Scheduled task paused"
                    } else {
                        "Provider turn failed"
                    };
                    if failure.summary.is_some() && i > 0 && messages[i - 1].resumed_from.is_some()
                    {
                        item = item.mt(px(3.));
                    }
                    let bottom = if failure.summary.is_some() { 15. } else { 14. };
                    item = item.pb(px(bottom)).px(px(6.)).child(
                        row()
                            .items_start()
                            .gap(px(if failure.summary.is_some() { 10. } else { 8. }))
                            .text_color(color)
                            .child(
                                icon("circle-alert")
                                    .mt(px(if failure.summary.is_some() { 4. } else { 3. }))
                                    .size(px(16.))
                                    .text_color(color),
                            )
                            .child(
                                col()
                                    .min_w_0()
                                    .flex_1()
                                    .gap(px(4.))
                                    .when(error, |s| {
                                        s.child(
                                            row()
                                                .items_start()
                                                .gap(px(4.))
                                                .child(div().flex_1().min_w_0().child(heading))
                                                .child(self.chat_timestamp("failure", m)),
                                        )
                                    })
                                    .child(
                                        div()
                                            .mr(px(-4.))
                                            .when(failure.summary.is_some(), |s| {
                                                s.ml(px(-2.)).mr(px(-6.))
                                            })
                                            .text_color(if error {
                                                self.fg().opacity(0.8)
                                            } else {
                                                color
                                            })
                                            .child(if error {
                                                detail
                                                    .strip_prefix("Scheduled task paused. ")
                                                    .unwrap_or(detail)
                                                    .to_owned()
                                            } else {
                                                m.text.clone()
                                            }),
                                    ),
                            ),
                    );
                }
                _ => {
                    let agent = user && m.agent_origin;
                    let collapsed =
                        agent && !self.expanded_prompts.contains(&m.id) && highlight != Some(m.id);
                    let own_prompt = |n: &Message| {
                        matches!(n.role, api::Role::User)
                            && !n.agent_origin
                            && n.resumed_from.is_none()
                    };
                    let grouped = own_prompt(m)
                        && !(thread.running && current_turn == Some(i))
                        && next.is_some_and(|next| own_prompt(next) && next.steered_turn.is_some());
                    let previous = i.checked_sub(1).and_then(|index| {
                        messages.get(index).filter(|previous| {
                            own_prompt(previous) && !(thread.running && current_turn == Some(index))
                        })
                    });
                    let follows_prompt =
                        own_prompt(m) && m.steered_turn.is_some() && previous.is_some();
                    let float_tools = grouped && max_width >= 592.;
                    let mid_run = !user
                        && (next.is_some_and(|m| matches!(m.role, api::Role::Activity))
                            || (thread.running && last));
                    let hovered = Rc::new(Cell::new(false));
                    let mut message = col().min_w_0().w_full();
                    if m.steered_turn.is_some()
                        && !(follows_prompt && previous.is_some_and(|n| n.steered_turn.is_some()))
                    {
                        // Only a promoted queue item retains a saved selection.
                        let promoted = m.selection.is_some();
                        let waiting = thread.running && last && !promoted;
                        let hint = if waiting {
                            "Waiting for the agent to read this. It reads steers between steps, after a running command finishes."
                        } else if promoted {
                            "Originally queued, then promoted to steer the active turn"
                        } else {
                            "Steered the active turn"
                        };
                        message = message.child(action_hint(
                            row()
                                .id(format!("steer-{}", m.id))
                                .self_end()
                                .h(px(18.))
                                .mr(px(4.))
                                .justify_end()
                                .gap(px(4.))
                                .text_size(px(12.))
                                .text_color(self.dim())
                                .child(icon("redo-2").size(px(12.)))
                                .child(if waiting {
                                    "Steer · waiting to be read"
                                } else {
                                    "Steer"
                                }),
                            hint,
                        ));
                    }
                    let mut body = col().min_w_0().max_w_full().gap(px(6.));
                    if user {
                        body = body
                            .bg(self.prompt_color())
                            .rounded(px(16.))
                            .px(px(12.))
                            .when(!compact && !agent, |s| s.pr(px(11.)))
                            .py(px(12.))
                            .max_w(relative(0.80))
                            .self_end()
                            .when(grouped, |s| s.rounded_br(px(6.)))
                            .when(follows_prompt, |s| s.rounded_tr(px(6.)));
                        if agent {
                            let id = m.id;
                            let title = api::prompt_label(&m.text)
                                .lines()
                                .find(|line| !line.trim().is_empty())
                                .unwrap_or("Attachments")
                                .trim()
                                .nfc()
                                .take(200)
                                .collect::<String>();
                            body = body
                                .pt_0()
                                .gap_0()
                                .when(collapsed, |s| s.pb_0())
                                .when(!collapsed, |s| s.w(relative(0.80)))
                                .child(
                                    row()
                                        .id(format!("agent-prompt-{id}"))
                                        .aria_expanded(!collapsed)
                                        .aria_label(if collapsed {
                                            "Expand agent message"
                                        } else {
                                            "Collapse agent message"
                                        })
                                        .cursor_pointer()
                                        .h(px(36.))
                                        .mx(px(-12.))
                                        .px(px(12.))
                                        .flex_none()
                                        .min_w_0()
                                        .gap(px(6.))
                                        .child(
                                            icon("messages-square")
                                                .size(px(16.))
                                                .text_color(self.dim()),
                                        )
                                        .child(div().text_color(self.dim()).child("Agent"))
                                        .child(div().min_w_0().truncate().child(title))
                                        .when(!collapsed, |s| s.child(spacer()))
                                        .child(
                                            icon(if collapsed {
                                                "chevron-down"
                                            } else {
                                                "chevron-up"
                                            })
                                            .size(px(14.))
                                            .text_color(self.dim()),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if !this.expanded_prompts.remove(&id) {
                                                this.expanded_prompts.insert(id);
                                            }
                                            cx.notify();
                                        })),
                                );
                        }
                    } else {
                        let mut color = self.fg();
                        color.a *= 0.9;
                        body = body.px(px(4.)).text_color(color);
                    }
                    if matches!(m.role, api::Role::Plan) {
                        body = body
                            .border_1()
                            .border_color(self.edge())
                            .rounded(px(12.))
                            .p(px(14.))
                            .child(
                                row()
                                    .gap(px(8.))
                                    .child(icon("list-checks"))
                                    .child(title("Proposed plan")),
                            );
                    }
                    for (index, path) in m.files.iter().enumerate().filter(|_| !collapsed) {
                        if self.image_attachment(path) {
                            body = body.child(self.image_chip(
                                format!("image-{}-{index}", m.id),
                                path.clone(),
                                None,
                                120.,
                                cx,
                            ));
                            continue;
                        }
                        body = body.child(
                            row()
                                .gap(px(6.))
                                .text_size(px(12.))
                                .text_color(self.dim())
                                .child(
                                    icon(if !self.client.remote && path.is_dir() {
                                        "folder"
                                    } else {
                                        "file"
                                    })
                                    .size(px(14.)),
                                )
                                .child(div().truncate().child(path.display().to_string())),
                        );
                    }
                    let text = if user
                        && !collapsed
                        && let Some((reply, body_text)) = ReplyTo::split(text)
                    {
                        body = body.child(
                            row()
                                .gap(px(6.))
                                .min_w_0()
                                .max_w_full()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .child(icon("reply").size(px(12.)).text_color(self.dim()))
                                .child(self.reply_excerpt(&reply, cx)),
                        );
                        body_text
                    } else {
                        text
                    };
                    if !collapsed && !text.is_empty() {
                        let find = (!side)
                            .then(|| self.highlighted_text(m, font, cx))
                            .flatten();
                        body = if find.is_none()
                            && user
                            && let links = api::message_links(text)
                            && !links.is_empty()
                        {
                            let mut content = row().flex_wrap().gap(px(4.));
                            let mut start = 0;
                            for (span, link) in links {
                                if span.start > start {
                                    content = content.child(div().min_w_0().child(
                                        self.prompt_fragment(m.id, &text[start..span.start], start),
                                    ));
                                }
                                let id = match link {
                                    MessageLink::Side(id) => id,
                                    MessageLink::UnboundThread(_, label) => {
                                        content = content.child(
                                            Self::unbound_thread(label.into(), cx).max_w_full(),
                                        );
                                        start = span.end;
                                        continue;
                                    }
                                    MessageLink::Thread(id, label) => {
                                        content = content.child(
                                            self.thread_chip(
                                                id,
                                                label.into(),
                                                format!("thread-ref-{}-{}", m.id, span.start),
                                                cx.weak_entity(),
                                            )
                                            .on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    this.open_thread_reference(id, window, cx)
                                                }),
                                            ),
                                        );
                                        start = span.end;
                                        continue;
                                    }
                                    MessageLink::Terminal(data) => {
                                        content = content.child(
                                            Self::terminal_chip(data.label().into(), false, cx)
                                                .max_w_full()
                                                .h(px(21.))
                                                .id(format!("term-{}-{}", m.id, span.start))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        let anchor = Bounds::new(
                                                            window.mouse_position(),
                                                            size(px(1.), px(12.)),
                                                        );
                                                        this.show_terminal_excerpt(
                                                            data.clone(),
                                                            anchor,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                        );
                                        start = span.end;
                                        continue;
                                    }
                                    MessageLink::Quote(quote) => {
                                        content = content
                                            .child(self.quote_card(quote, m.id, span.start, cx));
                                        start = span.end;
                                        continue;
                                    }
                                    MessageLink::Image(id, name) => {
                                        let path = self.image_paths(&m.files).remove(&id);
                                        let chip =
                                            Self::inline_image(path.as_ref(), name.into(), cx)
                                                .h(px(21.))
                                                .id(format!("image-link-{}-{}", m.id, span.start))
                                                .when_some(path, |s, path| {
                                                    s.hover(|s| s.underline()).on_click(
                                                        cx.listener(move |this, _, w, cx| {
                                                            this.open_image(
                                                                path.clone(),
                                                                None,
                                                                w,
                                                                cx,
                                                            )
                                                        }),
                                                    )
                                                });
                                        content = content.child(chip);
                                        start = span.end;
                                        continue;
                                    }
                                    MessageLink::Review(note) => {
                                        content = content.child(
                                            Self::review_chip(note.label().into(), false, cx)
                                                .max_w_full()
                                                .h(px(21.))
                                                .id(format!("review-{}-{}", m.id, span.start))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.review_preview = Some((
                                                            note.clone(),
                                                            Bounds::new(
                                                                window.mouse_position(),
                                                                size(px(1.), px(12.)),
                                                            ),
                                                        ));
                                                        cx.notify();
                                                    },
                                                )),
                                        );
                                        start = span.end;
                                        continue;
                                    }
                                };
                                let linked = self.state.threads.iter().find(|s| {
                                    s.id == id && s.side_chat && s.parent == Some(thread.id)
                                });
                                content = if let Some(linked) = linked {
                                    content.child(
                                        self.button(
                                            format!("ref-{}-{}", m.id, span.start),
                                            Act::ShowSide(id),
                                            cx,
                                        )
                                        .max_w_full()
                                        .h(px(21.))
                                        .px_0()
                                        .gap(px(3.))
                                        .text_color(rgb(if self.state.options.light {
                                            0x007979
                                        } else {
                                            0x00bbba
                                        }))
                                        .child(icon("message-square-dashed").size(px(14.)))
                                        .child(div().truncate().child(linked.title.clone())),
                                    )
                                } else {
                                    content.child(muted_label("Unavailable side chat"))
                                };
                                start = span.end;
                            }
                            if start < text.len() {
                                content =
                                    content.child(div().min_w_0().child(self.prompt_fragment(
                                        m.id,
                                        &text[start..],
                                        start,
                                    )));
                            }
                            self.prompt_content(body, m, content, scroll, cx)
                        } else {
                            let math =
                                self.math(matches!(m.role, api::Role::Assistant | api::Role::Plan));
                            let owner = m.id.to_string();
                            let view = reply::ChatText {
                                find,
                                transcript: transcript.clone(),
                                source: text.to_owned().into(),
                                math,
                                foreground: self.fg(),
                                background: (!user).then(|| self.bg()),
                                font,
                                weak: cx.weak_entity(),
                                examples: CodeExamples {
                                    chat: None,
                                    owner,
                                    quote: (!user && !self.in_workflow_transcript()).then(|| {
                                        citation::Source {
                                            weak: cx.weak_entity(),
                                            thread: thread.id,
                                            message: m.id,
                                            flash: self.quote_highlight(m.id),
                                            code_outline: None,
                                        }
                                    }),
                                    wrap: self.pref_on("word-wrap", true),
                                    math: math.enabled(),
                                    flash: self
                                        .reply_highlight
                                        .as_ref()
                                        .is_some_and(|hit| hit.0 == m.id),
                                    shell: (!user && !streaming_reply && thread.project.is_some())
                                        .then_some((
                                            cx.weak_entity(),
                                            thread.parent.filter(|_| side).unwrap_or(thread.id),
                                        )),
                                },
                            };
                            self.prompt_content(body, m, view, scroll, cx)
                        };
                    }
                    if float_tools {
                        body = body.relative().child(
                            self.message_tools(m, next, thread, &layout, hovered.clone(), cx)
                                .absolute()
                                .right(relative(1.))
                                .mr(px(8.))
                                .top(relative(0.5))
                                .mt(px(-22.))
                                .h(px(44.))
                                .w(px((max_width * 0.2 - 8.).min(220.)))
                                .px_0()
                                .flex_wrap()
                                .gap_y(px(2.)),
                        );
                    }
                    message = message.child(body);
                    if collapsed {
                        item = item.pb(px(18.));
                    } else if !float_tools && !mid_run {
                        message = message.child(self.message_tools(
                            m,
                            next,
                            thread,
                            &layout,
                            hovered.clone(),
                            cx,
                        ));
                        let gap = if user
                            && next.is_some_and(|n| {
                                matches!(n.role, api::Role::Notice) && n.text == "Turn interrupted"
                            }) {
                            18.
                        } else if user {
                            12.
                        } else {
                            9.
                        };
                        if user {
                            // Only the four pixels between a prompt and its
                            // controls belong to the prompt's hover target.
                            item = item.pb(px(gap + 6.));
                        } else {
                            // The reply's hover target includes its bottom spacing.
                            message = message.pb(px(gap));
                        }
                    } else if mid_run {
                        item = item.pb(px(10.));
                    }
                    item = item.child(MessageRow {
                        id: m.id,
                        body: message,
                        hovered,
                    });
                }
            }
            if after_status == Some(i) && m.steered_turn.is_none() {
                item = item.pt(px(8.));
            }
            if user && m.steered_turn.is_none() {
                let running = thread.running && current_turn == Some(i);
                let turn_end = messages[i + 1..]
                    .iter()
                    .take_while(|n| {
                        matches!(
                            n.role,
                            api::Role::Assistant | api::Role::Activity | api::Role::Plan
                        )
                    })
                    .count()
                    + i
                    + 1;
                // A steer can be the last row before Stop. Leave it outside
                // the work group. The latest stopped run stays fully visible
                // until a new turn begins, when its work can be collapsed.
                let interruption = messages[turn_end..]
                    .iter()
                    .find(|n| n.steered_turn != Some(m.id))
                    .filter(|n| {
                        matches!(n.role, api::Role::Notice) && n.text == "Turn interrupted"
                    });
                let last_message = &messages[turn_end - 1];
                let stop_group =
                    interruption.is_some() && matches!(last_message.role, api::Role::Activity);
                let fold_end = if stop_group { turn_end } else { turn_end - 1 };
                let steps = &messages[i + 1..fold_end.max(i + 1)];
                let show_group = !self.state.options.hide_activity
                    && activity == "Show all"
                    && (interruption.is_none() || current_turn != Some(i))
                    && (stop_group
                        || matches!(last_message.role, api::Role::Assistant | api::Role::Plan))
                    && steps.iter().any(|n| matches!(n.role, api::Role::Activity));
                if running || show_group {
                    let mut status = row()
                        .group("turn-status")
                        .h(px(32.))
                        .mt(px(if running {
                            if m.resumed_from.is_some() { 13. } else { 21. }
                        } else {
                            15.
                        }))
                        .pb(px(10.))
                        .pl(px(4.))
                        .pr(px(6.))
                        .border_b_1()
                        .border_color(self.surface())
                        .text_color(self.dim())
                        .text_size(px(14.))
                        .line_height(px(22.));
                    after_status = Some(i + 1);
                    if running {
                        status = status
                            .child(format!("Working for {}", elapsed(api::now() - m.timestamp)));
                    } else {
                        let expanded = self.expanded.contains(&m.id)
                            || steps.iter().any(|s| highlight == Some(s.id));
                        if !expanded {
                            collapse_until = fold_end;
                            after_status = Some(collapse_until);
                        }
                        let duration =
                            elapsed(interruption.unwrap_or(last_message).timestamp - m.timestamp);
                        let label = if interruption.is_some() {
                            format!("You stopped after {duration}")
                        } else {
                            format!("Worked for {duration}")
                        };
                        status = status
                            .child(
                                self.work_toggle(
                                    format!("worked-{}", m.id),
                                    Act::Expand(m.id),
                                    expanded,
                                    cx,
                                )
                                .gap(px(4.))
                                .aria_label(label.clone())
                                .child(label)
                                .child(
                                    icon(if expanded {
                                        "chevron-down"
                                    } else {
                                        "chevron-right"
                                    })
                                    .size(px(14.))
                                    .text_color(self.dim())
                                    .group_hover("work-toggle", |s| s.text_color(self.fg())),
                                ),
                            )
                            .child(spacer())
                            .child(self.work_timestamp("turn-status", m));
                    }
                    item = item.pb_0().child(status);
                }
                if let Some(group) = agents.launches.get(&m.id) {
                    item = item.child(self.subagent_group(group, cx));
                }
            }
            timeline = timeline.child(item);
        }
        if side && pending.is_some() && thread.delegation.is_none() {
            timeline = timeline.child(
                self.border_button("side-open-to-answer", Act::Open(thread.id), cx)
                    .aria_label("Open to answer")
                    .child("Open to answer"),
            );
        } else if let Some(q) = pending.filter(|q| inline_approval(q)) {
            timeline = timeline.child(
                self.approval_row(thread, q, messages, cx)
                    .max_w(px(max_width)),
            );
        } else if side && let Some(q) = pending {
            timeline = timeline.child(self.user_question(thread, q, cx).max_w(px(max_width)));
        } else if thread.running
            && pending.is_none()
            && !messages
                .last()
                .is_some_and(|m| agents.launches.contains_key(&m.id))
            && messages
                .last()
                .is_none_or(|m| matches!(m.role, api::Role::User) && !compact_request(m))
        {
            let starting = thread.sessions.is_empty();
            let provider = &thread.selection.provider;
            let label = if starting && messages.last().is_some_and(|m| m.resumed_from.is_some()) {
                format!("Resuming {provider} session")
            } else if starting {
                format!("Starting {provider}")
            } else {
                "Thinking".to_string()
            };
            timeline = timeline.child(
                row()
                    .w_full()
                    .max_w(px(max_width))
                    .flex_none()
                    .pt(px(10.))
                    .when(has_queue, |s| s.pb(px(12.)))
                    .px(px(6.))
                    .gap(px(10.))
                    .text_color(self.dim())
                    .when(starting, |r| r.child(provider_icon(provider).opacity(0.7)))
                    .when(!starting, |r| {
                        r.child(icon("brain").text_color(self.dim().opacity(0.7)))
                    })
                    .child(self.live_label(label)),
            );
        }
        if has_queue {
            timeline = timeline.child(
                self.queued_messages(thread, compact, window, cx)
                    .max_w(px(max_width)),
            );
        }
        if thread.section == Section::Snoozed {
            let label = match thread.wake {
                None => "Snoozed ·".to_owned(),
                Some(_) => format!("Snoozed, {} left ·", sidebar::snooze_remaining(thread.wake)),
            };
            timeline = timeline.child(
                row()
                    .w_full()
                    .max_w(px(max_width))
                    .mt(px(-6.))
                    .px(px(4.))
                    .gap(px(5.))
                    .h(px(28.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .child(icon("alarm-clock").size(px(14.)))
                    .child(label)
                    .child(
                        self.button("wake-thread", Act::Settle(thread.id, false), cx)
                            .focusable()
                            .tab_stop(true)
                            .h(px(16.))
                            .rounded(px(0.))
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                            .p_0()
                            .text_color(self.fg())
                            .child("Wake now"),
                    ),
            );
        }
        if thread.section == Section::Settled {
            let settled = thread.settled_at.map_or_else(
                || self.localized("Settled").to_owned(),
                |at| {
                    self.localized("Settled {time}")
                        .replace("{time}", &self.relative_time(at))
                },
            );
            let id = thread.id;
            let button = row()
                .id("unsettle-thread")
                .cursor_pointer()
                .flex_none()
                .font_weight(weight())
                .whitespace_nowrap()
                .hover(|s| s.underline())
                .h(px(16.))
                .text_color(self.fg())
                .child(self.tr("Un-settle"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.activate(Act::Settle(id, false), window, cx);
                    // The status line disappears when the thread becomes active.
                    if !side && this.selected == Some(id) {
                        this.focus_composer(window, cx);
                    }
                }));
            timeline = timeline.child(
                row()
                    .mt(px(-7.))
                    .w_full()
                    .max_w(px(max_width))
                    .px(px(4.))
                    .gap(px(6.))
                    .h(px(28.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .child(icon("circle-check").size(px(14.)))
                    .child(div().min_w_0().truncate().child(settled))
                    .child(div().ml(px(-1.)).child("·"))
                    .child(InlineAction {
                        button,
                        ring: self.inset_focus_ring(0.),
                    }),
            );
        }
        timeline
    }

    fn live_label(&self, label: String) -> AnyElement {
        let base = self.dim();
        let bright = self.fg();
        // Upstream sweeps a 72px gradient over the live label in 30 steps.
        // GPUI freezes repeating animations at the first step for reduced motion.
        let label = SharedString::from(label);
        let len = label.chars().take(160).count();
        StyledText::new(label.clone())
            .with_animation(
                "live-tool-shine",
                Animation::new(std::time::Duration::from_millis(2200))
                    .repeat()
                    .with_steps(30),
                move |line, phase| {
                    let center = phase * (len as f32 + 10.) - 5.;
                    let highlights =
                        label
                            .char_indices()
                            .take(len)
                            .enumerate()
                            .filter_map(|(i, (byte, ch))| {
                                let alpha = 1. - ((i as f32 + 0.5 - center) / 5.).abs();
                                (alpha > 0.).then(|| {
                                    (
                                        byte..byte + ch.len_utf8(),
                                        HighlightStyle {
                                            color: Some(base.blend(bright.opacity(alpha)).into()),
                                            ..Default::default()
                                        },
                                    )
                                })
                            });
                    line.with_highlights(highlights)
                },
            )
            .into_any_element()
    }

    fn context_handoff(&self, old: &Selection, new: &Selection) -> Div {
        let line = || div().flex_1().h(px(1.)).bg(self.surface());
        let model = |selection: &Selection| {
            row()
                .min_w_0()
                .gap(px(6.))
                .child(
                    provider_icon(&selection.provider)
                        .size(px(14.))
                        .opacity(0.7),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(model_name(&selection.model)),
                )
        };
        row()
            .h(px(48.))
            .pb(px(8.))
            .gap(px(16.))
            .text_size(px(11.))
            .text_color(self.dim())
            .child(line())
            .child(
                row()
                    .max_w(relative(0.85))
                    .gap(px(6.))
                    .child(icon("arrow-right-left").size(px(12.)))
                    .child(div().flex_none().child("Context handoff"))
                    .child(model(old))
                    .child(icon("arrow-right").size(px(12.)))
                    .child(model(new)),
            )
            .child(line())
    }

    fn chat_timestamp(&self, scope: &'static str, m: &Message) -> Stateful<Div> {
        self.timestamp_label(scope, m.id, m.timestamp)
    }

    pub(super) fn timestamp_label(
        &self,
        scope: &'static str,
        id: Id,
        timestamp: i64,
    ) -> Stateful<Div> {
        use chrono::Datelike;
        static TABULAR: std::sync::LazyLock<FontFeatures> =
            std::sync::LazyLock::new(|| FontFeatures(vec![("tnum".into(), 1)].into()));
        let (clock, tooltip) = chrono::DateTime::from_timestamp(timestamp, 0)
            .map(|date| {
                let local = date.with_timezone(&chrono::Local);
                let when = local.date_naive();
                let today = chrono::Local::now().date_naive();
                let time = local
                    .format(
                        if self.preference("time-format", "System default") == "24-hour" {
                            "%H:%M"
                        } else {
                            "%-I:%M %p"
                        },
                    )
                    .to_string();
                let label = match (today - when).num_days() {
                    ..=0 => time.clone(),
                    1 => format!("yesterday at {time}"),
                    _ if when.year() == today.year() => {
                        format!("{} {time}", when.format("%-m/%-d"))
                    }
                    _ => format!("{} {time}", when.format("%-m/%-d/%Y")),
                };
                let suffix = match (when.day() % 100, when.day() % 10) {
                    (11..=13, _) => "th",
                    (_, 1) => "st",
                    (_, 2) => "nd",
                    (_, 3) => "rd",
                    _ => "th",
                };
                (
                    label,
                    format!("{time}, {}{suffix} {}", when.day(), when.format("%B %Y")),
                )
            })
            .unwrap_or_default();
        small()
            .id(format!("clock-{scope}-{id}"))
            .text_color(self.dim())
            .font_features(TABULAR.clone())
            .font_weight(FontWeight::NORMAL)
            .whitespace_nowrap()
            .flex_none()
            .child(clock)
            .map(|s| action_hint(s, tooltip))
    }

    fn work_timestamp(&self, group: &'static str, m: &Message) -> Stateful<Div> {
        self.chat_timestamp(group, m)
            .invisible()
            .group_hover(group, |s| s.visible())
    }

    pub(super) fn message_hover(&self) -> Rgba {
        self.scheme_color(
            "over",
            rgb(if self.state.options.light {
                0xf4f4f5
            } else {
                0x0a0a0a
            }),
        )
    }

    pub(super) fn indicate_copied(&mut self, key: (Id, &'static str), cx: &mut Context<Self>) {
        self.copied_messages.insert(
            key,
            cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    this.copied_messages.remove(&key);
                    cx.notify();
                });
            }),
        );
        cx.notify();
    }

    fn copy_message_button(
        &self,
        id: Id,
        height: f32,
        target: CopyTarget<'_>,
        text: String,
        cx: &Context<Self>,
    ) -> ChatAction {
        // While the checkmark is visible, transfer focus to another
        // available copy action of the same kind in this timeline.
        let (glyph, label, copies) = match target {
            CopyTarget::Message(peers) => ("copy", "Copy message", peers),
            CopyTarget::PromptLink(peers) => ("link", "Copy prompt link", peers),
        };
        let peers = copies.clone();
        let key = (id, glyph);
        let copied = self.copied_messages.contains_key(&key);
        let button = row()
            .id(format!("{glyph}-{id}"))
            .w(px(24.))
            .h(px(height))
            .justify_center()
            .rounded(px(7.))
            .when(copied, |button| {
                button.child(
                    icon("check")
                        .size(px(12.))
                        .text_color(self.scheme_color("accent", rgb(0x3265f5))),
                )
            })
            .when(!copied, |button| {
                button
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let value = if glyph == "link" {
                            prompt_url(&text, None, None)
                        } else {
                            text.clone()
                        };
                        cx.write_to_clipboard(ClipboardItem::new_string(value));
                        if let Some(other) = peers.0.borrow().iter().find(|f| !f.is_focused(window))
                        {
                            other.focus(window, cx);
                        }
                        this.indicate_copied(key, cx);
                    }))
            });
        ChatAction {
            button,
            label: if copied { "Copied" } else { label },
            focus: if copied {
                ActionFocus::Disabled
            } else {
                ActionFocus::CopyMessage(
                    copies.clone(),
                    ActionIcon {
                        name: glyph,
                        color: self.dim().into(),
                        active: self.fg().into(),
                        hover: self.message_hover(),
                    },
                )
            },
        }
    }

    fn message_tools(
        &self,
        m: &Message,
        next: Option<&Message>,
        thread: &api::Thread,
        layout: &MessageLayout,
        hovered: Rc<Cell<bool>>,
        cx: &Context<Self>,
    ) -> Div {
        let side = layout.side;
        let compact = layout.compact;
        let height = if compact { 28. } else { 24. };
        let user = matches!(m.role, api::Role::User);
        let control = |name: &'static str, act: Act, label: &'static str| {
            let button = self
                .button_base(format!("{name}-{}", m.id), act, cx)
                .hover(|s| s.bg(self.message_hover()))
                .w(px(24.))
                .h(px(height))
                .p_0()
                .group("chat-action")
                .child(
                    icon(name)
                        .text_color(self.dim())
                        .size(px(12.))
                        .group_hover("chat-action", |s| s.text_color(self.fg())),
                );
            ChatAction::new(button, label)
        };
        let mut tools = row().gap(px(if user { 2. } else { 8. }));
        let stamp = self.chat_timestamp("message", m);
        if user {
            // A launch failure or immediate API rejection can still have
            // an empty filesystem checkpoint. No provider turn ran.
            let rejected = next.is_some_and(|n| {
                matches!(n.role, api::Role::Error)
                    && (!thread.checkpoints.iter().any(|c| c.turn == m.id)
                        || Self::failure(n).rejected)
            });
            if !side
                && !m.agent_origin
                && !m.imported
                && !rejected
                && !thread.running
                && thread.queue.is_empty()
                && m.steered_turn.is_none()
            {
                tools = tools.child(control(
                    "pencil",
                    Act::Menu(Menu::ConfirmRewind(thread.id, m.id)),
                    "Edit from here",
                ));
            }
            if !m.text.is_empty() {
                tools = tools.child(self.copy_message_button(
                    m.id,
                    height,
                    CopyTarget::Message(&layout.copies),
                    api::readable_reviews(&m.text),
                    cx,
                ));
                if let Some(prompt) = link_prompt(&api::prompt_label(&m.text)) {
                    tools = tools.child(self.copy_message_button(
                        m.id,
                        height,
                        CopyTarget::PromptLink(&layout.links),
                        prompt.to_owned(),
                        cx,
                    ));
                }
            }
        } else {
            tools = tools.child(self.copy_message_button(
                m.id,
                height,
                CopyTarget::Message(&layout.copies),
                m.text.clone(),
                cx,
            ));
            if !side && !thread.running && !m.imported {
                tools = tools.child(control(
                    "git-fork",
                    Act::Fork(thread.id, Some(m.id)),
                    "Fork from this response",
                ));
            }
            if !m.text.trim().is_empty() {
                tools = tools.child(control(
                    "reply",
                    Act::Reply(thread.id, Some(m.id)),
                    "Reply to this response",
                ));
            }
        }
        row()
            .w_full()
            .h(px(height + if user { 4. } else { 15. }))
            .px(px(4.))
            .when(user, |s| s.pt(px(4.)))
            .when(!user, |s| s.pb(px(2.)))
            .child(MessageTools {
                message: m.id,
                actions: tools,
                stamp,
                user,
                timestamps: self.state.options.show_timestamps,
                hovered,
            })
    }

    fn work_toggle(
        &self,
        id: String,
        action: Act,
        expanded: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        row()
            .id(id)
            .group("work-toggle")
            .focusable()
            .tab_stop(true)
            .rounded(px(6.))
            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            .cursor_pointer()
            .aria_expanded(expanded)
            .min_w_0()
            .text_size(px(14.))
            .line_height(px(22.))
            .text_color(self.dim())
            .hover(|s| s.text_color(self.fg()))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.activate(action.clone(), window, cx);
            }))
    }

    fn command_header(
        &self,
        m: &Message,
        count: usize,
        key: String,
        expanded: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = if count == 1 {
            "Ran 1 command".to_owned()
        } else {
            format!("Ran {count} commands")
        };
        self.work_toggle(key.clone(), Act::Fold(key), expanded, cx)
            .aria_label(label.clone())
            .w_full()
            .h(px(28.))
            .px(px(6.))
            .gap(px(10.))
            .child(icon("terminal").text_color(self.dim().opacity(0.7)))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(self.work_timestamp("work-toggle", m))
    }

    fn activity_row(
        &self,
        message: &Message,
        running: bool,
        grouped: bool,
        highlighted: bool,
        cx: &Context<Self>,
    ) -> Div {
        let expanded = self.expanded.contains(&message.id) || highlighted;
        let first = message.text.lines().next().unwrap_or_default();
        let (status, first) = match first.split_once(" · ") {
            Some((label @ ("Pending" | "Declined" | "Failed"), rest))
                if rest.starts_with("$ ") || rest.starts_with("Changes · ") =>
            {
                (Some(label), rest)
            }
            _ => (None, first),
        };
        let (glyph, label, detail) = if let Some(command) = first.strip_prefix("$ ") {
            let command = command
                .split_once(" -lc ")
                .map_or(command, |(_, cmd)| cmd.trim_matches('\''));
            let label = match status {
                Some("Pending") if running => "Running",
                Some("Pending") => "Stopped",
                Some("Declined") => "Declined",
                Some(_) => "Failed",
                None if grouped => "",
                None => "Ran",
            };
            let summary = if running && status == Some("Pending") {
                command.split_whitespace().next().unwrap_or(command)
            } else {
                command
            };
            ("terminal", label, summary)
        } else if let Some(files) = first.strip_prefix("Changes · ") {
            let label = match status {
                Some("Pending") => "Proposed edits to",
                Some("Declined") => "Declined edits to",
                Some(_) => "Failed to edit",
                None => "Edited",
            };
            ("file-pen-line", label, files)
        } else {
            ("wrench", "", first)
        };
        let line = if label.is_empty() {
            detail.to_owned()
        } else {
            format!("{label} {detail}")
        };
        let live = running && status == Some("Pending");
        let mut activity = col().w_full().min_w_0().gap(px(5.));
        let header = self
            .work_toggle(
                format!("activity-{}", message.id),
                Act::Expand(message.id),
                expanded,
                cx,
            )
            .h(px(if grouped { 24. } else { 28. }))
            .px(px(6.))
            .gap(px(4.))
            .aria_label(line.clone())
            .child(icon(glyph).mr(px(6.)).text_color(self.dim().opacity(0.7)))
            .child(div().flex_1().min_w_0().truncate().child(if live {
                self.live_label(line)
            } else {
                line.into_any_element()
            }))
            .child(self.work_timestamp("work-toggle", message))
            .child(
                icon(if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                })
                .size(px(12.))
                .text_color(self.dim().opacity(0.6))
                .invisible()
                .group_hover("work-toggle", |s| s.visible()),
            );
        if !running
            || matches!(status, Some("Declined" | "Failed"))
            || message.approval_summary.is_none()
        {
            activity = activity.child(header);
        }
        if let Some(command) = first.strip_prefix("$ ") {
            let output = message.text.split_once('\n').map_or("", |(_, text)| text);
            if expanded {
                let (shell, args) = command.split_once(' ').unwrap_or((command, ""));
                let (flags, args) = if args.starts_with('-') {
                    args.split_once(' ').unwrap_or((args, ""))
                } else {
                    ("", args)
                };
                let mut body = col()
                    .min_w_0()
                    .ml(px(6.))
                    .text_size(px(12.))
                    .line_height(px(19.))
                    .font_family(if cfg!(target_os = "macos") {
                        "Menlo"
                    } else {
                        "DejaVu Sans Mono"
                    });
                let violet = rgb(if self.state.options.light {
                    0x693acf
                } else {
                    0x9d6afb
                });
                body = body.child(
                    row()
                        .gap(px(6.))
                        .flex_wrap()
                        .child(div().text_color(violet).child(shell.to_owned()))
                        .when(!flags.is_empty(), |s| {
                            s.child(
                                div()
                                    .text_color(rgb(if self.state.options.light {
                                        0xba6600
                                    } else {
                                        0xf5a100
                                    }))
                                    .child(flags.to_owned()),
                            )
                        })
                        .child(div().min_w_0().text_color(violet).child(args.to_owned())),
                );
                if !output.is_empty() {
                    body = body.child(
                        div()
                            .text_color(self.dim())
                            .child(output.trim_end().to_owned()),
                    );
                }
                activity = activity.child(body);
            }
            if let Some(caption) = message.approval_summary.as_deref() {
                let caption = caption.to_owned();
                activity = activity.child(
                    self.work_toggle(
                        format!("shell-{}", message.id),
                        Act::Expand(message.id),
                        expanded,
                        cx,
                    )
                    .h(px(24.))
                    .w_full()
                    .gap(px(10.))
                    .px(px(6.))
                    .child(icon("message-circle").text_color(self.dim().opacity(0.7)))
                    .child(div().min_w_0().flex_1().truncate().child(caption.clone()))
                    .when(!running || expanded, |s| {
                        s.child(
                            icon(if expanded {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            })
                            .size(px(12.))
                            .invisible()
                            .group_hover("work-toggle", |s| s.visible()),
                        )
                    })
                    .tooltip(move |w, cx| Tooltip::new(caption.clone()).build(w, cx)),
                );
            }
        } else if expanded {
            activity = activity.child(
                col()
                    .ml(px(32.))
                    .bg(self.surface())
                    .rounded(px(8.))
                    .p(px(10.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .font_family(if cfg!(target_os = "macos") {
                        "Menlo"
                    } else {
                        "DejaVu Sans Mono"
                    })
                    .child(message.text.clone()),
            );
        }
        activity
    }

    fn approval_row(
        &self,
        thread: &api::Thread,
        q: &Question,
        messages: &[Message],
        cx: &Context<Self>,
    ) -> Div {
        let answer = |choice: &str| Act::Request(Request::Answer(thread.id, q.id, choice.into()));
        let detail = q.prompt.trim();
        let detail = if let Some((action, cwd)) = detail.rsplit_once('\n')
            && cwd == thread.cwd.to_string_lossy()
        {
            format!("{action}\ncwd {cwd}")
        } else {
            detail.to_string()
        };
        let yellow = rgb(if self.state.options.light {
            0xbc6900
        } else {
            0xffb900
        });
        let (control_bg, edge) = if self.state.options.light {
            (self.surface(), self.edge())
        } else {
            (self.surface().opacity(0.72), rgb(0x292929))
        };
        let file_change = q.prompt.trim().ends_with("Apply file changes")
            || messages.last().is_some_and(|m| {
                matches!(m.role, api::Role::Activity) && m.text.starts_with("Pending · Changes · ")
            });
        let offered = |label: &str| q.choices.iter().any(|choice| choice == label);
        let mut actions = row()
            .flex_wrap()
            .gap(px(8.))
            .text_size(px(14.))
            .child(
                row()
                    .gap(px(4.))
                    .text_color(yellow)
                    .text_size(px(12.))
                    .child(icon("shield").size(px(12.)).text_color(yellow))
                    .child("Waiting for approval"),
            )
            .when(offered("Decline"), |s| {
                s.child(
                    self.border_button("decline", answer("Decline"), cx)
                        .aria_label("Decline")
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                        .rounded(px(8.))
                        .bg(control_bg)
                        .border_color(edge)
                        .px(px(8.5))
                        .child("Decline"),
                )
            })
            .when(offered("Allow once"), |s| {
                s.child(
                    self.primary("approve", answer("Allow once"), cx)
                        .aria_label("Approve")
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                        .rounded(px(8.))
                        .px(px(10.))
                        .child("Approve"),
                )
            });
        if offered("Cancel") || offered("Always allow this session") {
            let bg = self.surface();
            let hover = self.over();
            let dim = self.dim();
            let mut menu = col()
                .w(px(if offered("Always allow this session") {
                    194.
                } else {
                    116.
                }))
                .p(px(4.))
                .rounded(px(8.))
                .bg(bg)
                .text_color(self.fg())
                .border_1()
                .border_color(edge)
                .shadow_lg();
            for label in ["Cancel", "Always allow this session"] {
                if offered(label) {
                    menu = menu.child(
                        self.button(label, answer(label), cx)
                            .aria_label(label)
                            .focusable()
                            .tab_stop(true)
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                            .justify_start()
                            .w_full()
                            .rounded(px(4.))
                            .text_size(px(14.))
                            .font_weight(FontWeight::NORMAL)
                            .child(label),
                    );
                }
            }
            let focus_ring = self.inset_focus_ring(1.);
            actions = actions.child(
                kit::base::Popover::new(format!("approval-options-{}", q.id))
                    .anchor(Anchor::BottomRight)
                    .offset(px(4.))
                    .size(px(28.))
                    .trigger_with(move |open, _, _| {
                        row()
                            .id("approval-more")
                            .aria_label("More approval options")
                            .aria_expanded(open)
                            .focusable()
                            .tab_stop(true)
                            .focus_visible(|s| s.shadow(focus_ring.clone()))
                            .size_full()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .justify_center()
                            .bg(if open { hover } else { control_bg })
                            .hover(move |s| s.bg(hover))
                            .border_1()
                            .border_color(edge)
                            .child(icon("ellipsis").size(px(14.)).text_color(dim))
                            .into_any_element()
                    })
                    .content(move |_, _, _| menu),
            );
        }
        row()
            .w_full()
            .flex_none()
            .mt(px(-4.))
            .px(px(6.))
            .items_start()
            .gap(px(10.))
            .child(
                icon(if file_change {
                    "file-pen-line"
                } else {
                    "terminal"
                })
                .mt(px(2.))
                .text_color(self.dim().opacity(0.7)),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(20.))
                            .font_family(if cfg!(target_os = "macos") {
                                "Menlo"
                            } else {
                                "DejaVu Sans Mono"
                            })
                            .child(detail),
                    )
                    .child(actions),
            )
    }

    pub(super) fn user_question(
        &self,
        thread: &api::Thread,
        q: &Question,
        cx: &Context<Self>,
    ) -> Div {
        let mut options = col()
            .id(format!("question-choices-{}", q.id))
            .max_h(px(164.))
            .overflow_y_scroll()
            .gap(px(2.));
        for (i, v) in q.choices.iter().enumerate() {
            options = options.child(
                self.button(
                    format!("answer-{}-{i}", q.id),
                    Act::Request(Request::Answer(thread.id, q.id, v.clone())),
                    cx,
                )
                .aria_label(v.clone())
                .focusable()
                .tab_stop(true)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                .justify_start()
                .h_auto()
                .min_h(px(30.))
                .gap(px(8.))
                .whitespace_normal()
                .py(px(5.))
                .child(muted_label(format!("{}.", i + 1)))
                .child(div().flex_1().min_w_0().child(v.clone())),
            );
        }
        col()
            .p(px(12.))
            .mx(px(8.))
            .rounded_t(px(14.))
            .bg(self.surface())
            .border_1()
            .border_color(self.edge())
            .gap(px(6.))
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(weight())
                            .child(q.prompt.clone()),
                    )
                    .child(
                        self.border_button(
                            "reply",
                            Act::Menu(Menu::Field(Field::Ask(thread.id, q.id))),
                            cx,
                        )
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                        .child("Reply"),
                    ),
            )
            .child(options)
    }
}
