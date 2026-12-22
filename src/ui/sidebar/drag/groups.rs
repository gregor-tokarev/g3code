//! Positions are captured before a drag. Empty space, collapsed headings and
//! members promoted by a group pin all need to resolve to the same visible order.
use super::*;

struct Member {
    row: Row,
    placement: ThreadPlacement,
    rank: Vec<u8>,
    created: Option<i64>,
}

struct Block {
    row: Row,
    section: Section,
    group: Option<ThreadGroup>,
    members: Vec<Member>,
    order: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Slot {
    section: Section,
    // Between blocks, or inside the block at this index.
    index: usize,
    member: Option<usize>,
    line: Pixels,
}

pub(super) struct GroupDrag {
    pub(super) source: Row,
    blocks: Vec<Block>,
    rows: HashMap<Row, (usize, Option<usize>)>,
    slot: Option<Slot>,
}

impl GroupDrag {
    pub(super) fn capture(ws: &Workspace, source: Row, cx: &App) -> Option<Self> {
        if ws.state.options.group_by_project || !ws.writable_host() {
            return None;
        }
        let cards = ws.sidebar_cards(ws.other_hosts(cx));
        if !cards.iter().any(|card| card.group_id().is_some()) {
            return None;
        }
        let mut blocks = Vec::new();
        let mut rows = HashMap::new();
        for (_, section, working, mut shelf) in ws.shelves(&cards).sections() {
            if working || !matches!(section, Section::Active | Section::Pinned) {
                continue;
            }
            ws.sort_sidebar_section(&mut shelf, section, false);
            let mut i = 0;
            while i < shelf.len() {
                let card = shelf[i];
                let group = card.thread_group().cloned();
                let row = group
                    .as_ref()
                    .map_or(card.row(), |g| Row::Group(section, g.id));
                let start = i;
                i += 1;
                if let Some(group) = &group {
                    rows.insert(row, (blocks.len(), None));
                    while i < shelf.len() && shelf[i].group_id() == Some(group.id) {
                        i += 1;
                    }
                }
                let members = &shelf[start..i];
                let anchor = if section == Section::Pinned {
                    members
                        .iter()
                        .filter(|m| m.thread.section == section)
                        .min_by_key(|m| m.thread.sidebar_order(section))
                } else {
                    members
                        .iter()
                        .min_by_key(|m| (m.thread.created_at_ms, m.thread.id))
                }?;
                let order = anchor.thread.sidebar_order(section);
                let members = members
                    .iter()
                    .enumerate()
                    .map(|(index, card)| {
                        let t = card.thread;
                        rows.insert(card.row(), (blocks.len(), Some(index)));
                        Member {
                            row: card.row(),
                            rank: t.group_member_order(),
                            created: t.created_at_ms,
                            placement: ThreadPlacement {
                                id: t.id,
                                from: t.section,
                                expected: t.group.clone(),
                                section,
                                group: t.group.clone(),
                                order: t.sidebar_order(section),
                                member_order: t.group_order.clone(),
                            },
                        }
                    })
                    .collect();
                blocks.push(Block {
                    row,
                    section,
                    group,
                    members,
                    order,
                });
            }
        }
        rows.contains_key(&source).then_some(Self {
            source,
            blocks,
            rows,
            slot: None,
        })
    }

    pub(super) fn heading(&self) -> bool {
        matches!(self.source, Row::Group(..))
    }

    fn origin(&self) -> &Block {
        &self.blocks[self.rows[&self.source].0]
    }

    pub(super) fn group(&self) -> Option<&ThreadGroup> {
        self.origin().group.as_ref()
    }

    pub(super) fn references(&self) -> Vec<selection::ThreadKey> {
        self.origin()
            .members
            .iter()
            .filter_map(|m| m.row.thread_key())
            .collect()
    }

    pub(super) fn update(
        &mut self,
        positions: &[(Row, Bounds<Pixels>)],
        y: Pixels,
    ) -> Option<Section> {
        self.slot = None;
        let heading = self.heading();
        let source = self.origin();
        let mut visible = positions.iter().filter_map(|(row, b)| {
            self.rows
                .get(row)
                .map(|&(index, member)| (index, member, *b))
        });
        let (first, first_member, bounds) = visible.next()?;
        let edge = |label| {
            positions
                .iter()
                .find(|(row, _)| *row == Row::Shelf(label))
                .map(|(_, b)| b.top())
        };
        if edge("Settled").is_some_and(|top| y >= top) {
            return (!heading).then_some(Section::Settled);
        }
        if ["Working", "Snoozed"]
            .into_iter()
            .any(|name| edge(name).is_some_and(|top| y >= top))
        {
            return None;
        }
        let slot = if !heading
            && y < bounds.top() + px(8.)
            && self.blocks[first].section == Section::Active
        {
            Slot {
                section: Section::Pinned,
                index: 0,
                member: None,
                line: bounds.top(),
            }
        } else {
            let mut slot = Slot {
                section: Section::Active,
                index: self.blocks.len(),
                member: None,
                line: bounds.bottom(),
            };
            for (index, member, b) in std::iter::once((first, first_member, bounds)).chain(visible)
            {
                slot.line = b.bottom();
                if y > b.bottom() + px(1.) {
                    continue;
                }
                let block = &self.blocks[index];
                let after = y > b.center().y;
                slot.section = block.section;
                slot.line = if after { b.bottom() } else { b.top() };
                if let Some(group) = &block.group
                    && !heading
                {
                    // A heading accepts a drop even when all the members are hidden.
                    let at = member.map_or(0, |n| n + usize::from(after));
                    if at < block.members.len()
                        || source.group.as_ref().is_some_and(|g| g.id == group.id)
                    {
                        slot.index = index;
                        slot.member = Some(at);
                        if member.is_none() {
                            slot.line = b.bottom();
                        }
                        break;
                    }
                }
                let after = if heading && block.group.is_some() {
                    index >= self.rows[&self.source].0
                } else {
                    after
                };
                slot.index = index + usize::from(after);
                if heading {
                    let mut edges = positions
                        .iter()
                        .filter(|(row, _)| self.rows.get(row).is_some_and(|(i, _)| *i == index));
                    if let Some((_, b)) = if after {
                        edges.next_back()
                    } else {
                        edges.next()
                    } {
                        slot.line = if after { b.bottom() } else { b.top() };
                    }
                }
                break;
            }
            slot
        };
        if heading && slot.section != source.section {
            return None;
        }
        if slot.section == Section::Active && slot.member.is_none() {
            // Keep Active groups together above the ordinary rows.
            let split = self
                .blocks
                .partition_point(|b| b.section == Section::Pinned || b.group.is_some());
            if heading && slot.index > split || !heading && slot.index < split {
                return None;
            }
        }
        self.slot = Some(slot);
        Some(slot.section)
    }

    pub(super) fn marker(&self) -> Option<(Pixels, Option<&ThreadGroup>)> {
        let slot = self.slot?;
        Some((
            slot.line,
            slot.member
                .and_then(|_| self.blocks[slot.index].group.as_ref()),
        ))
    }

    // A group can contain positions that do not determine its current place
    // on the shelf. Keep these keys distinct too, for when the group splits.
    fn order_keys(
        &self,
        section: Section,
        lower: &[u8],
        upper: &[u8],
        count: usize,
    ) -> Option<Vec<Vec<u8>>> {
        let next = self
            .blocks
            .iter()
            .filter(|block| block.row != self.source && block.section == section)
            .flat_map(|block| &block.members)
            .filter(|m| m.row != self.source && m.placement.from == section)
            .map(|m| m.placement.order.as_slice())
            .filter(|key| *key > lower && (upper.is_empty() || *key < upper))
            .min();
        sidebar_keys(section, lower, next.unwrap_or(upper), count)
    }

    // If the member carrying a group's position leaves for a different spot
    // on the same shelf, keep the remaining group where the user left it.
    fn move_member(&self, index: usize, p: ThreadPlacement) -> Vec<(Row, ThreadPlacement)> {
        let origin = self.origin();
        let mut changes = Vec::new();
        if origin.group.is_some()
            && p.section == origin.section
            && p.from == origin.section
            && p.expected != p.group
            && origin.members[index].placement.order == origin.order
        {
            let remaining = origin.members.iter().filter(|m| m.row != self.source);
            let heir = if p.section == Section::Pinned {
                remaining.min_by_key(|m| (m.placement.from != Section::Pinned, &m.placement.order))
            } else {
                remaining.min_by_key(|m| (m.created, m.placement.id))
            };
            if let Some(heir) = heir {
                let mut next = heir.placement.clone();
                next.order = origin.order.clone();
                changes.push((heir.row, next));
            }
        }
        changes.push((self.source, p));
        changes
    }

    pub(super) fn placements(&self) -> Option<Vec<(Row, ThreadPlacement)>> {
        let Some(slot) = self.slot else {
            return Some(vec![]);
        };
        let (start, member) = self.rows[&self.source];
        let origin = &self.blocks[start];
        if let Some(at) = slot.member {
            let index = member?;
            let target = &self.blocks[slot.index];
            let mut p = origin.members[index].placement.clone();
            if start == slot.index && (at == index || at == index + 1) {
                return Some(vec![]);
            }
            let lower = target.members[..at]
                .iter()
                .rev()
                .find(|m| m.row != self.source);
            let upper = target.members[at..].iter().find(|m| m.row != self.source);
            if lower.zip(upper).is_some_and(|(lo, hi)| lo.rank >= hi.rank) {
                return None;
            }
            p.member_order = Some(sidebar_key_between(
                lower.map_or(&[], |m| m.rank.as_slice()),
                upper.map_or(&[], |m| m.rank.as_slice()),
            ));
            p.section = slot.section;
            p.group = target.group.clone();
            if start != slot.index || p.section != p.from {
                p.order = self
                    .order_keys(slot.section, &target.order, &[], 1)?
                    .pop()?;
            }
            return Some(self.move_member(index, p));
        }
        if (self.heading() || origin.group.is_none())
            && slot.section == origin.section
            && (slot.index == start || slot.index == start + 1)
        {
            return Some(vec![]);
        }
        let eligible = |b: &&Block| {
            b.row != self.source
                && b.section == slot.section
                && (slot.section == Section::Pinned || b.group.is_some() == self.heading())
        };
        let lower = self.blocks[..slot.index]
            .iter()
            .rev()
            .find(eligible)
            .map_or(&[][..], |b| b.order.as_slice());
        let upper = self.blocks[slot.index..]
            .iter()
            .find(eligible)
            .map_or(&[][..], |b| b.order.as_slice());
        if let Some(index) = member {
            let mut p = origin.members[index].placement.clone();
            p.section = slot.section;
            p.order = self.order_keys(slot.section, lower, upper, 1)?.pop()?;
            p.group = None;
            p.member_order = None;
            return Some(self.move_member(index, p));
        }
        let members = origin
            .members
            .iter()
            .filter(|m| m.placement.from == slot.section);
        let keys = self.order_keys(slot.section, lower, upper, members.clone().count())?;
        Some(
            members
                .zip(keys)
                .map(|(m, order)| {
                    let mut p = m.placement.clone();
                    p.order = order;
                    (m.row, p)
                })
                .collect(),
        )
    }
}

impl Workspace {
    pub(super) fn drop_group_rows(
        &mut self,
        placements: Vec<(Row, ThreadPlacement)>,
        cx: &mut Context<Self>,
    ) {
        let mut batches = HashMap::<_, Vec<_>>::new();
        for (row, p) in placements {
            let host = if let Row::Host(host, _) = row {
                Some(host)
            } else {
                None
            };
            let view = host.and_then(|h| self.other_host(h, cx));
            let owner = view.as_ref().map_or(&*self, |v| v.read(cx));
            if host.is_some() && view.is_none()
                || !owner.writable_host()
                || !owner.groups_enabled()
                || !owner.state.threads.iter().any(|t| {
                    t.id == p.id && t.section == p.from && t.group == p.expected && !t.unsent
                })
            {
                self.toast = Some("The sidebar changed. Drag the rows again.".into());
                return;
            }
            batches.entry(host).or_default().push(p);
        }
        self.thread_selection.clear();
        for (host, batch) in batches {
            let request = Request::PlaceThreads(batch);
            if let Some(host) = host {
                if let Some(view) = self.other_host(host, cx) {
                    view.update(cx, |owner, _| owner.request(request));
                }
            } else {
                self.request(request);
            }
        }
    }
}
