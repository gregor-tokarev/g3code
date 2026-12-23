//! Shared shelf ordering and host-scoped group actions.
use super::*;

impl<'a> Card<'a> {
    pub(super) fn thread_group(self) -> Option<&'a ThreadGroup> {
        self.thread
            .group
            .as_ref()
            .filter(|_| self.owner.groups_enabled() && self.thread.can_group())
    }

    pub(super) fn group_id(self) -> Option<Id> {
        self.thread_group().map(|group| group.id)
    }
}

#[derive(Default)]
pub(super) struct Shelves<'a> {
    pub drafts: Vec<Card<'a>>,
    pub pinned: Vec<Card<'a>>,
    pub active: Vec<Card<'a>>,
    pub working: Vec<Card<'a>>,
    pub snoozed: Vec<Card<'a>>,
    pub settled: Vec<Card<'a>>,
}

impl<'a> Shelves<'a> {
    pub(super) fn sections(self) -> [(&'static str, Section, bool, Vec<Card<'a>>); 5] {
        [
            ("Pinned", Section::Pinned, false, self.pinned),
            ("Active", Section::Active, false, self.active),
            ("Working", Section::Active, true, self.working),
            ("Snoozed", Section::Snoozed, false, self.snoozed),
            ("Settled", Section::Settled, false, self.settled),
        ]
    }
}

// Group only the settled rows already on the page. Paging by groups would let
// a single large group force hundreds of rows into the first render.
pub(super) fn gather(threads: &mut [Card<'_>], section: Section) {
    let mut first = HashMap::new();
    let mut oldest = HashMap::new();
    for (index, card) in threads.iter().enumerate() {
        if let Some(group) = card.group_id() {
            first.entry(group).or_insert(index);
            if section == Section::Active {
                let entry = oldest
                    .entry(group)
                    .or_insert((card.thread.created_at_ms, card.thread.id));
                let created = (card.thread.created_at_ms, card.thread.id);
                if created < *entry {
                    *entry = created;
                    first.insert(group, index);
                }
            }
        }
    }
    if first.is_empty() {
        return;
    }
    let groups_first = matches!(section, Section::Active | Section::Snoozed);
    let ordered = matches!(section, Section::Active | Section::Pinned);
    let positions: HashMap<_, _> = threads
        .iter()
        .enumerate()
        .map(|(i, card)| (card.row(), i))
        .collect();
    threads.sort_by_cached_key(|card| {
        let group = card.group_id();
        let position = group
            .map(|id| first[&id])
            .unwrap_or_else(|| positions[&card.row()]);
        (
            groups_first && group.is_none(),
            position,
            (ordered && group.is_some()).then(|| card.thread.group_member_order()),
        )
    });
}

impl Workspace {
    pub(in crate::ui) fn groups_enabled(&self) -> bool {
        self.state.thread_groups && self.state.options.thread_groups_enabled()
    }

    pub(super) fn toggle_thread_group(&mut self, section: Section, id: Id, cx: &mut Context<Self>) {
        if let Err(e) = self.device_sidebar.toggle(section, id) {
            self.toast = Some(format!("Could not remember this group’s visibility. {e}"));
        }
        cx.notify();
    }

    pub(super) fn shelves<'a>(&self, visible: &[Card<'a>]) -> Shelves<'a> {
        let mut shelves = Shelves::default();
        let pinned_groups: HashSet<_> = visible
            .iter()
            .filter(|card| card.thread.section == Section::Pinned && !card.draft())
            .filter_map(|card| card.group_id())
            .collect();
        let working = !self.state.options.hide_working && !self.state.options.group_by_project;
        for &card in visible {
            let t = card.thread;
            let group = card.group_id();
            let target = if card.draft() {
                &mut shelves.drafts
            } else {
                match t.section {
                    Section::Pinned => &mut shelves.pinned,
                    Section::Active if group.is_some_and(|id| pinned_groups.contains(&id)) => {
                        &mut shelves.pinned
                    }
                    Section::Active
                        if working
                            && group.is_none()
                            && (t.has_live_provider()
                                || card.owner.setting_up.contains_key(&t.id))
                            && !card.owner.questions.contains_key(&t.id) =>
                    {
                        &mut shelves.working
                    }
                    Section::Active => &mut shelves.active,
                    Section::Snoozed => &mut shelves.snoozed,
                    Section::Settled => &mut shelves.settled,
                    Section::Archived => continue,
                }
            };
            target.push(card);
        }
        shelves
    }

    pub(super) fn group_row_visible(&self, card: Card<'_>, section: Section) -> bool {
        card.selected()
            || (self.state.options.group_by_project && section == Section::Active)
            || card
                .group_id()
                .is_none_or(|id| !self.device_sidebar.collapsed(section, id))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::ui) enum GroupMenu {
    Heading,
    Choose,
    Edit,
    Ungroup,
    NewThread,
    Snooze,
}

impl GroupMenu {
    pub(in crate::ui) fn popup(self) -> bool {
        self == Self::Heading
    }
}

#[derive(Clone)]
pub(in crate::ui) enum GroupAction {
    Choose(Vec<selection::ThreadKey>),
    Join(Vec<selection::ThreadKey>, ThreadGroup),
    Remove(Vec<selection::ThreadKey>),
    Apply(Option<ThreadGroup>),
    Organize(Edit),
    CustomSnooze,
    New(Option<EntityId>, Option<Id>, ThreadGroup),
}

impl From<GroupAction> for Act {
    fn from(action: GroupAction) -> Self {
        Self::Group(action)
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Target {
    host: Option<EntityId>,
    id: Id,
    expected: Option<ThreadGroup>,
    section: Section,
    draft: bool,
}

impl Target {
    fn new(host: Option<EntityId>, t: &Thread) -> Self {
        Self {
            host,
            id: t.id,
            expected: t.group.clone(),
            section: t.section,
            draft: t.unsent,
        }
    }
}

#[derive(Default)]
pub(in crate::ui) struct GroupDialog {
    members: Vec<Target>,
    all: Vec<Target>,
    pub(in crate::ui) group: Option<ThreadGroup>,
    section: Section,
}

impl GroupDialog {
    pub(in crate::ui) fn count(&self) -> usize {
        self.all.iter().filter(|t| !t.draft).count()
    }
}

impl Workspace {
    fn group_owners<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = (Option<EntityId>, &'a Workspace)> {
        std::iter::once((None, self))
            .chain(
                self.other_hosts(cx)
                    .into_iter()
                    .map(|(host, owner)| (Some(host), owner)),
            )
            .filter(|(_, owner)| owner.groups_enabled())
    }

    pub(in crate::ui) fn listed_groups(&self, cx: &App) -> Vec<ThreadGroup> {
        let mut seen = HashSet::new();
        let mut groups = self
            .group_owners(cx)
            .flat_map(|(_, owner)| &owner.state.threads)
            .filter(|t| !t.unsent && t.can_group() && t.underlying_section() != Section::Settled)
            .filter_map(|t| t.group.as_ref())
            .filter(|g| seen.insert(g.id))
            .cloned()
            .collect::<Vec<_>>();
        groups.sort_by_cached_key(|g| g.name.to_lowercase());
        groups
    }

    fn all_group_members(&self, id: Id, pins_only: bool, cx: &App) -> Vec<Target> {
        self.group_owners(cx)
            .flat_map(|(host, owner)| {
                owner
                    .state
                    .threads
                    .iter()
                    .filter(move |t| {
                        t.can_group()
                            && t.group.as_ref().is_some_and(|g| g.id == id)
                            && (!pins_only || t.underlying_section() == Section::Pinned)
                    })
                    .map(move |t| Target::new(host, t))
            })
            .collect()
    }

    fn group_destinations(&self, id: Id, cx: &App) -> Vec<(Option<EntityId>, Option<Id>, String)> {
        let mut destinations = Vec::new();
        let mut seen = HashSet::new();
        for (host, owner) in self.group_owners(cx) {
            for t in &owner.state.threads {
                if !t.can_group()
                    || t.unsent
                    || t.group.as_ref().is_none_or(|g| g.id != id)
                    || !seen.insert((host, t.project))
                {
                    continue;
                }
                let label = owner.project_name_str(t.project).to_string();
                destinations.push((host, t.project, label));
            }
        }
        if destinations
            .iter()
            .any(|(host, _, _)| *host != destinations[0].0)
        {
            for (host, _, name) in &mut destinations {
                if let Some((_, owner)) = self.group_owners(cx).find(|(key, _)| key == host) {
                    name.push_str(&format!(" · {}", owner.desktop_host_name(cx)));
                }
            }
        }
        destinations.sort_by_cached_key(|(_, _, name)| name.to_lowercase());
        destinations
    }

    pub(super) fn open_group_menu(
        &mut self,
        section: Section,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.writable_host() {
            self.toast = Some("This connection cannot change groups.".into());
            cx.notify();
            return;
        }
        let cards = self.sidebar_cards(self.other_hosts(cx));
        let mut shelf = self
            .shelves(&cards)
            .sections()
            .into_iter()
            .find(|(_, s, working, _)| *s == section && !working)
            .map(|(_, _, _, shelf)| shelf)
            .unwrap_or_default();
        self.sort_sidebar_section(&mut shelf, section, false);
        if section == Section::Settled {
            self.page_settled(&mut shelf);
        }
        let members: Vec<_> = shelf
            .iter()
            .filter(|card| card.group_id() == Some(id))
            .map(|card| Target::new(card.host, card.thread))
            .collect();
        let Some(group) = members.first().and_then(|t| t.expected.clone()) else {
            return;
        };
        self.group_dialog = GroupDialog {
            all: self.all_group_members(id, false, cx),
            members,
            section,
            group: Some(group),
        };
        self.act(Act::Menu(Menu::Group(GroupMenu::Heading)), window, cx);
    }

    pub(in crate::ui) fn group_placeholder(
        &self,
        menu: GroupMenu,
        text: &mut String,
    ) -> &'static str {
        match menu {
            GroupMenu::Choose => "Group name",
            GroupMenu::Edit => {
                *text = self
                    .group_dialog
                    .group
                    .as_ref()
                    .map(|g| g.name.clone())
                    .unwrap_or_default();
                "Group name"
            }
            GroupMenu::NewThread => "Choose a project…",
            GroupMenu::Ungroup => "Ungroup threads?",
            _ => "",
        }
    }

    pub(in crate::ui) fn group_menu_items(
        &self,
        menu: GroupMenu,
        cx: &App,
        mut add: impl FnMut(&'static str, &str, &str, Act),
    ) {
        let dialog = &self.group_dialog;
        let raw = self.query.read(cx).value();
        let name = ThreadGroup::normalized_name(&raw);
        let search = name.to_lowercase();
        let submenu = |m| Act::Menu(Menu::Group(m));
        let change =
            |section, wake| Act::Group(GroupAction::Organize(Edit::Organize(section, wake)));
        if menu == GroupMenu::Choose {
            let groups = self.listed_groups(cx);
            for group in groups
                .iter()
                .filter(|g| g.name.to_lowercase().contains(&search))
                .filter(|g| {
                    dialog
                        .members
                        .iter()
                        .any(|m| m.expected.as_ref().is_none_or(|old| old.id != g.id))
                })
            {
                add(
                    "layers",
                    &group.name,
                    "",
                    GroupAction::Apply(Some(group.clone())).into(),
                );
            }
            return;
        }
        let Some(group) = &dialog.group else { return };
        match menu {
            GroupMenu::Heading => {
                let destinations = self.group_destinations(group.id, cx);
                let start = match destinations.as_slice() {
                    [(host, project, _)] => GroupAction::New(*host, *project, group.clone()).into(),
                    _ => submenu(GroupMenu::NewThread),
                };
                add(
                    "square-pen",
                    "New thread in group",
                    if destinations.len() > 1 { "›" } else { "" },
                    start,
                );
                match dialog.section {
                    Section::Pinned => add(
                        "pin-off",
                        "Unpin group",
                        "",
                        GroupAction::Organize(Edit::Unpin).into(),
                    ),
                    Section::Active => add("pin", "Pin group", "", change(Section::Pinned, None)),
                    _ => {}
                }
                if dialog.section == Section::Settled {
                    add("undo-2", "Reopen group", "", change(Section::Active, None));
                } else {
                    add("check", "Settle group", "", change(Section::Settled, None));
                }
                if dialog.section == Section::Snoozed {
                    add(
                        "alarm-clock-off",
                        "Wake group",
                        "",
                        change(Section::Active, None),
                    );
                } else {
                    add("clock", "Snooze group", "›", submenu(GroupMenu::Snooze));
                }
                add("pencil", "Edit group", "", submenu(GroupMenu::Edit));
                add(
                    "ungroup",
                    "Ungroup threads",
                    "",
                    submenu(GroupMenu::Ungroup),
                );
            }
            GroupMenu::Snooze => {
                for (label, hint, wake) in self.menu_snooze_options() {
                    add("clock", &label, &hint, change(Section::Snoozed, wake));
                }
                add("clock", "Custom…", "", GroupAction::CustomSnooze.into());
            }
            GroupMenu::NewThread => {
                for (host, project, label) in self.group_destinations(group.id, cx) {
                    add(
                        "folder",
                        &label,
                        "",
                        GroupAction::New(host, project, group.clone()).into(),
                    );
                }
            }
            GroupMenu::Edit => {}
            GroupMenu::Ungroup => {
                add("x", "Cancel", "Esc", Act::Dismiss);
                add(
                    "ungroup",
                    "Ungroup threads",
                    &group.name,
                    GroupAction::Apply(None).into(),
                );
            }
            GroupMenu::Choose => unreachable!(),
        }
    }
}

impl Workspace {
    fn checked_group_members(&mut self, cx: &App) -> Option<Vec<Target>> {
        let original = &self.group_dialog.all;
        let group = self.group_dialog.group.as_ref()?;
        let live = self.all_group_members(group.id, false, cx);
        let snapshot: HashSet<_> = original.iter().collect();
        if live.len() != original.len() || !live.iter().all(|target| snapshot.contains(target)) {
            self.toast = Some("The group changed. Open its menu again.".into());
            return None;
        }
        Some(live)
    }

    fn assign_group(
        &mut self,
        targets: &[Target],
        group: Option<ThreadGroup>,
        cx: &mut Context<Self>,
    ) {
        let mut batches = HashMap::<_, Vec<_>>::new();
        for target in targets {
            let view = target.host.and_then(|host| self.other_host(host, cx));
            let owner = view.as_ref().map_or(&*self, |view| view.read(cx));
            if (target.host.is_some() && view.is_none())
                || !owner.writable_host()
                || !owner.groups_enabled()
                || !owner.state.threads.iter().any(|t| {
                    t.id == target.id
                        && t.can_group()
                        && t.unsent == target.draft
                        && t.group == target.expected
                        && t.section == target.section
                })
            {
                self.toast = Some("The group changed. Open its menu again.".into());
                return;
            }
            if target.expected != group {
                batches
                    .entry(target.host)
                    .or_default()
                    .push((target.id, target.expected.clone()));
            }
        }
        self.thread_selection.clear();
        for (host, threads) in batches {
            let request = Request::SetThreadGroup {
                threads,
                group: group.clone(),
            };
            if let Some(host) = host {
                if let Some(other) = self.other_host(host, cx) {
                    self.update_sidebar_owner(&other, cx, |owner, _| owner.request(request));
                } else {
                    self.toast = Some(
                        "A group member’s machine disconnected. Reconnect and try again.".into(),
                    );
                }
            } else {
                self.request(request);
            }
        }
    }

    fn organize_group(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.group_dialog.group.as_ref().map(|g| g.id) else {
            return;
        };
        if self.checked_group_members(cx).is_none() {
            return;
        }
        let mut targets = if matches!(edit, Edit::Unpin) {
            self.all_group_members(id, true, cx)
        } else {
            self.group_dialog.members.clone()
        };
        targets.sort_by_key(|t| t.host.is_none() && Some(t.id) == self.selected);
        let leave = matches!(edit, Edit::Organize(Section::Settled | Section::Snoozed, _));
        for target in &targets {
            let view = target.host.and_then(|host| self.other_host(host, cx));
            let owner = view.as_ref().map_or(&*self, |view| view.read(cx));
            let valid = (target.host.is_none() || view.is_some())
                && owner.groups_enabled()
                && owner.writable_host()
                && owner.state.threads.iter().any(|t| {
                    t.id == target.id
                        && !t.unsent
                        && t.section == target.section
                        && t.group == target.expected
                });
            if !valid {
                self.toast = Some("The group changed. Open its menu again.".into());
                return;
            }
            if matches!(edit, Edit::Organize(Section::Snoozed, _))
                && owner.questions.contains_key(&target.id)
            {
                self.toast = Some("Answer the pending question before snoozing this group.".into());
                return;
            }
            if leave && target.host.is_none() && !self.guard_document(target.id, window, cx) {
                return;
            }
            if leave
                && target.host.is_some()
                && view.is_some_and(|v| {
                    v.read(cx)
                        .docs
                        .get(&target.id)
                        .is_some_and(|d| d.dirty(cx) || d.reviewing(cx))
                })
            {
                self.toast = Some("Save or discard the open file on that machine first.".into());
                return;
            }
        }
        let exclude = targets
            .iter()
            .map(|t| (t.host, t.id))
            .collect::<HashSet<_>>();
        for target in targets {
            if let Some(host) = target.host {
                if let Some(view) = self.other_host(host, cx) {
                    self.update_sidebar_owner(&view, cx, |owner, _| {
                        owner.submit_organization(target.id, edit.clone(), false)
                    });
                }
            } else {
                self.submit_organization_excluding(target.id, edit.clone(), leave, &exclude);
            }
        }
    }

    pub(in crate::ui) fn group_member_action(
        &mut self,
        host: Option<EntityId>,
        action: GroupAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids = match &action {
            GroupAction::Choose(ids) | GroupAction::Remove(ids) | GroupAction::Join(ids, _) => ids,
            _ => return,
        };
        let keys = ids
            .iter()
            .map(|(source, id)| (host.or(*source), *id))
            .collect::<Vec<_>>();
        let Some(members) = self
            .resolve_threads(&keys, cx)
            .filter(|cards| {
                !cards.is_empty()
                    && cards
                        .iter()
                        .all(|c| c.owner.groups_enabled() && c.thread.can_group())
            })
            .map(|cards| {
                cards
                    .into_iter()
                    .map(|c| Target::new(c.host, c.thread))
                    .collect::<Vec<_>>()
            })
        else {
            self.toast = Some("The thread list changed. Select the threads again.".into());
            return;
        };
        if let GroupAction::Join(_, group) = action {
            self.assign_group(&members, Some(group), cx);
        } else if matches!(action, GroupAction::Remove(_)) {
            self.assign_group(&members, None, cx);
        } else {
            self.group_dialog = GroupDialog {
                members,
                ..Default::default()
            };
            self.show_menu(Menu::Group(GroupMenu::Choose), window, cx);
        }
    }

    pub(in crate::ui) fn group_action(
        &mut self,
        action: GroupAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            GroupAction::Choose(_) | GroupAction::Remove(_) | GroupAction::Join(..) => {
                self.group_member_action(None, action, window, cx)
            }
            GroupAction::Apply(group) => {
                let members = if self.group_dialog.group.is_some() {
                    let Some(members) = self.checked_group_members(cx) else {
                        return;
                    };
                    members
                } else {
                    self.group_dialog.members.clone()
                };
                self.assign_group(&members, group, cx);
                self.focus_composer(window, cx);
            }
            GroupAction::Organize(edit) => self.organize_group(edit, window, cx),
            GroupAction::CustomSnooze => {
                if let Some(target) = self.group_dialog.members.first() {
                    self.show_menu(Menu::Field(Field::Wake(target.id)), window, cx);
                    self.custom_snooze.group = true;
                }
            }
            GroupAction::New(Some(host), project, group) => {
                self.switch_host(
                    host,
                    Some(Act::Group(GroupAction::New(Some(host), project, group))),
                    window,
                    cx,
                );
            }
            GroupAction::New(None, project, group) => {
                self.create_group_draft(project, group);
            }
        }
        cx.notify();
    }

    pub(in crate::ui) fn group_icon(&self, mark: Option<&GroupIcon>, size: f32) -> Div {
        let badge = row().size(px(size)).flex_none().justify_center();
        let tint = |c| project_color(c, self.state.options.light);
        match mark {
            Some(GroupIcon::Lucide(name, c)) => badge.child(
                svg()
                    .path(project_icons::path(name))
                    .size(px(size))
                    .text_color(tint(*c)),
            ),
            Some(GroupIcon::Emoji(s)) => badge
                .text_size(px(size * 0.9))
                .line_height(px(size))
                .child(s.clone()),
            Some(GroupIcon::Monogram(s, c)) => badge
                .rounded(px(4.))
                .bg(tint(*c).opacity(0.16))
                .text_color(tint(*c))
                .text_size(px(size * 0.56))
                .font_weight(weight())
                .child(s.clone()),
            None => badge.child(icon("layers").size(px(size)).text_color(self.dim())),
        }
    }

    pub(in crate::ui) fn group_submit(&self, cx: &App) -> (&'static str, Option<Act>) {
        let name = ThreadGroup::normalized_name(&self.query.read(cx).value());
        if name.is_empty() {
            return ("Create group", None);
        }
        let search = name.to_lowercase();
        let existing = self
            .listed_groups(cx)
            .into_iter()
            .find(|g| g.name.to_lowercase() == search);
        let title = if existing.is_some() {
            "Add to group"
        } else {
            "Create group"
        };
        let group = existing.unwrap_or_else(|| ThreadGroup::new(&name));
        (title, Some(GroupAction::Apply(Some(group)).into()))
    }

    pub(super) fn group_tint(&self, group: &ThreadGroup) -> Option<Rgba> {
        if !self.pref_on("group-color-background", false) {
            return None;
        }
        match &group.icon {
            Some(GroupIcon::Lucide(_, color) | GroupIcon::Monogram(_, color)) => {
                Some(project_color(*color, self.state.options.light).opacity(0.09))
            }
            _ => None,
        }
    }

    pub(super) fn group_row(
        &self,
        content: Stateful<Div>,
        group: &ThreadGroup,
        active: bool,
        last: bool,
    ) -> Div {
        let rail = self.fg().opacity(if active { 0.4 } else { 0.2 });
        div()
            .relative()
            .w_full()
            .flex_none()
            .pl(px(20.))
            .when_some(self.group_tint(group), |r, tint| {
                r.bg(tint).when(last, |r| r.rounded_b(px(6.)))
            })
            .child(
                div()
                    .absolute()
                    .left(px(12.))
                    .top(px(-1.))
                    .w(px(8.))
                    .h(px(19.))
                    .border_l_1()
                    .border_b_1()
                    .rounded_bl(px(4.))
                    .border_color(rail),
            )
            .when(!last, |r| {
                r.child(
                    div()
                        .absolute()
                        .left(px(12.))
                        .top(px(14.))
                        .bottom_0()
                        .w(px(1.))
                        .bg(rail),
                )
            })
            .child(content)
    }

    pub(super) fn group_heading(
        &self,
        section: Section,
        group: &ThreadGroup,
        cards: &[Card<'_>],
        more: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = group.id;
        let collapsed = self.device_sidebar.collapsed(section, id);
        let active = cards.iter().any(|card| card.selected());
        let dim = self.dim();
        let mut status = None;
        if collapsed {
            for card in cards {
                let t = card.thread;
                let next = if let Some(q) = card.owner.questions.get(&t.id) {
                    if chat::inline_approval(q) {
                        (1, "Approval", "shield-question-mark", rgb(0xffb900))
                    } else {
                        (0, "Input", "message-circle-question-mark", rgb(0xa3b3ff))
                    }
                } else if t.last_error == Some(true) && !t.has_live_provider() {
                    (2, "Failed", "circle-alert", rgb(0xfb414a))
                } else if t.has_live_provider() || card.owner.setting_up.contains_key(&t.id) {
                    (3, "Working", "circle-dashed", rgb(0x51a2ff))
                } else if card.owner.thread_unread(t) {
                    (4, "Unread", "circle-check", rgb(0x05bf72))
                } else {
                    continue;
                };
                if status.is_none_or(|(rank, _, _, _)| next.0 < rank) {
                    status = Some(next);
                }
            }
        }
        let suffix = if more { "+" } else { "" };
        let count = format!("{}{suffix}", cards.len());
        let label = status.map_or(count.as_str(), |(_, label, _, _)| label);
        let pulls = cards
            .iter()
            .flat_map(|c| &c.thread.linked_pulls)
            .map(|p| &p.url)
            .collect::<HashSet<_>>()
            .len();
        let shared_wake = section == Section::Snoozed
            && cards.iter().all(|c| c.thread.wake == cards[0].thread.wake);
        let key = format!("group-{section:?}-{id}");
        let hover = self.sidebar_hover();
        let open = self
            .menu
            .is_some_and(|menu| matches!(menu, Menu::Group(m) if m.popup()))
            && self.group_dialog.group.as_ref().is_some_and(|g| g.id == id)
            && self.group_dialog.section == section;
        row()
            .id(key.clone())
            .group("group-heading")
            .aria_label(format!("{} · {label}", group.name))
            .relative()
            .w_full()
            .h(px(34.))
            .flex_none()
            .pl(px(6.))
            .pr(px(10.))
            .gap(px(8.))
            .rounded(px(6.))
            .when_some(self.group_tint(group), |r, tint| r.bg(tint))
            .cursor_pointer()
            .text_color(if active {
                self.fg()
            } else {
                self.fg().opacity(0.75)
            })
            .text_size(px(14.))
            .hover(move |s| s.bg(hover))
            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event, _, cx| {
                    this.press_group(section, id, event, cx);
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_thread_group(section, id, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_group_menu(section, id, window, cx);
                }),
            )
            .child(
                icon(if collapsed {
                    "chevron-right"
                } else {
                    "chevron-down"
                })
                .size(px(12.))
                .text_color(dim),
            )
            .when(group.icon.is_some(), |r| {
                r.child(self.group_icon(group.icon.as_ref(), 16.))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(weight())
                    .child(broadcast::label(group.name.clone(), cx)),
            )
            .when(shared_wake, |r| {
                r.child(
                    row()
                        .gap(px(4.))
                        .text_size(px(12.))
                        .text_color(rgb(0x51a2ff))
                        .child(icon("clock").size(px(12.)).text_color(rgb(0x51a2ff)))
                        .child(snooze_remaining(cards[0].thread.wake)),
                )
            })
            .when(pulls > 0, |r| {
                r.child(
                    row()
                        .gap(px(2.))
                        .text_size(px(12.))
                        .text_color(dim)
                        .child(icon("git-pull-request").size(px(12.)).text_color(dim))
                        .child(format!("{pulls}{suffix}")),
                )
            })
            .child(
                row()
                    .text_color(dim)
                    .text_size(px(12.))
                    .min_w(px(12.))
                    .justify_center()
                    .when(open, |r| r.invisible())
                    .group_hover("group-heading", |s| s.invisible())
                    .map(|r| match status {
                        Some((_, _, glyph, color)) => {
                            r.child(icon(glyph).size(px(14.)).text_color(color))
                        }
                        None => r.child(count),
                    }),
            )
            .child(
                row()
                    .id(format!("{key}-more"))
                    .absolute()
                    .right(px(4.))
                    .size(px(24.))
                    .flex_none()
                    .justify_center()
                    .rounded(px(4.))
                    .aria_label(format!("Group actions for {}", group.name))
                    .text_color(dim)
                    .when(!open, |r| {
                        r.opacity(0.)
                            .group_hover("group-heading", |s| s.opacity(1.))
                    })
                    .hover(move |s| s.bg(hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_group_menu(section, id, window, cx);
                    }))
                    .child(icon("ellipsis").size(px(14.))),
            )
    }
}
