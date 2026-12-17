use super::*;
use std::collections::VecDeque;

// As in DiffPanel, changing the base or whitespace setting refreshes a
// section. Switching from Changes to Uncommitted opens a different one.
#[derive(PartialEq)]
enum Section {
    Changes,
    Uncommitted,
    Commit(String),
    Turn(Id),
    File(PathBuf, bool),
}

#[derive(PartialEq)]
pub(super) struct Scope(Id, PathBuf, Section);

impl Scope {
    pub(super) fn new(thread: Id, root: &Path, source: Option<&WorkspaceAction>) -> Self {
        let section = match source {
            Some(WorkspaceAction::ShowCommit(hash)) => Section::Commit(hash.clone()),
            Some(WorkspaceAction::TurnDiff(turn, _)) => Section::Turn(*turn),
            Some(WorkspaceAction::Uncommitted(_)) => Section::Uncommitted,
            Some(WorkspaceAction::Review { path, staged, .. }) => {
                Section::File(path.clone(), *staged)
            }
            _ => Section::Changes,
        };
        Self(thread, root.to_owned(), section)
    }
}

#[derive(Default)]
pub(super) struct Session {
    active: Option<Scope>,
    // Remember just paths that differ from the initial setting, never
    // previous patch text, entities or complete file snapshots.
    recent: VecDeque<(Scope, bool, HashSet<SharedString>)>,
    default_collapsed: bool,
}

impl Session {
    pub(super) fn showing(&self, scope: &Option<Scope>, collapsed: bool) -> bool {
        self.active == *scope && self.default_collapsed == collapsed
    }

    pub(super) fn switch(
        &mut self,
        scope: Option<Scope>,
        collapsed: bool,
        previous: Option<&DiffState>,
        filter: &filter::FileFilter,
    ) -> HashSet<SharedString> {
        if let (Some(old), Some(state)) = (self.active.take(), previous) {
            let exceptions = filter.exceptions(state, self.default_collapsed);
            if !exceptions.is_empty() {
                self.recent
                    .push_front((old, self.default_collapsed, exceptions));
                self.recent.truncate(32);
            }
        }
        self.active = scope;
        self.default_collapsed = collapsed;
        self.recent
            .iter()
            .position(|(key, ..)| Some(key) == self.active.as_ref())
            .and_then(|i| self.recent.remove(i))
            .filter(|(_, default, _)| *default == collapsed)
            .map(|(_, _, paths)| paths)
            .unwrap_or_default()
    }
}
