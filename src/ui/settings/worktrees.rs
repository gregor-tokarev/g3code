use super::*;
mod cleanup;

const LOCATION: &str = "worktree-directory";
const REMOTE: &str = "worktree-from-remote";
const NAMING: &str = "branch-naming";
const PREFIX: &str = "worktree-prefix";
const STATIC: &str = "Static prefix";
const SEMANTIC: &str = "Semantic prefix";
const CUSTOM: &str = "Custom instructions";
const INSTRUCTIONS: &str = "branch-name-instructions";
const SUBMODULES: &str = "worktree-submodules";

pub(super) struct Draft {
    thread: Id,
    cwd: PathBuf,
    remote: bool,
}

#[derive(Default)]
pub(super) struct Cleanup {
    ages: HashMap<&'static str, cleanup::Age>,
    pending: Option<u64>,
    pub candidates: Vec<UnusedWorktree>,
    result: Option<String>,
}

impl Workspace {
    pub(super) fn run_cleanup(&mut self, id: Option<Id>) {
        let state = &mut self.preferences.cleanup;
        if state.pending.is_some() || self.state.client_scopes.is_some() {
            return;
        }
        state.result = None;
        let request = match id {
            Some(id) if state.candidates.iter().any(|item| item.id == id) => {
                Request::RemoveUnusedWorktree(id)
            }
            Some(_) => return,
            None => {
                state.candidates.clear();
                Request::ListUnusedWorktrees
            }
        };
        match self.client.send(request) {
            Ok(serial) => state.pending = Some(serial),
            Err(error) => state.result = Some(error.to_string()),
        }
    }

    pub(in crate::ui) fn cleanup_response(&mut self, serial: Option<u64>, event: &api::Event) {
        let state = &mut self.preferences.cleanup;
        if state.pending.is_none()
            || (state.pending != serial && !matches!(event, api::Event::Disconnected(_)))
        {
            return;
        }
        state.pending = None;
        match event {
            api::Event::UnusedWorktrees(items) => {
                let project = self.preferences.scope;
                state.candidates = items
                    .iter()
                    .filter(|item| project.is_none() || item.project == project)
                    .cloned()
                    .collect();
                if state.candidates.is_empty() {
                    state.result = Some("No unused worktrees are safe to remove.".into());
                }
            }
            api::Event::RemovedWorktree(id) => {
                state.candidates.retain(|item| item.id != *id);
                state.result = Some("Worktree removed. The branch was kept.".into());
            }
            api::Event::Error(problem) | api::Event::Disconnected(problem) => {
                state.candidates.clear();
                state.result = Some(problem.clone());
            }
            _ => {}
        }
    }

    pub(in crate::ui::settings) fn worktree_review(&self, cx: &Context<Self>) -> Div {
        let cleanup = &self.preferences.cleanup;
        let owner = self.state.client_scopes.is_none();
        let pending = cleanup.pending.is_some();
        let mut rows = vec![self.settings_row(
            "Unused worktrees",
            if owner {
                "Review unused worktrees created here after their threads are deleted. Local changes, ignored files and commits outside the default branch are kept."
            } else {
                "Only the environment owner can review and remove worktrees."
            },
            self.settings_button("worktree-review", cx, |this, _, _| this.run_cleanup(None))
                .when(!owner || pending, |s| s.opacity(0.5).cursor_default())
                .child(if pending { "Checking…" } else { "Review" }),
        )];
        if let Some(result) = &cleanup.result {
            rows.push(
                div()
                    .px(px(16.))
                    .py(px(12.))
                    .text_color(self.dim())
                    .child(result.clone()),
            );
        }
        for item in &cleanup.candidates {
            let id = item.id;
            rows.push(
                self.settings_row(
                    item.branch.clone(),
                    item.path.display().to_string(),
                    self.settings_button(format!("cleanup-{id}"), cx, move |this, _, _| {
                        if this.preferences.cleanup.pending.is_none() {
                            this.preferences.dialog = Some(Dialog::RemoveWorktree(id));
                        }
                    })
                    .when(pending, |s| s.opacity(0.5).cursor_default())
                    .child("Remove…"),
                ),
            );
        }
        self.section("Worktrees", rows)
    }
}

impl Workspace {
    fn reset_worktree(&self, key: &'static str, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let saved = self.thread_setting_key(key);
        let default = match key {
            LOCATION | INSTRUCTIONS => "",
            REMOTE => "true",
            SUBMODULES => "Recursive",
            NAMING => STATIC,
            PREFIX => "g3",
            _ => "",
        };
        let changed = if self.preferences.scope.is_some() {
            self.state.options.preferences.contains_key(&saved)
        } else {
            self.thread_preference(key, default) != default
        };
        changed.then(|| {
            self.settings_click(format!("reset-{key}"), cx, move |this, _, _| {
                this.preferences.inputs.remove(key);
                if key == INSTRUCTIONS {
                    this.preferences.branch_instructions = None;
                }
                this.state.options.preferences.remove(&saved);
                this.save_settings();
            })
            .aria_label(format!("Reset {key} to default"))
            .size(px(18.))
            .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
        })
    }

    fn worktree_input(
        &mut self,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (label, detail, placeholder, default) = if key == LOCATION {
            (
                "Worktree location",
                r"Folder where new worktrees are created, on any drive, such as D:\worktrees or ~/worktrees. Existing worktrees stay where they are. Leave empty to use the G3 home folder.",
                "Default",
                "",
            )
        } else {
            (
                "Branch prefix",
                "For example, g3 or g3/ produces g3/add-search. Leave empty for no prefix.",
                "No prefix",
                "g3",
            )
        };
        let current = self.thread_preference(key, default).to_owned();
        let field = if let Some(input) = self.preferences.inputs.get(key) {
            input.clone()
        } else {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(current.clone())
                    .placeholder(placeholder)
            });
            cx.subscribe_in(
                &input,
                window,
                move |this, field, e: &InputEvent, window, cx| {
                    if matches!(e, InputEvent::Focus) && window.last_input_was_keyboard() {
                        field.update(cx, |s, cx| s.select_all(window, cx));
                    }
                    if !matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. })
                        || this.preferences.inputs.get(key) != Some(field)
                    {
                        return;
                    }
                    let value = field.read(cx).value();
                    let mut next = value.trim();
                    if key == LOCATION {
                        for quote in ['"', '\''] {
                            if let Some(inner) =
                                next.strip_prefix(quote).and_then(|s| s.strip_suffix(quote))
                            {
                                next = inner;
                                break;
                            }
                        }
                    }
                    if next != value.as_ref() {
                        field.update(cx, |s, cx| s.set_value(next.to_owned(), window, cx));
                    }
                    if this.thread_preference(key, default) != next {
                        this.apply_setting(key, next, window, cx);
                    }
                    cx.notify();
                },
            )
            .detach();
            self.preferences.inputs.insert(key, input.clone());
            input
        };
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let border = if focused {
            self.settings_accent()
        } else if self.state.options.light {
            self.edge()
        } else {
            rgb(0x2a2a2a)
        };
        let phone = self.preferences.phone;
        let height = if phone { 36. } else { 32. };
        let control = row()
            .flex_none()
            .w(px(if self.preferences.stacked {
                self.preferences.row_width
            } else {
                234.
            }))
            .h(px(height))
            .border_1()
            .border_color(border)
            .when(focused, |s| s.shadow(self.settings_field_ring()))
            .rounded(px(8.))
            .bg(if self.state.options.light {
                self.outline_fill()
            } else {
                self.scheme_color("surface", rgb(0x0f0f0f))
            })
            .child(
                Input::new(&field)
                    .aria_label(label)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .h(px(height - 2.))
                    .text_size(px(if phone { 16. } else { 14. })),
            );
        let reset = self.reset_worktree(key, cx);
        self.thread_row((key, label), detail, control, reset, window, cx)
    }

    pub(super) fn worktree_preferences(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let scoped = self.preferences.scope.is_some();
        let mut creation = Vec::new();
        if !scoped {
            creation.push(self.worktree_input(LOCATION, window, cx));
        }
        let remote = self.thread_preference(REMOTE, "true") == "true";
        creation.push(self.thread_row((REMOTE, "Start from remote"),
            "Uses the latest commit of the base branch’s tracked remote branch, even if its name differs. Otherwise uses the same-named branch on origin. Uses your local branch if that remote branch is missing.",
            self.thread_switch(REMOTE, "Start new worktrees from remote by default", remote, window, cx),
            self.reset_worktree(REMOTE, cx), window, cx));
        creation.push(self.advanced("more-worktree", "Advanced", cx));
        if self.preferences.expanded.contains("more-worktree") {
            creation.push(self.thread_row(
                (SUBMODULES, "Submodules"),
                if scoped { "How new worktrees in this project populate git submodules." } else { "How new worktrees populate git submodules. Projects and their g3.json can override it." },
                self.choice(SUBMODULES,self.thread_preference(SUBMODULES,"Recursive"), &["Recursive","Top level only","Skip"],160.,cx),
                self.reset_worktree(SUBMODULES,cx),
                window,
                cx,
            ));
        }
        let mode = self.thread_preference(NAMING, STATIC);
        let mut branches = vec![self.thread_row((NAMING, "Worktree branch naming"),
            match mode {
                SEMANTIC => "Choose how new worktree branches are named from your first message. The prefix describes the work, such as feat/add-search, fix/login-timeout, or refactor/auth.",
                _ => "Choose how new worktree branches are named from your first message.",
            },
            self.choice(NAMING, mode, &[STATIC, SEMANTIC, CUSTOM], if mode==CUSTOM{168.}else{160.}, cx),
            self.reset_worktree(NAMING,cx),window,cx)];
        if mode == STATIC {
            branches.push(self.worktree_input(PREFIX, window, cx));
        } else if mode == CUSTOM {
            branches.push(self.branch_instructions(window, cx));
        }
        vec![
            self.scope_row(false, cx),
            self.section("Creation", creation),
            self.section("Branches", branches),
            self.cleanup_section(window, cx),
        ]
    }

    fn branch_instructions(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let current = self.thread_preference(INSTRUCTIONS, "").to_owned();
        let field = if let Some(field) = &self.preferences.branch_instructions {
            field.clone()
        } else {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .default_value(current.clone())
                    .placeholder("Use julius/ followed by the issue ID and a short description.")
            });
            cx.subscribe_in(
                &input,
                window,
                |this, field, event: &InputEvent, win, cx| {
                    if this.preferences.branch_instructions.as_ref() != Some(field) {
                        return;
                    }
                    if matches!(event, InputEvent::Blur) {
                        let value = field.read(cx).value();
                        if this.thread_preference(INSTRUCTIONS, "") != value.trim() {
                            this.apply_setting(INSTRUCTIONS, value.trim(), win, cx);
                        }
                    }
                    cx.notify();
                },
            )
            .detach();
            self.preferences.branch_instructions = Some(input.clone());
            input
        };
        let label = "Branch naming instructions";
        let reset = self.reset_worktree(INSTRUCTIONS, cx);
        let heading=self.label_with_reset(label.into(),"Appended to the naming prompt. The model returns the complete branch name; no prefix or suffix is added.",reset);
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let control = div()
            .p(px(4.))
            .max_w(px(672.))
            .h(px(92.))
            .rounded(px(8.))
            .border_1()
            .border_color(if focused {
                self.settings_accent()
            } else {
                self.edge()
            })
            .bg(self.surface())
            .child(
                Textarea::new(&field)
                    .aria_label(label)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .h_full()
                    .text_size(px(14.)),
            );
        self.settings_destination(
            col()
                .px(px(16.))
                .pt(px(12.))
                .pb(px(18.))
                .gap(px(12.))
                .child(heading)
                .child(control),
            label,
        )
    }

    pub(in crate::ui) fn default_worktree_for(&self, project: Option<Id>) -> WorktreePlan {
        WorktreePlan {
            start_ref: None,
            start_remote: None,
            from_remote: self.state.options.project_setting(project, REMOTE) != Some("false"),
        }
    }

    pub(in crate::ui) fn default_worktree(&self) -> WorktreePlan {
        self.default_worktree_for(self.current().and_then(|t| t.project))
    }

    fn checkout_setting(&self, key: &str) -> Option<&str> {
        self.state
            .options
            .project_setting(self.current().and_then(|t| t.project), key)
    }

    pub(in crate::ui) fn prepare_draft_worktree(
        &mut self,
        cx: &App,
    ) -> Result<WorktreeRequest, String> {
        let mut branch = self.start_worktree(cx);
        if self.checkout_setting(NAMING) == Some(CUSTOM) {
            // The server will supply the exact generated name before checkout.
            branch = format!("g3/worktree-{}", Id::new_v4().simple());
        }
        if let Some(problem) = self.worktree_problem(&branch) {
            return Err(problem.into());
        }
        let Some(WorkspaceAction::Worktree(request)) = self.worktree_action(&branch) else {
            return Err("Choose a branch for this worktree.".into());
        };
        Ok(request)
    }

    pub(in crate::ui) fn start_worktree(&mut self, cx: &App) -> String {
        self.preferences.worktree = self.current().map(|t| Draft {
            thread: t.id,
            cwd: t.cwd.clone(),
            remote: self.draft_worktree_plan(t).map_or_else(
                || self.default_worktree_for(t.project).from_remote,
                |plan| plan.from_remote,
            ),
        });
        self.workspace(WorkspaceAction::Status);
        let mode = self.checkout_setting(NAMING).unwrap_or(STATIC);
        if mode == "Manual" {
            return String::new();
        }
        let draft = self.composer.read(cx).value();
        let prompt = self
            .messages
            .iter()
            .find(|m| Some(m.thread) == self.selected && matches!(m.role, api::Role::User))
            .map_or(draft.as_ref(), |m| m.text.as_str());
        let words = api::prompt_label(prompt)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .take(7)
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        let slug: String = words.join("-").chars().take(56).collect();
        let slug = slug.trim_end_matches('-');
        if slug.is_empty() {
            return String::new();
        }
        let prefix = if mode == SEMANTIC {
            words
                .iter()
                .find_map(|word| match word.as_str() {
                    "fix" | "bug" | "repair" | "broken" => Some("fix"),
                    "refactor" | "simplify" | "restructure" => Some("refactor"),
                    "docs" | "readme" | "document" => Some("docs"),
                    "test" | "tests" => Some("test"),
                    "optimize" | "performance" => Some("perf"),
                    _ => None,
                })
                .unwrap_or("feat")
        } else {
            self.checkout_setting(PREFIX)
                .unwrap_or("g3")
                .trim()
                .trim_end_matches('/')
        };
        if prefix.is_empty() {
            slug.to_owned()
        } else {
            format!("{prefix}/{slug}")
        }
    }

    fn worktree_branch(&self) -> &str {
        match self.status.branch.as_str() {
            "HEAD (no branch)" | "HEAD" => "",
            branch => branch,
        }
    }

    fn worktree_problem(&self, branch: &str) -> Option<&'static str> {
        if !self.preferences.worktree.as_ref().is_some_and(|d| {
            self.current()
                .is_some_and(|t| t.id == d.thread && t.cwd == d.cwd)
        }) {
            return Some("The checkout changed. Reopen New worktree.");
        }
        if self.status.branch.is_empty() {
            return Some("Open a Git checkout with an initial commit to create a worktree.");
        }
        if !WorktreeRequest::valid_directory(self.preference(LOCATION, "")) {
            return Some("Choose an absolute folder or a path under ~/ in Worktree settings.");
        }
        if branch.is_empty() {
            return Some("Enter a name for the new branch.");
        }
        if branch == self.worktree_branch() {
            return Some("Choose a name different from the current branch.");
        }
        if branch.starts_with('-')
            || branch.ends_with('.')
            || branch.contains("..")
            || branch.contains("@{")
            || branch
                .split('/')
                .any(|s| s.is_empty() || s.starts_with('.') || s.ends_with(".lock"))
            || branch
                .chars()
                .any(|c| c.is_control() || " ~^:?*[\\".contains(c))
        {
            return Some("Enter a valid Git branch name.");
        }
        None
    }

    pub(in crate::ui) fn worktree_action(&mut self, branch: &str) -> Option<WorkspaceAction> {
        if self.worktree_problem(branch).is_some() {
            return None;
        }
        let draft = self.preferences.worktree.take()?;
        if self.settings == Some("Worktrees") {
            self.settings = None;
        }
        let base = self.worktree_branch();
        Some(WorkspaceAction::Worktree(WorktreeRequest::Create {
            cwd: draft.cwd,
            branch: branch.to_owned(),
            directory: self.preference(LOCATION, "").to_owned(),
            from_remote: draft.remote,
            allow_revision: false,
            base_branch: base.to_owned(),
            start_ref: self
                .current()
                .and_then(|t| self.draft_worktree_plan(t)?.start_ref.clone()),
            start_remote: self
                .current()
                .and_then(|t| self.draft_worktree_plan(t)?.start_remote.clone()),
            submodules: match self.checkout_setting(SUBMODULES) {
                Some("Top level only") => Submodules::TopLevel,
                Some("Recursive") => Submodules::Recursive,
                None => Submodules::Inherit,
                _ => Submodules::Skip,
            },
        }))
    }

    pub(in crate::ui) fn worktree_dialog(&self, cx: &Context<Self>) -> Stateful<Div> {
        let multiple = self.has_multiple_models();
        let input = self.query.read(cx).value();
        let branch = input.trim();
        let problem = self.worktree_problem(branch);
        let base = self
            .current()
            .and_then(|t| self.multiple_models.get(&t.id)?.plan.start_ref.as_deref())
            .unwrap_or_else(|| self.worktree_branch());
        let remote =
            !base.is_empty() && self.preferences.worktree.as_ref().is_some_and(|d| d.remote);
        let source = if remote {
            let tracked = if self.status.upstream.is_empty() {
                format!("origin/{base}")
            } else {
                self.status.upstream.clone()
            };
            format!(
                "Use the latest commit on {tracked}, or local {base} if the remote branch is missing."
            )
        } else if base.is_empty() {
            "Start from the current local commit.".to_owned()
        } else {
            format!("Start from the latest local commit on {base}.")
        };
        let mut body = col()
            .id("create-worktree-body")
            .min_h_0()
            .overflow_y_scroll()
            .p(px(24.))
            .gap(px(10.))
            .child(title(if multiple {"Start models in worktrees"} else {"Create worktree"}).text_size(px(20.)).line_height(px(28.)))
            .child(div().text_color(self.dim()).child(if multiple {
                "Send the prompt to each selected model in a separate worktree. G3 adds a unique suffix to each branch name."
            } else {
                "This thread will move to a new branch in a separate folder. Uncommitted changes stay in the current checkout. Its thread terminals will close."
            }))
            .child(div().mt(px(4.)).font_weight(weight()).child("New branch name"))
            .child(
                row().h(px(32.)).flex_none().rounded(px(8.)).px(px(10.))
                    .border_1().border_color(self.settings_accent()).bg(self.surface())
                    .child(icon("git-branch").size(px(14.)))
                    .child(Input::new(&self.query).aria_label("New branch name").appearance(false).bordered(false).flex_1().min_w_0())
            );
        if let Some(problem) = problem {
            body = body.child(
                small()
                    .text_color(if branch.is_empty() {
                        self.dim()
                    } else {
                        rgb(0xef6666)
                    })
                    .child(problem),
            );
        } else if let Some(draft) = &self.preferences.worktree {
            let directory = self.preference(LOCATION, "");
            let path = if !directory.is_empty() {
                PathBuf::from(directory)
            } else if self.client.remote {
                PathBuf::from("[Server G3 home]/worktrees")
            } else {
                g3_server::data_dir().unwrap_or_default().join("worktrees")
            };
            let destination = if multiple {
                path
            } else {
                path.join(WorktreeRequest::folder(&draft.cwd, branch))
            };
            body = body.child(
                row()
                    .gap(px(7.))
                    .child(icon("folder").size(px(14.)).flex_none())
                    .child(
                        small()
                            .min_w_0()
                            .text_color(self.dim())
                            .child(destination.display().to_string()),
                    ),
            );
        }
        if !base.is_empty() {
            body = body.child(
                self.settings_control("create-worktree-remote", cx, |this, _, _| {
                    if let Some(draft) = &mut this.preferences.worktree {
                        draft.remote = !draft.remote;
                    }
                })
                .aria_label("Start worktree from remote")
                .child(icon("refresh-cw").size(px(13.)))
                .child("Start from remote")
                .child(spacer())
                .child(self.toggle_track(remote)),
            );
        }
        col()
            .id("create-worktree-dialog")
            .relative()
            .w(px(576.))
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            .rounded(px(16.))
            .border_1()
            .border_color(self.edge())
            .bg(self.bg())
            .shadow_xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(body.child(muted_label(source)))
            .child(
                self.tool("x", Act::Dismiss, cx)
                    .absolute()
                    .top(px(10.))
                    .right(px(10.)),
            )
            .child(
                row()
                    .flex_none()
                    .border_t_1()
                    .border_color(self.edge())
                    .h(px(61.))
                    .px(px(24.))
                    .gap(px(8.))
                    .bg(self.surface())
                    .child(
                        self.button("worktree-settings", Act::Settings("Worktrees"), cx)
                            .text_color(self.dim())
                            .child(icon("settings").size(px(14.)))
                            .child("Worktree settings"),
                    )
                    .child(spacer())
                    .child(
                        self.border_button("cancel-worktree", Act::Dismiss, cx)
                            .child("Cancel"),
                    )
                    .child(
                        self.primary("create-worktree", Act::Submit, cx)
                            .when(problem.is_some(), |s| s.opacity(0.5).cursor_default())
                            .child(if multiple {
                                "Send to models"
                            } else {
                                "Create worktree"
                            }),
                    ),
            )
    }
}

impl Workspace {
    pub(in crate::ui) fn previous_worktree(&self) -> Option<PathBuf> {
        if self.has_multiple_models() {
            return None;
        }
        let current = self.current().filter(|t| t.unsent)?;
        let root = self
            .state
            .projects
            .iter()
            .find(|p| Some(p.id) == current.project)?;
        self.state
            .threads
            .iter()
            .filter(|t| {
                t.project == current.project
                    && !t.unsent
                    && !t.side_chat
                    && t.section != Section::Archived
                    && t.cwd != root.path
                    && t.cwd != current.cwd
            })
            .max_by_key(|t| t.updated)
            .map(|t| t.cwd.clone())
    }

    pub(in crate::ui) fn workspace_menu(&self, thread: &api::Thread) -> Menu {
        if thread.planned_worktree.is_some() || thread.unsent {
            Menu::DraftWorkspace
        } else {
            Menu::Git
        }
    }
}
