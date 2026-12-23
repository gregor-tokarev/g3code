use super::*;

pub(super) struct FolderDrag {
    pub(super) title: String,
    pub(super) target: Option<Folder>,
    source: Option<Folder>,
    destinations: Vec<Folder>,
}

impl FolderDrag {
    pub(super) fn capture(ws: &Workspace, row: Row, cx: &App) -> Option<Self> {
        let others = ws.other_hosts(cx);
        let cards = ws.sidebar_cards(others.iter().copied());
        let folders = ws.project_folders(&ws.shelves(&cards).active, &others);
        let (source, title, destinations) = match row {
            Row::Folder(key) if ws.project_order() == "Manual" => {
                let source = folders.iter().find(|f| f.key == key)?;
                let section = |f: &super::super::folders::ProjectFolder<'_>| {
                    (f.pinned, f.owner.project_archived(f.key.id()))
                };
                let targets = folders
                    .iter()
                    .filter(|f| section(f) == section(source))
                    .map(|f| f.key)
                    .collect();
                (
                    Some(key),
                    source.owner.group_label(key.id()).to_owned(),
                    targets,
                )
            }
            Row::Thread(_) | Row::Host(..) => {
                let (owner, thread) = ws.drag_source(row, cx)?;
                let scope = owner.scope_key(thread.project.unwrap_or_default());
                let allowed = owner
                    .scope_project_ids()
                    .into_iter()
                    .map(|id| owner.scope_key(id))
                    .collect::<HashSet<_>>();
                let targets = folders
                    .iter()
                    .filter(|f| {
                        !thread.has_live_provider()
                            && allowed.contains(&f.key.scope)
                            && f.key.scope != scope
                            && !f.owner.project_archived(f.key.id())
                            && (f.key.project.is_some()
                                || owner.state.scratch_workspace_root.is_some())
                    })
                    .map(|f| f.key)
                    .collect();
                (None, thread.title.clone(), targets)
            }
            _ => return None,
        };
        Some(Self {
            title,
            source,
            destinations,
            target: None,
        })
    }

    pub(super) fn update(&mut self, positions: &[(Row, Bounds<Pixels>)], y: Pixels) {
        self.target = positions.iter().find_map(|&(row, bounds)| match row {
            Row::Folder(key)
                if Some(key) != self.source
                    && y >= bounds.top()
                    && y <= bounds.bottom()
                    && self.destinations.contains(&key) =>
            {
                Some(key)
            }
            _ => None,
        });
    }

    pub(super) fn finish(
        self,
        ws: &mut Workspace,
        row: Row,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let Some(target) = self.target else {
            return;
        };
        if !ws.state.options.group_by_project {
            return;
        }
        if let Some(source) = self.source {
            let Some(current) = Self::capture(ws, Row::Folder(source), cx) else {
                return;
            };
            if !current.destinations.contains(&target) {
                return;
            }
            let ids = current
                .destinations
                .iter()
                .map(|f| f.scope)
                .collect::<Vec<_>>();
            if let Err(e) = ws
                .device_sidebar
                .move_folder(&ids, source.scope, target.scope)
            {
                ws.toast = Some(format!("Could not save project order. {e}"));
            }
            cx.notify();
        } else {
            let Some(key) = row.thread_key() else {
                return;
            };
            let Some((owner, _)) = ws.drag_source(row, cx) else {
                return;
            };
            let Some(id) = owner
                .scope_project_ids()
                .into_iter()
                .find(|id| owner.scope_key(*id) == target.scope)
            else {
                return;
            };
            ws.move_into_folder(key, id, window, cx);
        }
    }
}
