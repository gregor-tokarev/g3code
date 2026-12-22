//! Fetch counts only for selected, connected environments. A new permission,
//! connection or refresh invalidates the previous response, even mid-request.
use super::*;
use std::collections::BTreeMap;

pub(super) struct Reading {
    sources: BTreeMap<String, Id>,
    request: Id,
    view: WeakEntity<Workspace>,
    result: Option<UsageHistory>,
}

impl Reading {
    pub(super) fn pending(&self) -> bool {
        self.result.is_none()
    }
}

impl UsageView {
    pub(in crate::ui::settings) fn clear_history(&mut self) {
        self.history.clear();
    }

    pub(in crate::ui::settings) fn local_history(&self, host: &Workspace) -> Option<&UsageHistory> {
        self.history
            .get(&host.state.environment_id)
            .filter(|r| r.sources == host.state.active_history_sources())
            .and_then(|r| r.result.as_ref())
    }
}

impl Workspace {
    pub(super) fn sync_history(&mut self, cx: &mut Context<Self>) {
        let mut selected = HashSet::new();
        let mut requests = Vec::new();
        for host in self.report_hosts(cx) {
            let id = host.state.environment_id;
            let sources = host.state.active_history_sources();
            if sources.is_empty() {
                continue;
            }
            let Some(view) = (if host.host_id == self.host_id {
                Some(cx.weak_entity())
            } else {
                self.other_host(host.host_id, cx).map(|v| v.downgrade())
            }) else {
                continue;
            };
            selected.insert(id);
            let previous = self
                .preferences
                .usage
                .history
                .get(&id)
                .filter(|r| r.sources == sources && r.view == view);
            if previous.is_none() && self.preferences.usage.metric != Metric::Limits {
                requests.push((id, view, sources));
            }
        }
        self.preferences
            .usage
            .history
            .retain(|id, _| selected.contains(id));
        for (id, view, sources) in requests {
            let request = Id::new_v4();
            self.preferences.usage.history.insert(
                id,
                Reading {
                    request,
                    sources: sources.clone(),
                    view: view.clone(),
                    result: None,
                },
            );
            cx.spawn(async move |owner,cx| {
                let result=Self::call_host(&view,cx, |host| {
                    anyhow::ensure!(host.connected_host() && host.state.environment_id==id
                        && host.has_scope(Scope::Read) && host.has_scope(Scope::Diagnostics)
                        && host.state.active_history_sources()==sources, "Session access changed.");
                    Ok(Request::ReadUsageHistory)
                }).await;
                let _=owner.update(cx,|this,cx| {
                    let Some(entry)=this.preferences.usage.history.get_mut(&id)
                        .filter(|r|r.request==request) else {return;};
                    entry.result=Some(match result {
                        Ok(api::Event::UsageHistory(data)) => data,
                        _ => UsageHistory {
                            notices:vec!["Couldn’t refresh local session counts. Refresh usage to try again.".into()],
                            ..Default::default()
                        }
                    });
                    cx.notify();
                });
            }).detach();
        }
    }

    pub(in crate::ui::settings) fn history_notices(&self, cx: &App) -> Vec<Div> {
        let u = &self.preferences.usage;
        let mut notices = Vec::new();
        for host in self.report_hosts(cx) {
            if !u.history.contains_key(&host.state.environment_id) {
                continue;
            }
            let name = host.desktop_host_name(cx);
            let mut notice = |message: &str| {
                notices.push(
                    muted_label(broadcast::label(format!("{name} · {message}"), cx))
                        .whitespace_normal(),
                );
            };
            if let Some(data) = u.local_history(host) {
                for msg in &data.notices {
                    notice(msg);
                }
            } else {
                notice("Reading local session counts…");
            }
        }
        notices
    }
}
