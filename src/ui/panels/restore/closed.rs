//! Reopen across threads, keeping the stack local to this server connection.
//! Store identities and read-only diff choices. No buffers, browser URLs
//! or terminal sessions are restored from disk.
use super::*;

pub(super) const CLOSED_LIMIT: usize = 20;

#[derive(Serialize, Deserialize)]
pub(super) struct ClosedView {
    pub(super) owner: Id,
    cwd: PathBuf,
    pub(super) tab: ClosedTab,
}

#[derive(Serialize, Deserialize)]
pub(in crate::ui::panels) enum ClosedTab {
    File(PathBuf),
    Folder(PathBuf, PathBuf),
    Diff {
        source: Review,
        base: Option<String>,
        repository: Option<PathBuf>,
    },
    Tab(Tab),
    #[serde(skip)]
    Browser(browser::Bookmark),
}

impl ClosedTab {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::File(path) => relative_file(path),
            Self::Folder(path, trail) => valid_folder(path, trail),
            Self::Diff {
                source: Review::File(path, _),
                ..
            } => relative_file(path),
            Self::Tab(Tab::Launcher | Tab::Diff | Tab::Document) => false,
            _ => true,
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File(a), Self::File(b)) => a == b,
            (Self::Folder(a, _), Self::Folder(b, _)) => a == b,
            (Self::Diff { .. }, Self::Diff { .. }) => true,
            (Self::Tab(a), Self::Tab(b)) => a == b,
            _ => false,
        }
    }

    fn already_open(
        &self,
        tabs: &[Panel],
        files: &[PathBuf],
        folders: &BTreeMap<PathBuf, PathBuf>,
    ) -> bool {
        match self {
            Self::File(p) => files.contains(p),
            Self::Folder(p, _) => folders.contains_key(p),
            Self::Tab(tab) => tabs.contains(&tab.panel()),
            Self::Diff { .. } => tabs.contains(&Panel::Diff),
            Self::Browser(_) => false,
        }
    }
}

impl Navigation {
    // Keep focus for the same folder or Diff only while its entry can
    // still be reopened. Handles stay in the current thread's PanelState.
    pub(in crate::ui::panels) fn remembers_surface(
        &self,
        owner: Id,
        key: &surfaces::TabKey,
    ) -> bool {
        self.closed.iter().any(|entry| {
            entry.owner == owner
                && match (&entry.tab, key) {
                    (ClosedTab::Folder(folder, _), (Panel::Files, path)) => {
                        path.as_deref().unwrap_or(Path::new("")) == folder
                    }
                    (ClosedTab::Diff { .. }, (Panel::Diff, None)) => true,
                    _ => false,
                }
        })
    }

    pub(super) fn persist_closed(&self) {
        let write = || -> anyhow::Result<()> {
            std::fs::create_dir_all(&self.directory)?;
            let tmp = tempfile::NamedTempFile::new_in(&self.directory)?;
            let entries: Vec<_> = self
                .closed
                .iter()
                .filter(|v| !matches!(v.tab, ClosedTab::Browser(_)))
                .collect();
            serde_json::to_writer(tmp.as_file(), &entries)?;
            tmp.persist(self.directory.join("recently-closed.json"))?;
            Ok(())
        };
        if let Err(error) = write() {
            eprintln!("Cannot save recently closed tabs. {error}");
        }
    }
}

impl Workspace {
    pub(in crate::ui::panels) fn remember_surface(&mut self, panel: Panel) {
        let view = match panel {
            Panel::Diff => ClosedTab::Diff {
                source: self.current_review(),
                base: self.panel_state.diff.remembered_base.clone(),
                repository: self.review_repository.clone(),
            },
            Panel::Device => ClosedTab::Tab(Tab::Device),
            Panel::Side(id) => ClosedTab::Tab(Tab::Side(id)),
            Panel::LinkedThread(machine, thread) => {
                ClosedTab::Tab(Tab::LinkedThread(machine, thread))
            }
            Panel::Linked | Panel::Agents | Panel::Files | Panel::Changes => {
                ClosedTab::Tab(Tab::saved(panel).unwrap())
            }
            _ => return,
        };
        self.remember_tab(view);
    }

    pub(in crate::ui::panels) fn remember_tab(&mut self, tab: ClosedTab) {
        let Some((owner, cwd)) = self.panel_state.owner.clone() else {
            return;
        };
        if !tab.valid() || self.selected != Some(owner) {
            return;
        }
        let nav = &mut self.panel_state.navigation;
        nav.closed
            .retain(|entry| entry.owner != owner || !entry.tab.same(&tab));
        nav.closed.push(ClosedView { owner, cwd, tab });
        if nav.closed.len() > CLOSED_LIMIT {
            nav.closed.remove(0);
        }
        nav.persist_closed();
    }

    fn closed_already_open(&self, entry: &ClosedView) -> bool {
        let state = &self.panel_state;
        if self.selected == Some(entry.owner) {
            return self.panel.is_some()
                && state
                    .owner
                    .as_ref()
                    .is_some_and(|(id, cwd)| *id == entry.owner && *cwd == entry.cwd)
                && entry
                    .tab
                    .already_open(&state.tabs, &state.files.tabs, &state.files.folders);
        }
        // Avoid switching the user's conversation to inspect its tabs.
        let Some(layout) = std::fs::read(state.navigation.path(entry.owner))
            .ok()
            .and_then(|data| serde_json::from_slice::<Layout>(&data).ok())
        else {
            return false;
        };
        layout.visible
            && layout.cwd == entry.cwd
            && entry.tab.already_open(
                &layout.tabs.into_iter().map(Tab::panel).collect::<Vec<_>>(),
                &layout.paths,
                &layout.folders,
            )
    }

    pub(in crate::ui::panels) fn next_closed_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ClosedTab> {
        if self.panel_state.navigation.closed.is_empty() {
            return None;
        }
        let mut result = None;
        while let Some(view) = self.panel_state.navigation.closed.pop() {
            if !self
                .state
                .threads
                .iter()
                .any(|t| t.id == view.owner && t.cwd == view.cwd && t.section != Section::Archived)
                || matches!(view.tab, ClosedTab::Tab(Tab::Side(id)) if !self.state.threads.iter().any(|t| t.id == id && t.side_chat && t.parent == Some(view.owner)))
                || self.closed_already_open(&view)
            {
                continue;
            }
            if self.selected != Some(view.owner) {
                self.select(view.owner, true, window, cx);
                if self.selected != Some(view.owner) {
                    self.panel_state.navigation.closed.push(view);
                    break;
                }
            }
            self.panel_state.set_owner((view.owner, view.cwd));
            result = Some(view.tab);
            break;
        }
        self.panel_state.navigation.persist_closed();
        result
    }

    pub(in crate::ui::panels) fn restore_closed_diff(
        &mut self,
        source: Review,
        base: Option<String>,
        repository: Option<PathBuf>,
    ) {
        self.review_repository = repository.filter(|path| self.review_roots().contains(path));
        self.panel_state.diff.remembered_base = base;
        self.panel_state.navigation.loaded(Panel::Diff);
        self.follow_turn = matches!(source, Review::Changes) && self.review_repository.is_none();
        self.pending_patch = None;
        self.shown_turn = None;
        if !self.follow_turn {
            self.panel_state.navigation.review = Some(source);
        }
    }
}
