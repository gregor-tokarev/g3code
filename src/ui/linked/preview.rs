use super::*;
use kit::component::diff::{Diff, DiffFile, DiffMode, DiffState};
use kit::component::{text::TextView, tooltip::Tooltip};
use serde_json::Value;
mod actions;
mod code;
mod detail;

enum Popup {
    Threads,
    Checkout,
    Actions,
    Filter,
    Commits,
    Confirm(PullAction),
    Edit {
        labels: bool,
        input: Entity<InputState>,
    },
}

#[derive(Default)]
struct Controls {
    popup: Option<Popup>,
    description_hidden: bool,
    comments_hidden: bool,
    oldest: bool,
    filter: Option<&'static str>,
    viewed: HashSet<String>,
    tree: bool,
    commit: Option<String>,
    mutation: Option<u64>,
}

pub(in crate::ui) struct PullPreview {
    pub(in crate::ui) url: String,
    pub(super) serial: Option<u64>,
    pub(in crate::ui) data: Option<Value>,
    pub(in crate::ui) error: Option<String>,
    pub(in crate::ui) tab: &'static str,
    controls: Controls,
    checks: bool,
    diff_pending: Option<u64>,
    diff: Option<Entity<DiffState>>,
    diff_error: Option<String>,
    guide: Option<String>,
    guide_error: Option<String>,
    writing: Option<Id>,
}

fn field(value: &Value, field: &str) -> String {
    value[field].as_str().unwrap_or_default().to_owned()
}

fn items<'a>(data: &'a Value, key: &str) -> &'a [Value] {
    data[key].as_array().map_or(&[], Vec::as_slice)
}

impl Workspace {
    pub(in crate::ui) fn open_pr_link(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mods = window.modifiers();
        if self.selected.is_none()
            || self.inbox.is_some()
            || mods.control
            || mods.alt
            || mods.platform
            || mods.shift
            || !self.pref_on("pull-request-links", true)
            || LinkedPull::reference(url, None).is_err()
        {
            return false;
        }
        self.fetch_pull(url, false);
        if self.panel != Some(Panel::PullRequest) {
            self.open_panel(Panel::PullRequest);
        }
        cx.notify();
        true
    }

    fn preview_mut(&mut self, inbox: bool) -> Option<&mut PullPreview> {
        if inbox {
            self.inbox.as_mut()?.preview.as_mut()
        } else {
            self.pull_preview.as_mut()
        }
    }

    pub(in crate::ui) fn fetch_pull(&mut self, url: &str, inbox: bool) {
        let Ok((repo, number)) = LinkedPull::reference(url, None) else {
            return;
        };
        let url = format!("https://github.com/{repo}/pull/{number}");
        let result = self.client.send(Request::PullDetail(url.clone()));
        let mut preview = PullPreview {
            url,
            serial: result.as_ref().ok().copied(),
            data: None,
            error: result.err().map(|e| e.to_string()),
            tab: "Summary",
            controls: Controls::default(),
            checks: false,
            diff_pending: None,
            diff: None,
            diff_error: None,
            guide: None,
            guide_error: None,
            writing: None,
        };
        let slot = if inbox {
            let Some(page) = self.inbox.as_mut() else {
                return;
            };
            &mut page.preview
        } else {
            &mut self.pull_preview
        };
        if let Some(previous) = slot
            .take()
            .filter(|old| old.url.eq_ignore_ascii_case(&preview.url))
        {
            preview.data = previous.data;
            preview.tab = previous.tab;
            preview.checks = previous.checks;
            preview.controls = previous.controls;
            preview.controls.popup = None;
            preview.guide = previous.guide;
            preview.writing = previous.writing;
        }
        let code = preview.tab == "Code";
        *slot = Some(preview);
        if code {
            self.load_pull_diff(inbox);
        }
    }

    // Avoid downloading or parsing a potentially large diff until Code opens.
    fn load_pull_diff(&mut self, inbox: bool) {
        let Some(preview) = self.preview_mut(inbox) else {
            return;
        };
        if preview.diff.is_some() || preview.diff_pending.is_some() {
            return;
        }
        let url = match &preview.controls.commit {
            Some(sha) => format!("{}/commits/{}", preview.url, sha),
            None => preview.url.clone(),
        };
        let result = self.client.send(Request::PullDiff(url));
        if let Some(p) = self.preview_mut(inbox) {
            p.diff_pending = result.as_ref().ok().copied();
            p.diff_error = result.err().map(|e| e.to_string());
        }
    }

    pub(in crate::ui) fn preview_response(
        &mut self,
        serial: u64,
        event: &api::Event,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(branch) = &mut self.branch_pull
            && branch.serial == Some(serial)
        {
            branch.serial = None;
            if let api::Event::Workspace(id, WorkspaceResult::BranchPull(pull)) = event
                && branch.thread == *id
            {
                branch.pull = pull
                    .as_ref()
                    .filter(|p| {
                        p.head_ref_name == branch.branch
                            && LinkedPull::reference(&p.url, None)
                                .is_ok_and(|(repo, _)| repo.eq_ignore_ascii_case(&branch.repo))
                    })
                    .cloned();
            }
            return true;
        }
        if self.pull_mutation_response(serial, event, cx) {
            return true;
        }
        let split = self.preference("diff-layout", "Stacked") == "Side by side";
        let collapsed = self.preference("diff-state", "Collapsed") == "Collapsed";
        let open = self
            .pull_preview
            .iter_mut()
            .chain(self.inbox.as_mut().and_then(|p| p.preview.as_mut()));
        for preview in open {
            if preview.diff_pending == Some(serial) {
                preview.diff_pending = None;
                match event {
                    api::Event::PullDiff(text) => match DiffFile::parse(text) {
                        Ok(files) if !files.is_empty() => {
                            let diff = cx.new(|cx| {
                                let highlighter = panels::diff_highlighter(cx);
                                let mut state = DiffState::new(files, cx)
                                    .with_syntax_highlighter(highlighter)
                                    .with_mode(if split {
                                        DiffMode::Split
                                    } else {
                                        DiffMode::Unified
                                    })
                                    .with_context_lines(Some(3));
                                state.set_all_files_collapsed(collapsed, cx);
                                state
                            });
                            preview.diff = Some(diff);
                        }
                        _ => {
                            preview.diff_error = Some(
                                "No patch available. Open on GitHub to inspect these files.".into(),
                            )
                        }
                    },
                    api::Event::Error(error) => preview.diff_error = Some(error.clone()),
                    _ => return false,
                }
                return true;
            }
            if preview.serial == Some(serial) {
                preview.serial = None;
                match event {
                    api::Event::PullDetail(data) => {
                        if !field(data, "url").eq_ignore_ascii_case(&preview.url) {
                            return true;
                        }
                        if preview
                            .data
                            .as_ref()
                            .is_some_and(|old| old["headRefOid"] != data["headRefOid"])
                        {
                            preview.controls.viewed.clear();
                            preview.guide = None;
                        }
                        preview.data = Some(data.clone());
                        if let Ok(pull) = LinkedPull::from_github(data) {
                            if let Some(branch) = &mut self.branch_pull
                                && branch
                                    .pull
                                    .as_ref()
                                    .is_some_and(|p| p.url.eq_ignore_ascii_case(&pull.url))
                            {
                                branch.pull = Some(pull.clone());
                            }
                            for t in &mut self.state.threads {
                                if let Some(link) = t
                                    .linked_pulls
                                    .iter_mut()
                                    .find(|p| p.url.eq_ignore_ascii_case(&pull.url))
                                {
                                    let key = link.key;
                                    *link = pull.clone();
                                    link.key = key;
                                }
                            }
                        }
                        self.load_linked_avatars(cx);
                    }
                    api::Event::Error(error) => preview.error = Some(error.clone()),
                    _ => return false,
                }
                return true;
            }
        }
        matches!(event, api::Event::PullDetail(_) | api::Event::PullDiff(_))
    }

    pub(in crate::ui) fn pull_title(&self) -> String {
        self.pull_preview
            .as_ref()
            .and_then(|p| LinkedPull::reference(&p.url, None).ok())
            .map(|(_, id)| format!("#{id}"))
            .unwrap_or_else(|| "Pull request".into())
    }

    pub(in crate::ui) fn pull_panel(&self, cx: &Context<Self>) -> Div {
        self.pull_preview
            .as_ref()
            .map_or_else(col, |p| self.pull_detail_view(p, false, cx))
    }
    pub(in crate::ui) fn restore_pull(&mut self, url: &str, tab: &str) {
        self.fetch_pull(url, false);
        if let Some(preview) = self.pull_preview.as_mut() {
            preview.tab = match tab {
                "Timeline" => "Timeline",
                "Code" => "Code",
                "Guide" => "Guide",
                _ => "Summary",
            };
            if tab == "Code" {
                self.load_pull_diff(false);
            }
        }
    }

    pub(in crate::ui) fn displayed_pull_number(&self) -> Option<u64> {
        self.inbox
            .as_ref()
            .and_then(|page| page.preview.as_ref())
            .or_else(|| {
                self.pull_preview
                    .as_ref()
                    .filter(|_| self.panel == Some(Panel::PullRequest))
            })
            .and_then(|p| LinkedPull::reference(&p.url, None).ok().map(|(_, n)| n))
            .or_else(|| self.current_pull().map(|p| p.number))
    }

    pub(in crate::ui) fn pull_indicator(&self) -> (&'static str, Rgba) {
        self.pull_preview
            .as_ref()
            .and_then(|p| p.data.as_ref())
            .map(|v| self.pr_status(v))
            .unwrap_or((PULL_REQUEST_ICON, self.dim()))
    }

    fn preview(&self, inbox: bool) -> Option<&PullPreview> {
        if inbox {
            self.inbox.as_ref()?.preview.as_ref()
        } else {
            self.pull_preview.as_ref()
        }
    }

    fn write_review_guide(&mut self, inbox: bool, cx: &mut Context<Self>) {
        let writer = self.text_writer("source.guide-model");
        let Some(preview) = self.preview_mut(inbox) else {
            return;
        };
        if preview.writing.is_some() {
            return;
        }
        let Some(data) = &preview.data else {
            return;
        };
        let writer = match writer {
            Ok(writer) => writer,
            Err(error) => {
                preview.guide_error = Some(error.to_string());
                return;
            }
        };
        let generation = Id::new_v4();
        preview.writing = Some(generation);
        preview.guide_error = None;
        let task = tokio::spawn(writer.review(
            preview.url.clone(),
            field(data, "title"),
            field(data, "body"),
        ));
        cx.spawn(async move |weak, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|s| s);
            let _ = weak.update(cx, move |this, cx| {
                if let Some(current) = this
                    .preview_mut(inbox)
                    .filter(|p| p.writing == Some(generation))
                {
                    current.writing = None;
                    match result {
                        Ok(markdown) => {
                            current.guide = Some(markdown);
                            this.toast = Some("Review guide ready.".into());
                        }
                        Err(error) => current.guide_error = Some(error.to_string()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn review_guide(&self, preview: &PullPreview, inbox: bool, cx: &Context<Self>) -> Div {
        let busy = preview.writing.is_some();
        let failed = preview.guide_error.is_some();
        let mut content = col().w_full().items_center().gap(px(8.)).py(px(40.));
        if let Some(guide) = &preview.guide {
            content =
                content.child(TextView::markdown("review-guide", guide.clone()).selectable(true));
        } else {
            content=content.child(div().font_weight(weight()).child(if busy{"Writing a review guide"}else if failed{"Could not write a review guide"}else{"No review guide yet"}))
                .child(small().text_center().max_w(px(448.)).text_color(self.dim())
                    .child(if busy{"An agent is reading the change."}else if failed{"Check the review guide model in Settings → Source control & issues."}else{"A guide walks through the code in reading order and points out decisions that need review."}));
        }
        if !self.client.remote {
            content = content.child(
                row()
                    .id("write-guide")
                    .gap(px(6.))
                    .h(px(28.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(self.edge())
                    .px(px(10.))
                    .bg(self.surface())
                    .cursor_pointer()
                    .child(icon(if busy { "loader" } else { "scroll-text" }).size(px(14.)))
                    .child(if busy {
                        "Reading the change..."
                    } else if failed {
                        "Try again"
                    } else if preview.guide.is_some() {
                        "Rewrite guide"
                    } else {
                        "Write guide"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.write_review_guide(inbox, cx);
                        cx.notify();
                    })),
            );
        }
        if let Some(error) = &preview.guide_error {
            content = content.child(small().text_color(rgb(0xff5656)).child(error.clone()));
        }
        content
    }
}
