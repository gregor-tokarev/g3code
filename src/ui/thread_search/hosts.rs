//! The sidebar honors the device's environment filter. Cmd+K searches all
//! connected workspaces, even those filtered out of the sidebar.
//! The originating sidebar or palette owns a batch. A serial belongs to one
//! connection only, so both halves of the key must match before using a reply.
use super::*;

#[derive(Default)]
pub(in crate::ui) struct Matches {
    pub pending: HashMap<EntityId, u64>,
    pub hits: Vec<Hit>,
    pub failed: bool,
}

pub(in crate::ui) struct Hit {
    pub host: EntityId,
    pub message: MessageMatch,
    rank: ranking::MessageRank,
}

pub(super) struct Destination {
    owner: WeakEntity<Workspace>,
    palette: bool,
}

impl Matches {
    fn accept(
        &mut self,
        host: EntityId,
        serial: u64,
        hits: Option<Vec<Hit>>,
        locked: bool,
    ) -> bool {
        if self.pending.get(&host) != Some(&serial) {
            return false;
        }
        self.pending.remove(&host);
        if let Some(mut hits) = hits {
            self.hits.append(&mut hits);
            // Once navigation has begun, a slow response must not move rows
            // away from the keyboard or pointer.
            if !locked {
                self.hits.sort_by_key(|h| std::cmp::Reverse(h.rank));
            }
        } else {
            self.failed = true;
        }
        true
    }
}

impl Workspace {
    pub(in crate::ui) fn search_hosts<'a>(&'a self, cx: &'a App) -> Vec<&'a Self> {
        std::iter::once(self)
            .chain(self.other_hosts(cx).into_iter().map(|(_, owner)| owner))
            .filter(|owner| !owner.client.chooser && !owner.disconnected)
            .collect()
    }

    pub(in crate::ui) fn start_message_search(
        &mut self,
        query: String,
        palette: bool,
        cx: &mut Context<Self>,
    ) -> Matches {
        let mut result = Matches::default();
        if !self.is_foreground(cx) {
            return result;
        }
        let origin = cx.weak_entity();
        let mut send =
            |owner: &mut Workspace| match owner.client.send(Request::SearchMessages(query.clone()))
            {
                Ok(serial) => {
                    result.pending.insert(owner.host_id, serial);
                    owner.thread_search.routes.insert(
                        serial,
                        Destination {
                            owner: origin.clone(),
                            palette,
                        },
                    );
                }
                Err(_) => result.failed = true,
            };
        if !self.client.chooser && !self.disconnected && (palette || self.sidebar_visible()) {
            send(self);
        }
        let peers = self
            .other_hosts(cx)
            .into_iter()
            .filter(|(_, owner)| palette || owner.sidebar_visible())
            .filter_map(|(id, _)| self.other_host(id, cx))
            .collect::<Vec<_>>();
        for peer in peers {
            peer.update(cx, |owner, _| send(owner));
        }
        result
    }

    pub(in crate::ui) fn receive_message_search(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(event, api::Event::Disconnected(_)) {
            for (serial, destination) in std::mem::take(&mut self.thread_search.routes) {
                self.deliver_matches(serial, destination, None, cx);
            }
            return false;
        }
        let Some(serial) = serial else { return false };
        let Some(destination) = self.thread_search.routes.remove(&serial) else {
            return matches!(event, api::Event::MessageMatches(..));
        };
        let hits = if let api::Event::MessageMatches(query, matches) = event {
            let threads = self
                .state
                .threads
                .iter()
                .map(|t| (t.id, t))
                .collect::<HashMap<_, _>>();
            let now = now();
            let palette = destination.palette.then_some(query.as_str());
            Some(
                matches
                    .iter()
                    .filter_map(|m| {
                        let thread = threads.get(&m.thread)?;
                        let rank = self
                            .thread_search
                            .usage
                            .message_rank(m, thread, now, palette);
                        Some(Hit {
                            host: self.host_id,
                            message: m.clone(),
                            rank,
                        })
                    })
                    .collect(),
            )
        } else {
            None
        };
        self.deliver_matches(serial, destination, hits, cx);
        true
    }

    fn deliver_matches(
        &mut self,
        serial: u64,
        destination: Destination,
        hits: Option<Vec<Hit>>,
        cx: &mut Context<Self>,
    ) {
        let host = self.host_id;
        let deliver = |owner: &mut Workspace, cx: &mut Context<Workspace>| {
            let accepted = if destination.palette {
                owner
                    .palette_search
                    .matches
                    .accept(host, serial, hits, owner.menu_navigated)
            } else {
                owner.thread_search.matches.accept(
                    host,
                    serial,
                    hits,
                    owner.thread_search.selected.is_some(),
                )
            };
            if accepted {
                cx.notify();
            }
        };
        if destination.owner.entity_id() == host {
            deliver(self, cx);
        } else if let Some(owner) = destination.owner.upgrade() {
            owner.update(cx, deliver);
        }
    }
}
