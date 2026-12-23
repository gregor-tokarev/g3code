use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum CompactComposer {
    Focused(Id),
    Expanded(Id),
    Preview(Id),
}

struct ComposerTextareaProps {
    workspace: WeakEntity<Workspace>,
    field: Entity<TextareaState>,
    owner: Id,
    root: Option<PathBuf>,
    images: HashMap<Id, PathBuf>,
    editing_quote: Option<std::ops::Range<usize>>,
    hovered_skill: Option<usize>,
    size: f32,
    scale: f32,
}

impl ComposerTextareaProps {
    fn same(&self, other: &Self) -> bool {
        self.field.entity_id() == other.field.entity_id()
            && self.owner == other.owner
            && self.root == other.root
            && self.images == other.images
            && self.editing_quote == other.editing_quote
            && self.hovered_skill == other.hovered_skill
            && self.size.to_bits() == other.size.to_bits()
            && self.scale.to_bits() == other.scale.to_bits()
    }
}

/// Dedicated GPUI view boundary around the composer `Textarea` and fence
/// background canvas so keystrokes in `TextareaState` only invalidate this
/// small view instead of re-rendering the entire `Workspace`.
struct ComposerTextareaView {
    token: Entity<u64>,
    props: std::rc::Rc<std::cell::RefCell<ComposerTextareaProps>>,
}

struct ComposerTextareaSlot {
    token: Entity<u64>,
    props: std::rc::Rc<std::cell::RefCell<ComposerTextareaProps>>,
    view: Entity<ComposerTextareaView>,
}

impl Render for ComposerTextareaView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = *self.token.read(cx);
        let p = self.props.borrow();
        let weak = p.workspace.clone();
        let context = p.workspace.clone();
        let composer = p.field.downgrade();
        let owner = p.owner;
        let root = p.root.clone();
        let images = p.images.clone();
        let editing_quote = p.editing_quote.clone();
        let hovered_skill = p.hovered_skill;
        let size = p.size;
        let hover_ws = p.workspace.clone();
        let click_ws = p.workspace.clone();
        let paste_ws = p.workspace.clone();
        let (code_only, has_fence, height_tier) = {
            let state = p.field.read(cx);
            let value = state.value();
            let empty = value.is_empty();
            let code_only = !empty && composer::rich::solo(state).is_some();
            let has_fence = !empty
                && state
                    .tokens()
                    .iter()
                    .any(|t| t.token().id().as_ref() == "md:fence");
            let height_tier = if value.lines().nth(8).is_some()
                || (!empty
                    && state.content_height_f64() > f64::from(size * 1.625 * 8. * scale::current()))
            {
                2
            } else if value.lines().nth(2).is_some() {
                1
            } else {
                0
            };
            (code_only, has_fence, height_tier)
        };
        let textarea = Workspace::chat_textarea_for(&p.field, p.workspace.clone(), true, cx)
            .appearance(false)
            .bordered(false)
            .aria_label("Message")
            .token(move |token, _, cx| {
                if let Some(chip) =
                    composer::reference::chip(token, root.as_deref(), &context, owner, cx)
                {
                    return chip;
                }
                if let Some(chip) = Workspace::thread_token(token, &context, cx) {
                    return chip;
                }
                if let Some(chip) = Workspace::image_token(token, &images, cx) {
                    return chip;
                }
                if let Some(chip) = Workspace::quote_token(token, editing_quote.as_ref(), cx) {
                    return chip;
                }
                if token.token().id().starts_with("terminal:") {
                    return Workspace::terminal_chip(
                        token.token().label().clone(),
                        token.is_selected(),
                        cx,
                    )
                    .h(token.line_height())
                    .max_w(token.available_width());
                }
                if token.token().id().starts_with("md:") {
                    return composer::rich::span(token, composer.clone(), cx);
                }
                if token.token().id().starts_with("skill:") {
                    return composer::skill::chip(token, hovered_skill, cx);
                }
                if token.token().id().starts_with("review:") {
                    return Workspace::review_chip(
                        token.token().label().clone(),
                        token.is_selected(),
                        cx,
                    )
                    .h(token.line_height())
                    .max_w(token.available_width());
                }
                row()
                    .h(token.line_height())
                    .max_w(token.available_width())
                    .cursor_pointer()
                    .gap(px(3.))
                    .when(token.is_selected(), |s| s.bg(rgba(0x346bf14a)))
                    .child(
                        icon("message-square-dashed")
                            .size(px(14.))
                            .text_color(rgb(0x999999)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(if Theme::global(cx).is_dark() {
                                0x00bbba
                            } else {
                                0x007979
                            }))
                            .child(token.token().label().clone()),
                    )
            })
            .on_token_hover(move |event, _, cx| {
                let _ = hover_ws.update(cx, |this, cx| this.hover_skill(owner, event, cx));
            })
            .on_token_click(
                move |token: &kit::component::input::InlineTokenClickEvent, window, cx| {
                    let _ = click_ws.update(cx, |this, cx| {
                        if this.open_reference(owner, token, window, cx)
                            || this.open_image_token(owner, token.token().id(), window, cx)
                            || this.open_quote_token(owner, token, window, cx)
                        {
                            return;
                        }
                        if let Some(name) = token.token().id().strip_prefix("skill:") {
                            this.skill_preview = Some((owner, name.to_owned(), token.bounds()));
                            cx.notify();
                        } else if let Some(data) = TerminalExcerpt::parse(token.token().text()) {
                            this.show_terminal_excerpt(data, token.bounds(), cx);
                        } else if let Some((_, note)) = api::reviews(token.token().text()).next() {
                            this.review_preview = Some((note, token.bounds()));
                            cx.notify();
                        } else if let Ok(id) = token.token().id().parse::<Id>() {
                            this.show_side_chat(id, window, cx);
                        } else {
                            composer::rich::edit(this.queue_input(), token, window, cx);
                        }
                    });
                },
            )
            .on_paste(move |item, window, cx| {
                if !Workspace::paste_files(&paste_ws, owner, item, window, cx) {
                    let weak = weak.clone();
                    window.on_next_frame(move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if this
                                .selected
                                .is_some_and(|id| this.queue_owner(id) == owner)
                            {
                                this.queue_input().update(cx, |editor, cx| {
                                    if editor.focus_handle(cx).is_focused(window)
                                        && editor.cursor() == editor.value().len()
                                    {
                                        editor.set_scroll_y_f64(-editor.content_height_f64(), cx);
                                    }
                                });
                            }
                        });
                    });
                    return false;
                }
                true
            })
            .text_size(px(size))
            .line_height(px(size * 1.625))
            .when(code_only, |s| {
                s.font_family(if cfg!(target_os = "linux") {
                    "Liberation Mono"
                } else {
                    "monospace"
                })
                .text_size(px(size * 0.93))
                .line_height(px(size * 1.3))
                .px(px(13.))
                .pt(px(10.))
            })
            // The growing editor includes bottom padding that the
            // composer already supplies around the toolbar.
            .map(|s| match height_tier {
                2 => s.mt(px(-4.)).mb(px(-7.)),
                1 => s.mb(px(-5.)),
                _ => s,
            })
            .w_full();
        div()
            .w_full()
            .when(has_fence, |s| {
                s.child(composer::rich::fence_background(&p.field))
            })
            .child(textarea)
    }
}

impl Workspace {
    fn has_live_work(&self, thread: &api::Thread) -> bool {
        thread.has_live_provider()
            || self.setting_up.contains_key(&thread.id)
            || self
                .state
                .threads
                .iter()
                .any(|t| t.is_running_delegation(thread.id))
    }

    pub(super) fn composer_card(&self, card: Div) -> Div {
        if !self.state.options.light {
            return card
                .bg(self.composer_glass())
                .border_color(self.scheme_color("edge", rgb(0x1a1a1a)))
                .shadow(vec![BoxShadow {
                    color: rgba(0xffffff07).into(),
                    offset: point(px(0.), px(2.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: true,
                }]);
        }
        // GPUI also paints the drop shadow behind the glass. Blend with
        // the canvas first so it cannot darken the inside of the card.
        card.bg(self.bg().blend(self.glass(self.surface())))
            .border_color(self.scheme_color("edge", rgb(0xebebeb)))
            .shadow(vec![
                BoxShadow::new(px(0.), px(1.), rgba(0x0000000d).into()).blur_radius(px(1.)),
            ])
    }

    // Match the desktop edit menu used by other Linux text fields. Keep
    // the textarea's normal actions so paste still handles attachments.
    pub(in crate::ui) fn chat_textarea(
        field: &Entity<TextareaState>,
        attachments: bool,
        cx: &Context<Self>,
    ) -> Textarea {
        Self::chat_textarea_for(field, cx.weak_entity(), attachments, cx)
    }

    fn chat_textarea_for(
        field: &Entity<TextareaState>,
        workspace: WeakEntity<Workspace>,
        attachments: bool,
        cx: &App,
    ) -> Textarea {
        let input = Textarea::new(field);
        if !cfg!(target_os = "linux") {
            return input;
        }
        let previous = field.read(cx).selected_range();
        let field = field.downgrade();
        input.context_menu(move |empty, window, cx| {
            let Some(field) = field.upgrade() else {
                return empty;
            };
            let at = window.mouse_position();
            let state = field.read(cx);
            let chip = state.tokens().iter().find_map(|span| {
                let range = span.range();
                (!span.token().id().starts_with("md:")
                    && state
                        .range_to_bounds(&range)
                        .is_some_and(|b| b.contains(&at)))
                .then_some(range)
            });
            // The desktop computes Cut and Copy from the existing selection,
            // then selects the chip under the pointer, even on Escape.
            if let Some(range) = &chip
                && previous.start <= range.start
                && previous.end >= range.end
                && previous.end <= state.value().len()
            {
                field.update(cx, |editor, cx| {
                    editor.set_selected_range(previous.clone(), cx)
                });
            }
            let menu = Self::textarea_menu(&field, attachments, at, window, cx);
            if let Some(range) = chip
                && field.read(cx).selected_range().is_empty()
            {
                field.update(cx, |editor, cx| editor.set_selected_range(range, cx));
            }
            let _ = workspace.update(cx, |this, cx| {
                this.edit_menu = Some(menu);
                cx.notify();
            });
            empty
        })
    }

    pub(super) fn textarea_menu(
        field: &Entity<TextareaState>,
        attachments: bool,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> menus::EditMenu {
        let state = field.read(cx);
        let focus = state.focus_handle(cx);
        let caps = state.context_menu_capabilities();
        let copy = caps.is_copyable();
        let cut = caps.is_editable() && copy;
        let select = !caps.is_disabled();
        let paste = caps.is_editable()
            && cx.read_from_clipboard().is_some_and(|item| {
                item.text().is_some_and(|text| !text.is_empty())
                    || attachments
                        && item.entries().iter().any(|entry| {
                            matches!(
                                entry,
                                ClipboardEntry::Image(_) | ClipboardEntry::ExternalPaths(_)
                            )
                        })
            });
        focus.focus(window, cx);
        menus::EditMenu::for_chat_field(at, focus, [cut, copy, paste, select])
    }

    pub(in crate::ui) fn composer_input(
        window: &mut Window,
        cx: &mut Context<TextareaState>,
    ) -> TextareaState {
        use kit::base::ScrollbarHandle;
        use kit::component::scroll::{Scrollbar, ScrollbarMode};
        let mut editor = TextareaState::new(window, cx).auto_grow(1, 9);
        editor.set_scrollbar_renderer(Some(std::rc::Rc::new(|handle, _, _| {
            // Keep the thumb in the editor's text inset, clear of Send.
            let mut viewport = handle.viewport_bounds();
            let mut content = handle.content_size();
            viewport.origin.y += px(7.);
            viewport.size.width -= px(11.);
            viewport.size.height -= px(14.);
            content.height -= px(14.);
            Scrollbar::vertical(&handle)
                .mode(ScrollbarMode::Always)
                .viewport_bounds(viewport)
                .scroll_size(content)
                .styles(|s| {
                    s.track(|s| s.width(px(6.)).bg(transparent_black()))
                        .thumb(|s| {
                            s.width(px(6.))
                                .radius(px(3.))
                                .inset(px(0.))
                                .bg(rgba(0x99999999))
                        })
                })
                .into_any_element()
        })));
        editor
    }

    pub(in crate::ui) fn attachment_row(
        &self,
        id: Id,
        files: &[PathBuf],
        phone: bool,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if files.is_empty() {
            return None;
        }
        let focus = if self.panel == Some(Panel::Side(id)) {
            &self.area_focus.side_attachments
        } else {
            &self.area_focus.attachments
        };
        let mut attachments = row()
            .id(format!("attached-files-{id}"))
            .track_focus(focus)
            .gap(px(10.))
            .px(px(9.))
            .pt(px(9.))
            .pb(px(1.))
            .overflow_x_scroll();
        for (i, path) in files.iter().enumerate() {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let tip = format!("Remove {}", path.display());
            let remove = self
                .button_base(format!("file-{id}-{i}"), Act::Detach(id, path.clone()), cx)
                .aria_label(tip)
                .focusable()
                .tab_stop(true)
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
            let chip = if self.image_attachment(path) {
                let source = path.clone();
                self.image_chip(format!("preview-{id}-{i}"), path.clone(), Some(id), 62., cx)
                    .when(cfg!(target_os = "linux"), |s| {
                        s.on_mouse_up(
                            MouseButton::Right,
                            cx.listener(move |this, e: &MouseUpEvent, window, cx| {
                                let Some((_, _, input)) = this.reply_context(id) else {
                                    return;
                                };
                                let menu = Self::textarea_menu(input, true, e.position, window, cx);
                                this.edit_menu = Some(menu.with_thumbnail(source.clone()));
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                    })
                    .child(
                        remove
                            .absolute()
                            .top(px(4.))
                            .right(px(4.))
                            .size(px(if phone { 28. } else { 24. }))
                            .p_0()
                            .border_1()
                            .border_color(rgba(0xffffff32))
                            .bg(rgba(0x00000088))
                            .rounded(px(9.))
                            .focus_visible(|s| {
                                s.shadow(vec![
                                    BoxShadow::new(px(0.), px(0.), rgb(0xffffff).into())
                                        .spread_radius(px(4.))
                                        .inset(),
                                    BoxShadow::new(px(0.), px(0.), rgb(0x000000).into())
                                        .spread_radius(px(2.))
                                        .inset(),
                                ])
                            })
                            .child(
                                icon("x")
                                    .size(px(if phone { 14. } else { 12. }))
                                    .text_color(rgb(0xffffff)),
                            ),
                    )
            } else {
                let is_dir = !self.client.remote && path.is_dir();
                let open_path = self
                    .current()
                    .and_then(|t| {
                        path.strip_prefix(&t.cwd)
                            .ok()
                            .filter(|p| !p.as_os_str().is_empty())
                    })
                    .map(std::path::Path::to_owned)
                    .unwrap_or_else(|| path.clone());
                let hint_path = path.display().to_string();
                let stat_path = (!self.client.remote && !is_dir).then(|| path.clone());
                let file_glyph = if is_dir {
                    icon("folder")
                        .size(px(14.))
                        .text_color(self.dim())
                        .into_any_element()
                } else {
                    panels::file_icon(path, 14., !self.state.options.light).into_any_element()
                };
                let open_tip = format!(
                    "{} {}",
                    if is_dir { "Open folder" } else { "Preview" },
                    path.display()
                );
                let open_button = row()
                    .id(format!("open-file-{id}-{i}"))
                    .aria_label(open_tip)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .h_full()
                    .min_w_0()
                    .flex_1()
                    .gap(px(5.))
                    .pl(px(8.))
                    .pr(px(4.))
                    .rounded_l(px(7.))
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                    .hover(|s| s.underline())
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_attachment_path(id, &open_path, is_dir, window, cx);
                    }))
                    .child(file_glyph)
                    .child(div().min_w_0().truncate().child(name));
                let open_button = deferred_hint(open_button, move || {
                    if let Some(meta) = stat_path.as_ref().and_then(|p| p.metadata().ok()) {
                        let bytes = meta.len();
                        let size = if bytes < 1024 {
                            format!("{bytes} B")
                        } else if bytes < 1024 * 1024 {
                            format!("{} KB", bytes.div_ceil(1024))
                        } else {
                            format!("{:.1} MB", bytes as f64 / 1048576.)
                        };
                        format!("{hint_path} · {size}").into()
                    } else {
                        hint_path.clone().into()
                    }
                });
                let detach_hover = self.fg().opacity(0.08);
                let detach_fg = self.fg();
                let detach = remove
                    .h_full()
                    .w(px(24.))
                    .p_0()
                    .rounded_l_none()
                    .rounded_r(px(7.))
                    .text_color(self.dim())
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                    .hover(move |s| s.bg(detach_hover).text_color(detach_fg))
                    .child(icon("x").size(px(12.)));
                row()
                    .id(format!("file-chip-{id}-{i}"))
                    .flex_none()
                    .h(px(28.))
                    .max_w(px(220.))
                    .rounded(px(7.))
                    .bg(self.over())
                    .text_size(px(12.))
                    .font_weight(weight())
                    .whitespace_nowrap()
                    .child(open_button)
                    .child(detach)
            };
            attachments = attachments.child(chip);
        }
        Some(attachments)
    }

    pub(super) fn compose_box(
        &self,
        thread: &api::Thread,
        fresh: bool,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let phone = window.viewport_size().width < px(640.);
        let editing = self.queue.editing(thread.id).is_some();
        let base_selection = self.composer_selection();
        let fallback = (!editing)
            .then(|| self.fallback_provider_selection(thread, base_selection))
            .flatten();
        if fallback.is_some() {
            let weak = cx.weak_entity();
            window.defer(cx, move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.resolve_unsent_provider() {
                        cx.notify();
                    }
                });
            });
        }
        let default_base_slot = window.use_keyed_state("worktree-default-base", cx, |_, _| {
            (None::<(Id, PathBuf)>, None::<(Id, String)>)
        });
        if thread.unsent && thread.project.is_some() && !self.status.branch.is_empty() {
            let linked = self
                .state
                .projects
                .iter()
                .any(|p| Some(p.id) == thread.project && p.path != thread.cwd);
            if let Some(plan) = &thread.planned_worktree
                && plan.start_ref.is_none()
                && !linked
            {
                let (fetched, seeded) = default_base_slot.read(cx);
                if self.branches.is_empty() {
                    let key = (thread.id, thread.cwd.clone());
                    if fetched.as_ref() != Some(&key) {
                        default_base_slot.update(cx, |slot, _| slot.0 = Some(key));
                        let thread_id = thread.id;
                        let weak = cx.weak_entity();
                        window.defer(cx, move |_, cx| {
                            let _ = weak.update(cx, |this, _| {
                                if this.selected == Some(thread_id) && this.branches.is_empty() {
                                    this.workspace(WorkspaceAction::Branches);
                                }
                            });
                        });
                    }
                } else if let Some(default) = self.default_worktree_base()
                    && (default.name != self.status.branch || default.remote.is_some())
                {
                    let key = (thread.id, default.name.clone());
                    if seeded.as_ref() != Some(&key) {
                        default_base_slot.update(cx, |slot, _| slot.1 = Some(key));
                        let thread_id = thread.id;
                        let next_plan = WorktreePlan {
                            start_ref: Some(default.name.clone()),
                            start_remote: default.remote.clone(),
                            from_remote: plan.from_remote,
                        };
                        let weak = cx.weak_entity();
                        window.defer(cx, move |_, cx| {
                            let _ = weak.update(cx, |this, _| {
                                if this.current().is_some_and(|t| {
                                    t.id == thread_id
                                        && t.unsent
                                        && t.planned_worktree
                                            .as_ref()
                                            .is_some_and(|p| p.start_ref.is_none())
                                }) {
                                    this.request(Request::Edit(
                                        thread_id,
                                        Edit::PlanWorktree(Some(next_plan)),
                                    ));
                                }
                            });
                        });
                    }
                }
            } else if thread.planned_worktree.is_none()
                && default_base_slot
                    .read(cx)
                    .1
                    .as_ref()
                    .is_some_and(|(id, _)| *id == thread.id)
            {
                default_base_slot.update(cx, |slot, _| slot.1 = None);
            }
        }
        let selection = fallback.as_ref().unwrap_or(base_selection);
        let owner = self.queue_owner(thread.id);
        let size = self
            .preference("prompt-size", "14")
            .parse::<f32>()
            .unwrap_or(14.)
            .clamp(10., 28.);
        let summary = if editing {
            ComposerTextSummary::from_state(self.queue_input().read(cx), size)
        } else {
            self.composer_text_state.clone()
        };
        let files = self
            .attachments
            .get(&owner)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let visible = self.visible_attachments(owner, files, cx);
        let files = visible.as_ref();
        let root = (!self.client.remote).then(|| thread.cwd.clone());
        let empty = summary.is_blank && files.is_empty();
        let stop = !editing && empty && self.has_live_work(thread);
        let send_size = px(if phone && !stop { 36. } else { 32. });
        let provider_ready = self.has_composer_model(thread, selection);
        // A CLI-created conversation can reference a provider the desktop
        // never enabled. Preserve the selected model without enabling Send.
        let show_model = editing
            || provider_ready
            || self.multiple_models.contains_key(&thread.id)
            || self.retained_unavailable_model(thread);
        let approving = self
            .questions
            .get(&thread.id)
            .is_some_and(Question::can_redirect);
        let offer = (!editing).then(|| self.offered_prompt(cx)).flatten();
        let label = if approving {
            "Send a message to decline and redirect the agent"
        } else if !show_model {
            "Enable a provider in Settings to send a message"
        } else {
            "Ask anything. @ files, $ skills, / commands"
        };
        let mut host = col().w_full().relative().min_w_0().flex_none();
        if !self.completing(thread.id) && self.stash_drawer.open == Some(thread.id) {
            host = host.child(self.stashed_prompts(thread.id, window, cx));
        }
        let prompt_font = self.preference("prompt-font", "");
        // Tab can move focus out of the editor without leaving the composer.
        // The selectors are shared with the collapsed toolbar. Keep the
        // previous layout when a selector or its popup gains focus.
        let nav = &self.area_focus.navigation;
        let expanded = self.composer_bounds.get().size.height >= px(100.);
        let toolbar_focused = nav["paperclip"].is_focused(window)
            || self.area_focus.attachments.contains_focused(window, cx)
            || nav["exit-plan"].is_focused(window)
            || (expanded && self.main_shelf_focus(cx).contains_focused(window, cx))
            || (expanded
                && (self.area_focus.rest_model.is_focused(window)
                    || self.area_focus.rest_permission.is_focused(window)));
        let editor_focused = if editing {
            self.queue_input()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        } else {
            self.composer_focus.is_focused(window)
        };
        // Opening a popup transfers focus to it. Keep the trigger in place
        // until the popup closes, including when the editor was expanded.
        let inactive = match self.menu {
            Some(Menu::Permissions | Menu::Models) if !self.model_picker.is_side() => {
                self.model_picker.resting
            }
            Some(Menu::Attachments) if !self.model_picker.is_side() => false,
            _ if self.media.is_some()
                || self.removing_image.is_some()
                || self.attachment_transfers.previewing()
                || self.edit_menu.is_some() =>
            {
                !expanded
            }
            _ => !toolbar_focused && !editor_focused,
        };
        let editing_quote = self.citations.edited_token_span(owner);
        let collapse_on_scroll = self.pref_on("composer-collapse", false);
        if !inactive || !collapse_on_scroll {
            if self.composer_scroll_collapsed.get() == Some(owner) {
                self.composer_scroll_collapsed.set(None);
            }
        }
        let scroll_collapsed =
            !phone && collapse_on_scroll && self.composer_scroll_collapsed.get() == Some(owner);
        // Blurring the editor while wide leaves it expanded on a subsequent
        // resize. Only a focus change in the compact layout or scrolling the
        // conversation with "Collapse composer on scroll" folds it again.
        let previous = self.compact_composer.get();
        let compact = if !inactive {
            Some(CompactComposer::Focused(owner))
        } else if !scroll_collapsed
            && (previous == Some(CompactComposer::Expanded(owner))
                || (!phone && previous == Some(CompactComposer::Focused(owner))))
        {
            Some(CompactComposer::Expanded(owner))
        } else if (phone || scroll_collapsed)
            && !editing
            && !fresh
            && editing_quote.is_none()
            && !self.questions.contains_key(&thread.id)
            && !summary.has_newline
            && self.completion.is_none()
            && files.iter().all(|p| self.image_attachment(p))
            // A folded prompt truncates when the window gets narrower.
            && (previous == Some(CompactComposer::Preview(owner))
                || self.fits_prompt_line(
                    &composer::reference::compact(self.queue_input().read(cx)),
                    width - 34.,
                    size,
                    prompt_font,
                    cx,
                ))
        {
            Some(CompactComposer::Preview(owner))
        } else {
            if scroll_collapsed {
                self.composer_scroll_collapsed.set(None);
            }
            None
        };
        self.compact_composer.set(compact);
        let resting = matches!(compact, Some(CompactComposer::Preview(_)));
        let mut surface = col()
            .relative()
            .w_full()
            .min_w_0()
            .flex_none()
            .border_1()
            .map(|s| self.composer_card(s))
            .map(|s| self.thread_drop_surface(s, owner))
            .drag_over::<composer::reference::TreeDrag>(|style, _, _, _| {
                style.border_color(rgba(0x346bf1b3)).bg(rgba(0x80808024))
            })
            .on_drop(
                cx.listener(|this, drag: &composer::reference::TreeDrag, window, cx| {
                    this.drop_tree_references(drag, window, cx);
                    cx.notify();
                }),
            )
            .rounded(px(16.))
            .pt(px(if phone && !resting { 6. } else { 8. }))
            .px(px(8.))
            .pb(px(8.))
            .gap(px(4.))
            .child(picker_anchor(
                &self.composer_bounds,
                self.completing(thread.id),
            ));
        if !resting {
            surface = surface
                .children(self.upload_progress(owner, cx))
                .children(self.attachment_row(owner, files, phone, cx));
        }
        let hovered_skill = self.hovered_skill(owner);
        let images = self.image_paths(files);
        let textarea_props = ComposerTextareaProps {
            workspace: cx.weak_entity(),
            field: self.queue_input().clone(),
            owner,
            root,
            images,
            editing_quote,
            hovered_skill,
            size,
            scale: scale::current(),
        };
        let mut pending_props = Some(textarea_props);
        let slot = window.use_keyed_state("composer-textarea-slot", cx, |_, cx| {
            let token = cx.new(|_| 0u64);
            let props = std::rc::Rc::new(std::cell::RefCell::new(pending_props.take().unwrap()));
            let view_token = token.clone();
            let view_props = props.clone();
            let view = cx.new(move |_| ComposerTextareaView {
                token: view_token,
                props: view_props,
            });
            ComposerTextareaSlot { token, props, view }
        });
        if let Some(next_props) = pending_props {
            let token = {
                let slot_ref = slot.read(cx);
                let changed = !slot_ref.props.borrow().same(&next_props);
                if changed {
                    *slot_ref.props.borrow_mut() = next_props;
                    Some(slot_ref.token.clone())
                } else {
                    None
                }
            };
            if let Some(token) = token {
                token.update(cx, |rev, cx| {
                    *rev = rev.wrapping_add(1);
                    cx.notify();
                });
            }
        }
        let textarea_view = slot.read(cx).view.clone();
        let input = composer::rich::editor_actions(self.queue_input(), self.state.environment_id)
            .relative()
            .min_h(px((size * 3.25).ceil() + 12.))
            // A single line does not fill the editor's minimum height. Keep
            // the remaining text area active when the user clicks below it.
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.prevent_default();
                    this.focus_composer(window, cx);
                }),
            )
            .ml(px(-2.))
            .mr(px(-7.))
            .text_size(px(size))
            .line_height(px(size * 1.625))
            .when(!prompt_font.is_empty(), |s| {
                s.font_family(prompt_font.to_owned())
            })
            .when(
                summary.is_empty && files.is_empty() && offer.is_none(),
                |s| {
                    s.child(
                        div()
                            .absolute()
                            .top(px(7.))
                            .left(px(10.))
                            .right(px(10.))
                            .text_color(self.dim())
                            .child(self.desktop_label(self.tr(label))),
                    )
                },
            )
            .child(textarea_view)
            .when_some(offer, |s, offer| s.child(self.prediction_hint(offer, cx)));
        let narrow = width < 340.;
        let compact_settings = !show_model && (234.0..264.).contains(&width);
        let mut tools = row()
            .w_full()
            .min_w_0()
            .h(send_size)
            .gap(px(if width < 235. {
                2.
            } else if compact_settings {
                6.
            } else {
                8.
            }))
            // The access hint replaces the attachment control in this narrow
            // state. Let its icon sit in the draft's left padding.
            .when(compact_settings, |s| s.w_auto().ml(px(-12.)))
            .child(
                self.navigation_tool(
                    "paperclip",
                    Act::Menu(Menu::Attachments),
                    icon("paperclip")
                        .when(phone, |s| s.size(px(18.)))
                        .when(!phone, |s| s.relative().top(px(1.))),
                    false,
                    cx,
                )
                .when(phone, |s| s.size(px(32.)))
                .when(self.area_focus.keyboard_hint == Some("paperclip"), |s| {
                    s.shadow(self.inset_focus_ring(2.))
                })
                .when(compact_settings || approving, |s| s.hidden())
                .when(
                    self.menu == Some(Menu::Attachments) && !self.model_picker.is_side(),
                    |s| s.bg(self.over()),
                ),
            );
        if selection.plan {
            let mut plain = selection.clone();
            plain.plan = false;
            tools = tools.child(
                self.button("plan", Act::Choose(plain), cx)
                    .when(fresh, |s| {
                        s.track_focus(&self.area_focus.navigation["exit-plan"])
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                    })
                    .text_size(px(12.))
                    .text_color(rgb(0x6699ff))
                    .bg(rgba(0x346bf122))
                    .when(width > 360., |s| s.child("Plan"))
                    .child(icon("x").size(px(12.)).text_color(rgb(0x6699ff)))
                    .tooltip(|w, cx| Tooltip::new("Exit plan mode").build(w, cx)),
            );
        }
        // The model label absorbs pressure between the attachment and primary actions.
        let mut controls = row()
            .min_w_0()
            .flex_1()
            .justify_end()
            .gap(px(2.))
            .when(resting, |s| s.justify_start().h(px(28.)).ml(px(7.)));
        if show_model {
            let models = self.multiple_models.get(&thread.id);
            let model = models.map_or_else(
                || self.composer_model_label(selection),
                |choices| choices.label(self, false),
            );
            let unavailable = models.map_or_else(
                || self.unavailable_model(selection),
                |choices| choices.selections.iter().any(|s| self.unavailable_model(s)),
            );
            let effort = if models.is_some() {
                String::new()
            } else {
                self.effort_label(selection)
            };
            // At phone widths drop the permission caption before cutting off
            // the model. Keep the glyph until the whole mode block overflows.
            let (show_label, overflow) = if phone {
                let text = cx.text_system();
                let family = self.preference(
                    "interface-font",
                    if cfg!(target_os = "macos") {
                        ".SystemUIFont"
                    } else {
                        "Inter Variable"
                    },
                );
                let mut label = font(family.to_owned());
                label.weight = weight();
                let face = text.resolve_font(&label);
                let measure = |value: &str, size: f32| -> f32 {
                    value
                        .chars()
                        .map(|ch| {
                            text.advance(face, px(size), ch)
                                .map_or(size * 0.5, |s| unscale_px(s.width))
                        })
                        .sum()
                };
                let detail = if unavailable {
                    measure("Unavailable", 12.) + 14.
                } else if !effort.is_empty() {
                    measure(&effort, 16.) + 4.
                } else {
                    0.
                };
                // Card padding, attachment, send and gaps consume 102px.
                // The model chip also owns 38px of chrome around its label.
                let left = width - 102. - 38. - measure(&model, 16.) - detail;
                (
                    left >= 44. + measure(selection.permission.label(), 16.),
                    left < 34.,
                )
            } else {
                (width >= 369., width < 369.)
            };
            let model_over = self.over();
            let model_fg = self.fg();
            let mut model_button = self
                .button_base("model", Act::Menu(Menu::Models), cx)
                .relative()
                .min_w_0()
                .flex_shrink(1.)
                .gap(px(6.))
                .when(phone, |s| s.text_size(px(16.)))
                .when(narrow, |s| s.px(px(9.)))
                .track_focus(&self.area_focus.rest_model.clone().tab_stop(!thread.unsent))
                .when(
                    self.area_focus.keyboard_hint == Some("composer-model"),
                    |s| s.shadow(self.inset_focus_ring(if phone { 2. } else { 1. })),
                )
                .when(resting, |s| {
                    s.h(px(28.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::NORMAL)
                        .gap(px(4.))
                })
                .text_color(self.scheme_color(
                    "control",
                    if self.state.options.light {
                        rgb(0x383838)
                    } else {
                        rgb(0xc4c4c4)
                    },
                ))
                .when(
                    matches!(self.menu, Some(Menu::Models | Menu::Effort))
                        && !self.model_picker.is_side(),
                    |s| s.bg(self.over()),
                )
                .child(picker_anchor(
                    &self.model_bounds,
                    self.menu == Some(Menu::Models),
                ))
                .map(|button| {
                    if let Some(models) = models {
                        let mut badges = row().flex_none();
                        for (i, other) in models.selections.iter().take(3).enumerate() {
                            badges = badges.child(row().when(i != 0, |r| r.ml(px(-5.))).child(
                                self.provider_badge(
                                    &other.provider,
                                    provider_icon(&other.provider),
                                ),
                            ));
                        }
                        button.child(badges)
                    } else {
                        button.child(self.provider_badge(
                            &selection.provider,
                            provider_icon(&selection.provider),
                        ))
                    }
                })
                .when(resting, |s| s.text_color(self.dim()))
                .hover(move |s| {
                    if resting {
                        s.bg(model_over)
                    } else {
                        s.bg(model_over).text_color(model_fg)
                    }
                })
                .aria_label("Choose model and reasoning effort");
            if width >= 235. && (!selection.plan || width >= 270.) {
                model_button =
                    model_button.child(div().min_w_0().truncate().child(self.desktop_label(model)));
                if unavailable {
                    model_button = model_button.child(self.unavailable_badge(phone));
                } else if !effort.is_empty() {
                    model_button = if self.preference("effort-display", "Word") == "Bars" {
                        let selected = match selection.effort.to_ascii_lowercase().as_str() {
                            "none" | "off" => 0,
                            "minimal" | "low" => 1,
                            "medium" => 2,
                            "high" => 3,
                            "xhigh" | "max" | "ultra" => 4,
                            _ => 2,
                        };
                        let mut bars = row().items_end().gap(px(2.));
                        for i in 1..=4 {
                            bars = bars.child(
                                div().w(px(3.)).rounded(px(1.)).h(px(3. * i as f32)).bg(
                                    if i <= selected {
                                        self.dim()
                                    } else {
                                        self.over()
                                    },
                                ),
                            );
                        }
                        model_button.child(bars)
                    } else {
                        model_button.child(
                            div()
                                .flex_none()
                                .ml(px(if resting || phone { -2. } else { -3. }))
                                .when(narrow, |s| s.max_w(relative(0.65)).truncate())
                                .text_color(self.dim())
                                .child(self.desktop_label(effort)),
                        )
                    };
                }
                if !unavailable && models.is_none() {
                    model_button = model_button.children(self.model_trait_icons(selection));
                }
            }
            if let Some(models) = models {
                model_button = self.with_hint(
                    model_button,
                    "draft-model-list",
                    models.label(self, true),
                    true,
                    cx,
                );
            }
            controls = controls.child(model_button);
            if !fresh && self.show_permission_chip(thread, selection) {
                controls = controls.child(self.permission_button(
                    resting,
                    !resting && show_label,
                    !resting && overflow,
                    phone,
                    cx,
                ));
            }
        } else {
            let over = self.over();
            let fg = self.fg();
            controls = controls.child(
                self.button_base("provider-settings", Act::Settings("Providers"), cx)
                    .track_focus(&self.area_focus.rest_model.clone().tab_stop(!thread.unsent))
                    .when(
                        self.area_focus.keyboard_hint == Some("composer-model"),
                        |s| s.shadow(self.inset_focus_ring(1.)),
                    )
                    .when(phone, |s| s.text_size(px(16.)))
                    .min_w_0()
                    .flex_shrink(1.)
                    .when(narrow, |s| s.px_0().gap(px(3.)))
                    .when(compact_settings, |s| s.relative().left(px(-10.)))
                    .aria_label("Open provider settings")
                    .when(narrow, |button| {
                        action_hint(button, self.tr("Open provider settings"))
                    })
                    .text_color(if self.state.options.light {
                        rgb(0x303030)
                    } else {
                        rgb(0xc4c4c4)
                    })
                    .hover(move |s| s.bg(over).text_color(fg))
                    .child(icon("circle-alert"))
                    .when(width >= 234., |s| {
                        s.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(self.tr("Open provider settings")),
                        )
                    }),
            );
        }
        if resting {
            let value = self.queue_input().read(cx).value();
            let text = if !value.trim().is_empty() {
                value.to_string()
            } else if !show_model {
                "Enable a provider in Settings".into()
            } else {
                offer.map_or_else(
                    || "Ask anything...".into(),
                    |suggestion| suggestion.text.clone(),
                )
            };
            // While the panel covers the folded editor, keep its focus handle
            // available so closing the panel can restore the original input.
            let prompt = self
                .resting_prompt(thread.id, &text, value.trim().is_empty(), files, cx)
                .id("compact-composer-preview")
                .when(self.panel.is_some() && self.panel_sheet(window), |s| {
                    let handle = if editing {
                        self.queue_input().read(cx).focus_handle(cx)
                    } else {
                        self.composer_focus.clone()
                    };
                    s.track_focus(&handle)
                });
            let action = if empty
                && !self.has_live_work(thread)
                && self.resume_action(thread).is_none()
            {
                row()
                    .size(px(32.))
                    .rounded_full()
                    .justify_center()
                    .bg(self.scheme_color("accent", rgb(0x346bf1)))
                    .opacity(0.64)
                    .child(send_arrow().text_color(rgb(0xffffff)))
                    .into_any_element()
            } else {
                self.primary_composer_action(thread, empty, provider_ready, resting, px(32.), cx)
            };
            return host.child(surface.child(prompt.child(action)).child(controls));
        }
        tools = tools.child(controls).child(self.primary_composer_action(
            thread,
            empty,
            provider_ready,
            resting,
            send_size,
            cx,
        ));
        host.child(surface.child(input).child(tools))
    }

    pub(in crate::ui) fn resting_prompt(
        &self,
        thread: Id,
        text: &str,
        placeholder: bool,
        files: &[PathBuf],
        cx: &Context<Self>,
    ) -> Div {
        let mut chips = Vec::new();
        for (span, link) in api::message_links(text) {
            let (symbol, label, color) = match link {
                MessageLink::Quote(q) => (
                    "quote",
                    q.label(),
                    if self.state.options.light {
                        0x1447e6
                    } else {
                        0x51a2ff
                    },
                ),
                MessageLink::UnboundThread(_, label) => {
                    chips.push((span, Self::unbound_thread(label.into(), cx)));
                    continue;
                }
                MessageLink::Thread(id, label) => {
                    chips.push((span, self.thread_badge(id, label.into(), cx)));
                    continue;
                }
                MessageLink::Machine(id, label) => {
                    chips.push((span, self.machine_badge(id, label.into(), cx)));
                    continue;
                }
                MessageLink::Image(_, name) => ("image", name, 0x00bbba),
                MessageLink::Terminal(data) => ("terminal", data.label(), 0x00bc86),
                MessageLink::Review(note) => ("file", note.label(), 0xae82ff),
                MessageLink::Side(id) => ("message-square-dashed", self.side_title(id), 0x00bbba),
            };
            chips.push((
                span,
                row()
                    .min_w_0()
                    .gap(px(3.))
                    .text_color(rgb(color))
                    .child(icon(symbol).size(px(13.)).text_color(rgb(color)))
                    .child(div().min_w_0().truncate().child(label)),
            ));
        }
        if !placeholder && let Some((_, _, input)) = self.reply_context(thread) {
            for span in input.read(cx).tokens() {
                if let Some(chip) = composer::reference::badge(span.token(), cx) {
                    chips.push((span.range(), chip));
                }
            }
        }
        chips.sort_by_key(|(span, _)| span.start);
        let mut preview = row().min_w_0().truncate();
        let mut start = 0;
        for (span, chip) in chips {
            if span.start < start || span.end > text.len() {
                continue;
            }
            if span.start > start {
                preview = preview.child(text[start..span.start].to_owned());
            }
            preview = preview.child(chip);
            start = span.end;
        }
        if start < text.len() {
            preview = preview.child(div().min_w_0().truncate().child(text[start..].to_owned()));
        }
        let mut prompt = row().w_full().h(px(32.)).px(px(4.)).gap(px(8.)).child(
            row()
                .id(format!("expand-composer-{thread}"))
                .aria_label("Expand composer")
                .flex_1()
                .min_w_0()
                .h_full()
                .cursor_text()
                .text_size(px(14.))
                .when(placeholder, |s| s.text_color(self.dim()))
                .child(preview)
                .on_click(cx.listener(move |this, _, w, cx| {
                    if !this.focus_side(thread, w, cx) {
                        if this.near_bottom() {
                            this.timeline.scroll_to_bottom();
                        }
                        this.focus_composer(w, cx);
                    }
                    cx.notify();
                })),
        );
        for (i, path) in files.iter().take(3).enumerate() {
            prompt = prompt.child(self.image_chip(
                format!("preview-{thread}-{i}"),
                path.clone(),
                Some(thread),
                26.,
                cx,
            ));
        }
        if files.len() > 3 {
            prompt = prompt.child(small().child(format!("+{}", files.len() - 3)));
        }
        prompt
    }

    pub(in crate::ui) fn fits_prompt_line(
        &self,
        value: &str,
        width: f32,
        size: f32,
        face: &str,
        cx: &App,
    ) -> bool {
        if value.is_empty() {
            return true;
        }
        let family = if face.is_empty() {
            self.preference(
                "interface-font",
                if cfg!(target_os = "macos") {
                    ".SystemUIFont"
                } else {
                    "Inter Variable"
                },
            )
        } else {
            face
        };
        let text = cx.text_system();
        let face = text.resolve_font(&font(family.to_owned()));
        let mut used = 0.;
        let short;
        let value = if value.contains("-citation://v1/")
            || value.contains("-context://v1/image/")
            || value.contains("[[terminal:")
        {
            used = api::message_links(value).len() as f32 * 34.;
            short = api::prompt_label(value);
            &short
        } else {
            value
        };
        for ch in value.chars() {
            used += text
                .advance(face, px(size), ch)
                .map_or(size * 0.5, |advance| unscale_px(advance.width));
            if used > width {
                return false;
            }
        }
        true
    }

    fn primary_composer_action(
        &self,
        thread: &api::Thread,
        empty: bool,
        ready: bool,
        resting: bool,
        send_size: Pixels,
        cx: &Context<Self>,
    ) -> AnyElement {
        if self.disconnected || !self.can_operate_threads() {
            let label = if self.disconnected {
                "Environment disconnected"
            } else {
                "This connection cannot change threads."
            };
            let button = row()
                .id("disabled-send")
                .aria_label(label)
                .size(send_size)
                .flex_none()
                .rounded_full()
                .justify_center()
                .bg(self.scheme_color("accent", rgb(0x346bf1)))
                .opacity(0.48)
                .child(send_arrow().text_color(rgb(0xffffff)));
            return action_hint(button, label).into_any_element();
        }
        if self.queue.editing(thread.id).is_some() {
            return self.queued_save_button(thread, empty, send_size, cx);
        }
        let setup = self.setting_up.get(&thread.id);
        let stop = self.has_live_work(thread) && empty;
        if !stop
            && empty
            && let Some(action) = self.resume_action(thread)
        {
            let id = thread.id;
            let button = row()
                    .id("resume-thread")
                    .aria_label("Resume thread")
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .size(send_size)
                    .flex_none()
                    .rounded_full()
                    .justify_center()
                    .cursor_pointer()
                    .bg(self.scheme_color("accent", rgb(0x346bf1)))
                    .hover(|s| s.opacity(0.85))
                    .child(svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
                        <path fill="currentColor" d="M5 6a2.5 2.5 0 0 1 3.75-2.17l11 6a2.5 2.5 0 0 1 0 4.34l-11 6A2.5 2.5 0 0 1 5 18Z"/>
                    </svg>"#.as_slice()).size(px(16.)).text_color(rgb(0xffffff)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.resume_thread(id, action.clone(), cx);
                    }));
            return action_hint(button, "Resume thread").into_any_element();
        }
        let no_files = self.attachments.get(&thread.id).is_none_or(Vec::is_empty)
            && !self.composer_text_state.has_inline_refs;
        let normalized_slash = (no_files && self.composer_text_state.starts_slash).then(|| {
            let text = self.composer_text_state.slash_text.as_deref().unwrap_or("");
            match text.split_once(char::is_whitespace) {
                Some((cmd, rest)) => format!("{} {rest}", cmd.to_ascii_lowercase()),
                None => text.to_ascii_lowercase(),
            }
        });
        let command = normalized_slash.as_deref().and_then(|text| {
            ProviderCommand::for_driver(self.driver_for(&self.selection.provider), text, &[])
        });
        let can_steer = thread.running
            && no_files
            && command.is_none_or(ProviderCommand::during_turn)
            && !self.questions.contains_key(&thread.id)
            && self.driver_for(&thread.selection.provider) == "Codex"
            && thread.selection == self.selection;
        let steer = can_steer && self.preference("follow-up", "Steer") == "Steer";
        // The draft can still enter provider setup when a saved CLI went
        // missing. send_message checks readiness before it submits anything.
        let submit = self.can_try_submit(thread, ready);
        let enabled = stop || (submit && !empty);
        let (action, tip, bg, glyph) = if let Some(job) = setup.filter(|_| empty) {
            (
                Act::Request(Request::CancelWorktree(thread.id, job.prompt)),
                "Cancel",
                rgb(0xe33c44),
                "square",
            )
        } else if stop && thread.background_only {
            (Act::Stop, "Stop background work", rgb(0xe33c44), "square")
        } else if stop {
            (Act::Stop, "Stop", rgb(0xe33c44), "square")
        } else if command.is_none()
            && self
                .questions
                .get(&thread.id)
                .is_some_and(Question::can_redirect)
        {
            (
                Act::Steer,
                "Decline and redirect",
                self.scheme_color("accent", rgb(0x346bf1)),
                "arrow-up",
            )
        } else if steer {
            (Act::Steer, "Steer", rgb(0x3054aa), "corner-up-right")
        } else if thread.running {
            (
                Act::Send(false),
                "Queue",
                self.scheme_color("accent", rgb(0x346bf1)),
                "list-plus",
            )
        } else {
            (
                Act::Send(false),
                "Submit message",
                self.scheme_color("accent", rgb(0x346bf1)),
                "arrow-up",
            )
        };
        let artwork = (!stop).then(|| self.stage_art(true)).flatten();
        if !enabled {
            let illustrated = artwork.is_some();
            // T3 uses the same disabled Send tooltip when no provider is
            // available as it does when the environment is offline, and shows
            // no active hover tooltip when disabled due to an empty composer.
            let hint = if submit {
                tip
            } else if self.status.missing {
                "Workspace folder missing"
            } else {
                "Environment disconnected"
            };
            let button = row()
                .id("disabled-send")
                .aria_label(hint)
                .relative()
                .justify_center()
                .size(send_size)
                .flex_none()
                .rounded_full()
                .when(!illustrated, |s| {
                    s.bg(self.scheme_color("accent", rgb(0x346bf1)))
                })
                .opacity(0.64)
                .children(artwork)
                .child(send_arrow().text_color(rgb(0xffffff)));
            if submit {
                return button.into_any_element();
            }
            return action_hint(button, self.tr(hint)).into_any_element();
        }
        let mut button = self
            .button_base("send", action, cx)
            .p_0()
            .size(send_size)
            .rounded_full()
            .relative()
            .when(artwork.is_none(), |s| s.bg(bg))
            .children(artwork)
            .hover(|s| s.opacity(0.85));
        if resting && !stop {
            button = button.aria_label(tip);
        } else if thread.unsent && !stop {
            button = self.with_hint(
                button
                    .track_focus(&self.area_focus.navigation["draft-send"])
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(0.))),
                "draft-send",
                "Submit message".into(),
                true,
                cx,
            );
        } else if !thread.running && !stop {
            button = action_hint(button.aria_label(tip), self.tr(tip));
        } else {
            button = button.tooltip(move |w, cx| Tooltip::new(tip).build(w, cx));
        }
        if stop {
            button = button
                .aria_label(if thread.background_only {
                    "Stop background work"
                } else {
                    "Stop generation"
                })
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .child(div().size(px(8.)).rounded(px(1.)).bg(rgb(0xffffff)));
        } else {
            button = button.child(
                if glyph == "arrow-up" {
                    send_arrow()
                } else {
                    icon(glyph)
                }
                .text_color(rgb(0xffffff)),
            );
        }
        button.into_any_element()
    }

    fn permission_button(
        &self,
        compact: bool,
        label: bool,
        overflow: bool,
        phone: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let permission = &self.composer_selection().permission;
        let (glyph, description) = Self::permission_mode(permission);
        let tooltip = self.permission_tooltip(permission);
        self.with_hint(
            self.button("access", Act::Menu(Menu::Permissions), cx),
            "access",
            tooltip,
            true,
            cx,
        )
        .relative()
        .track_focus(&self.area_focus.rest_permission.clone().tab_stop(!compact))
        .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
        .when(phone, |s| s.text_size(px(16.)))
        .when(!label, |s| s.px(px(9.)))
        .when(compact, |s| {
            s.h(px(if phone { 28. } else { 24. }))
                .text_size(px(if phone { 14. } else { 12. }))
                .font_weight(FontWeight::NORMAL)
        })
        .when(
            self.menu == Some(Menu::Permissions) && !self.model_picker.is_side(),
            |s| s.bg(self.over()),
        )
        .text_color(if compact {
            self.dim()
        } else if self.state.options.light {
            rgb(0x383838)
        } else {
            rgb(0xc4c4c4)
        })
        .gap(px(6.))
        .child(picker_anchor(
            &self.permissions_bounds,
            self.menu == Some(Menu::Permissions),
        ))
        .child(
            icon(if overflow { "ellipsis" } else { glyph })
                .text_color(self.dim())
                .size(px(if compact { 12. } else { 16. })),
        )
        .when(label, |s| s.child(self.desktop_label(permission.label())))
        .aria_label("Permissions")
        .aria_description(description)
    }

    pub(super) fn context_strip(
        &self,
        thread: &api::Thread,
        width: f32,
        phone: bool,
        cx: &Context<Self>,
    ) -> Div {
        let mut strip = row()
            .h(px(if phone { 36. } else { 32. }))
            .pt(px(8.))
            .px(px(8.))
            .gap(px(4.))
            .text_color(self.dim())
            .text_size(px(if phone { 14. } else { 12. }));
        let hover = self.fg().opacity(0.04);
        let hosts = self.draft_hosts(cx);
        if let Some(host) = hosts.iter().find(|h| h.current) {
            let command = self.binding("composer.host");
            let label = if command.is_empty() {
                host.name.clone()
            } else {
                format!("{} · {}", host.name, shortcuts::label(command))
            };
            let trigger = self
                .button_base("draft-host", Act::Menu(Menu::DraftHost), cx)
                .track_focus(&self.area_focus.navigation["draft-host"])
                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                .relative()
                .min_w_0()
                .flex_shrink(1.)
                .child(capture_bounds(&self.host_bounds))
                .h(px(24.))
                .gap(px(6.))
                .font_weight(FontWeight::NORMAL)
                .hover(move |s| s.bg(hover))
                .when(self.menu == Some(Menu::DraftHost), |s| s.bg(hover))
                .child(icon(host.glyph).size(px(12.)))
                .when(width > 490., |s| {
                    s.child(div().max_w(px(125.)).truncate().child(host.name.clone()))
                });
            strip = strip.child(self.with_hint(trigger, "draft-host", label, true, cx));
        }
        if let Some(id) = thread.project
            && (!self.status.branch.is_empty() || self.draft_worktree_plan(thread).is_some())
        {
            let worktree = self
                .state
                .projects
                .iter()
                .any(|p| p.id == id && p.path != thread.cwd);
            let menu = self.workspace_menu(thread);
            let (glyph, name) = if self.draft_worktree_plan(thread).is_some() {
                ("folder-git-2", "New worktree")
            } else if worktree {
                ("folder-git", "Current worktree")
            } else {
                ("folder", "Current checkout")
            };
            let key = self.binding("composer.workspace");
            let forced = self.has_multiple_models();
            let hint = if forced {
                "Each model starts in its own worktree.".to_owned()
            } else if key.is_empty() || !thread.unsent {
                name.to_owned()
            } else {
                format!("{name} · {}", shortcuts::label(key))
            };
            let trigger = if forced {
                row()
                    .id("workspace")
                    .px(px(8.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .opacity(0.7)
            } else {
                self.button_base("workspace", Act::Menu(menu), cx)
                    .track_focus(&self.area_focus.navigation["workspace"])
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                    .hover(move |s| s.bg(hover))
            }
            .relative()
            .child(capture_bounds(&self.workspace_bounds))
            .h(px(24.))
            .font_weight(FontWeight::NORMAL)
            .gap(px(6.))
            .when(self.menu == Some(menu), |s| s.bg(hover))
            .child(icon(glyph).size(px(12.)))
            .when(width > 320. && (hosts.is_empty() || width > 530.), |s| {
                s.child(self.desktop_label(name))
            });
            strip = strip.child(self.with_hint(trigger, "workspace", hint, true, cx));
        }
        // Below the composer surface's 36rem breakpoint, the branch stays
        // with the checkout. Only Permissions is aligned to the far edge.
        if width >= 576. {
            strip = strip.child(spacer());
        }
        if thread.project.is_some() && !self.status.branch.is_empty() {
            let trigger = self
                .button_base("branch", Act::Menu(Menu::Branches), cx)
                .track_focus(&self.area_focus.navigation["branch"])
                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                .hover(move |s| s.bg(hover))
                .when(self.menu == Some(Menu::Branches), |s| s.bg(hover))
                .relative()
                .min_w_0()
                .flex_shrink(1.)
                .font_weight(FontWeight::NORMAL)
                .h(px(24.))
                .child(capture_bounds(&self.branch_bounds))
                .child(icon("git-branch").size(px(12.)))
                .when(width > 320., |s| {
                    s.child(
                        div()
                            .truncate()
                            .child(self.desktop_label(self.draft_branch_label(thread))),
                    )
                });
            strip = strip.child(self.with_branch_copy(
                trigger,
                self.draft_branch(thread).to_owned(),
                cx,
            ));
        }
        if width < 576. {
            strip = strip.child(spacer());
        }
        let show_label = width > 320. || thread.project.is_none() && width >= 180.;
        strip.child(self.permission_button(true, show_label, false, phone, cx))
    }
    pub(in crate::ui) fn draft_strip_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.menu.is_some()
            || self.settings.is_some()
            || k.modifiers.control
            || k.modifiers.platform
            || k.modifiers.alt
            || !matches!(k.key.as_str(), "tab" | "space" | "enter")
        {
            return false;
        }
        if k.key == "tab" && self.completion.is_none() {
            let input = self.queue_input().clone();
            if input.read(cx).focus_handle(cx).is_focused(window)
                && composer::rich::list_indent(&input, k.modifiers.shift, window, cx)
            {
                cx.notify();
                return true;
            }
        }
        let Some(t) = self.current().filter(|t| t.unsent) else {
            return false;
        };
        if t.running || self.setting_up.contains_key(&t.id) {
            return false;
        }
        let nav = &self.area_focus.navigation;
        let editor = self.composer.read(cx).focus_handle(cx).is_focused(window);
        if editor && (k.key != "tab" || k.modifiers.shift || self.completion.is_some()) {
            return false;
        }
        let sidebar = if self.sidebar && window.viewport_size().width >= px(768.) {
            "panel-left-close"
        } else {
            "panel-left"
        };
        let back_from_header =
            k.key == "tab" && k.modifiers.shift && nav[sidebar].is_focused(window);
        if !editor
            && !back_from_header
            && !self.area_focus.rest_model.is_focused(window)
            && !self.area_focus.rest_permission.is_focused(window)
            && ![
                "workspace",
                "branch",
                "draft-host",
                "paperclip",
                "exit-plan",
                "draft-send",
            ]
            .iter()
            .any(|n| nav[*n].is_focused(window))
        {
            return false;
        }
        self.resolve_unsent_provider();
        let Some(t) = self.current().filter(|t| t.unsent) else {
            return false;
        };
        let nav = &self.area_focus.navigation;
        let mut controls = Vec::with_capacity(9);
        let selection = self.composer_selection();
        let ready = self.has_composer_model(t, selection);
        let show_model = ready || self.has_multiple_models() || self.retained_unavailable_model(t);
        let width = unscale_px(self.composer_bounds.get().size.width);
        if show_model || !(234.0..264.).contains(&width) {
            controls.push((&nav["paperclip"], Act::Menu(Menu::Attachments)));
        }
        if selection.plan {
            let mut plain = selection.clone();
            plain.plan = false;
            controls.push((&nav["exit-plan"], Act::Choose(plain)));
        }
        controls.push((
            &self.area_focus.rest_model,
            if show_model {
                Act::Menu(Menu::Models)
            } else {
                Act::Settings("Providers")
            },
        ));
        if self.can_try_submit(t, ready)
            && (!self.composer.read(cx).value().trim().is_empty()
                || self
                    .attachments
                    .get(&t.id)
                    .is_some_and(|files| !files.is_empty()))
        {
            controls.push((&nav["draft-send"], Act::Send(false)));
        }
        if self.draft_hosts(cx).iter().any(|h| h.current) {
            controls.push((&nav["draft-host"], Act::Menu(Menu::DraftHost)));
        }
        if t.project.is_some()
            && (!self.status.branch.is_empty() || self.draft_worktree_plan(t).is_some())
        {
            if !self.has_multiple_models() {
                controls.push((&nav["workspace"], Act::Menu(self.workspace_menu(t))));
            }
            if !self.status.branch.is_empty() {
                controls.push((&nav["branch"], Act::Menu(Menu::Branches)));
            }
        }
        controls.push((
            &self.area_focus.rest_permission,
            Act::Menu(Menu::Permissions),
        ));
        if editor {
            controls[0].0.focus(window, cx);
        } else if back_from_header {
            self.area_focus.rest_permission.focus(window, cx);
        } else if let Some(i) = controls.iter().position(|(h, _)| h.is_focused(window)) {
            if k.key != "tab" {
                self.act(controls[i].1.clone(), window, cx);
            } else if k.modifiers.shift && i == 0 {
                self.focus_composer(window, cx);
            } else if !k.modifiers.shift && i + 1 == controls.len() {
                nav[sidebar].focus(window, cx);
            } else {
                controls[if k.modifiers.shift { i - 1 } else { i + 1 }]
                    .0
                    .focus(window, cx);
            }
        } else {
            return false;
        }
        cx.notify();
        true
    }
}
