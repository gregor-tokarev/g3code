//! Launcher matching differs from Settings search. Match words in the display
//! name ahead of aliases, then retry with one typo if no strong result exists.
use super::*;
use std::borrow::Cow;
use std::cmp::Reverse;
use std::time::Duration;

#[derive(Default)]
pub(in crate::ui) struct PaletteSearch {
    pending: Option<Task<()>>,
    pub(in crate::ui) matches: thread_search::Matches,
    generation: u64,
}

impl PaletteSearch {
    pub(super) fn status(&self) -> Option<&'static str> {
        if self.pending.is_some() || !self.matches.pending.is_empty() {
            Some("Searching thread messages…")
        } else if self.matches.failed {
            Some("Couldn't search thread messages.")
        } else {
            None
        }
    }
    pub(super) fn generation(&self) -> u64 {
        self.generation
            .wrapping_add(self.matches.pending.len() as u64)
    }

    pub fn changed(&mut self, query: &str, cx: &mut Context<Workspace>) {
        let generation = self.generation.wrapping_add(1);
        *self = Self {
            generation,
            ..Self::default()
        };
        let query = query.trim();
        if query.starts_with('>')
            || prompt_links::recognizes(query)
            || !(3..=200).contains(&query.chars().take(201).count())
        {
            return;
        }
        let query = query.to_owned();
        self.pending = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(140))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if matches!(this.menu, Some(Menu::Palette | Menu::PaletteThread(..)))
                    && this.query.read(cx).value().trim() == query
                {
                    this.palette_search.matches = this.start_message_search(query, true, cx);
                    this.palette_search.generation = this.palette_search.generation.wrapping_add(1);
                    cx.notify();
                }
                this.palette_search.pending = None;
            });
        }));
    }
}

#[inline]
fn is_ascii_ws(b: u8) -> bool {
    b == b' ' || (0x09..=0x0d).contains(&b)
}

/// Fast-path ASCII equivalent of `settings::normalized` (avoids NFKD + 3 heap
/// allocations for ASCII strings, falling back to `settings::normalized` for Unicode).
fn fast_normalized(text: &str) -> Cow<'_, str> {
    if !text.is_ascii() {
        return Cow::Owned(settings::normalized(text));
    }
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return Cow::Borrowed("");
    }
    let mut clean = !is_ascii_ws(bytes[0]) && !is_ascii_ws(bytes[bytes.len() - 1]);
    if clean {
        let mut prev_space = false;
        for &b in bytes {
            if b.is_ascii_uppercase() || (is_ascii_ws(b) && (b != b' ' || prev_space)) {
                clean = false;
                break;
            }
            prev_space = b == b' ';
        }
    }
    if clean {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(bytes.len());
    let mut pending_space = false;
    for &b in bytes {
        if is_ascii_ws(b) {
            if !out.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(b.to_ascii_lowercase() as char);
        }
    }
    Cow::Owned(out)
}

fn filler(term: &str) -> bool {
    matches!(
        term,
        "a" | "an" | "and" | "for" | "in" | "of" | "on" | "the" | "to" | "with"
    )
}

fn token_score(field: &str, token: &str) -> u16 {
    if field.is_ascii() && token.is_ascii() {
        let fb = field.as_bytes();
        let tb = token.as_bytes();
        let starts_alnum = tb.first().is_some_and(u8::is_ascii_alphanumeric);
        let len = tb.len();
        let mut best = 0;
        for (start, _) in field.match_indices(token) {
            if start > 0 && starts_alnum && fb[start - 1].is_ascii_alphanumeric() {
                continue;
            }
            let rest = fb[start + len..]
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric())
                .count();
            if rest == 0 {
                return 1000;
            }
            best = best.max(700 + (200 * len / (len + rest)) as u16);
        }
        return best;
    }
    let mut best = 0;
    let len = token.chars().count();
    let starts_alnum = token.starts_with(char::is_alphanumeric);
    for (start, _) in field.match_indices(token) {
        if start > 0 && starts_alnum && field[..start].ends_with(char::is_alphanumeric) {
            continue;
        }
        let rest = field[start + token.len()..]
            .chars()
            .take_while(|c| c.is_alphanumeric())
            .count();
        if rest == 0 {
            return 1000;
        }
        best = best.max(700 + (200 * len / (len + rest)) as u16);
    }
    best
}

fn typo_in_word(word: &str, query: &str) -> bool {
    if word.is_ascii() && query.is_ascii() {
        let a = query.as_bytes();
        let n = a.len();
        if !(3..=48).contains(&n) || !a.iter().any(u8::is_ascii_alphabetic) {
            return false;
        }
        let wb = word.as_bytes();
        let b = &wb[..wb.len().min(n + 1)];
        if b.len() + 1 < n {
            return false;
        }
        let i = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        if i == n {
            return true;
        }
        if i + 1 < n
            && b.len() >= n
            && (i > 0 || n > 3)
            && a[i] == b[i + 1]
            && a[i + 1] == b[i]
            && a[i + 2..] == b[i + 2..n]
        {
            return true;
        }
        if i == 0 {
            return false;
        }
        return (b.len() > n && a[i..] == b[i + 1..])
            || (n > 4
                && (a[i + 1..] == b[i..n - 1] || (b.len() >= n && a[i + 1..] == b[i + 1..n])));
    }
    let mut a = ['\0'; 48];
    let mut n = 0usize;
    let mut has_alpha = false;
    for c in query.chars() {
        if n == 48 {
            return false;
        }
        a[n] = c;
        n += 1;
        has_alpha |= c.is_alphabetic();
    }
    if n < 3 || !has_alpha {
        return false;
    }
    let mut b = ['\0'; 49];
    let mut blen = 0usize;
    for c in word.chars().take(n + 1) {
        b[blen] = c;
        blen += 1;
    }
    if blen + 1 < n {
        return false;
    }
    let a = &a[..n];
    let b = &b[..blen];
    let i = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    if i == n {
        return true;
    }
    if i + 1 < n
        && b.len() >= n
        && (i > 0 || n > 3)
        && a[i] == b[i + 1]
        && a[i + 1] == b[i]
        && a[i + 2..] == b[i + 2..n]
    {
        return true;
    }
    if i == 0 {
        return false;
    }
    (b.len() > n && a[i..] == b[i + 1..])
        || (n > 4 && (a[i + 1..] == b[i..n - 1] || b.len() >= n && a[i + 1..] == b[i + 1..n]))
}

pub(in crate::ui) struct PaletteQuery<'a> {
    phrase: &'a str,
    tokens: Vec<&'a str>,
    optional: bool,
    short: bool,
    exact: bool,
}

impl<'a> PaletteQuery<'a> {
    pub(in crate::ui) fn matches_thread_id(&self, id: Id) -> bool {
        // A short run of hexadecimal characters would flood ordinary
        // searches. Long numeric fragments can match inside the ID.
        let query = self.phrase;
        if let Some(link) = composer::thread::link_id(query) {
            return link == id;
        }
        if !(8..=36).contains(&query.len())
            || !query.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        {
            return false;
        }
        let mut buffer = [0; 36];
        let uuid = id.hyphenated().encode_lower(&mut buffer);
        if !query.bytes().any(|b| b.is_ascii_digit()) {
            return uuid.starts_with(query);
        }
        uuid.find(query).is_some_and(|index| {
            !uuid
                .as_bytes()
                .get(index + query.len())
                .is_some_and(u8::is_ascii_digit)
        })
    }

    pub(in crate::ui) fn thread_filter(text: &'a str) -> Self {
        // The sidebar also matches short project and branch prefixes.
        Self {
            short: false,
            ..Self::new(text)
        }
    }

    pub(super) fn new(text: &'a str) -> Self {
        let quoted = text
            .strip_prefix('"')
            .and_then(|t| t.strip_suffix('"'))
            .filter(|t| !t.trim().is_empty());
        let phrase = quoted.unwrap_or(text);
        let tokens = phrase.split_whitespace().collect::<Vec<_>>();
        let mut meaningful_chars = 0usize;
        let mut meaningful_words = 0usize;
        for &token in &tokens {
            if !filler(token) {
                if meaningful_words > 0 {
                    meaningful_chars += 1;
                }
                meaningful_chars += token.chars().count();
                meaningful_words += 1;
            }
        }
        let optional = meaningful_words > 0;
        let short = if optional {
            meaningful_chars < 4
        } else {
            phrase.chars().count() < 4
        };
        Self {
            phrase,
            tokens,
            optional,
            short,
            exact: quoted.is_some(),
        }
    }

    fn score_iter<'b>(
        &self,
        name: &str,
        fields: impl Iterator<Item = &'b str> + Clone,
        typos: bool,
    ) -> Option<u16> {
        if self.tokens.is_empty() {
            return None;
        }
        if self.phrase == name {
            return Some(1500);
        }
        if self.exact {
            return (token_score(name, self.phrase) == 1000)
                .then_some(1000)
                .or_else(|| {
                    fields
                        .clone()
                        .any(|f| token_score(f, self.phrase) == 1000)
                        .then_some(600)
                });
        }
        let mut count = 0;
        let mut score = 0u64;
        for &token in &self.tokens {
            let mut value = token_score(name, token);
            if value < 1000 {
                let alias = fields
                    .clone()
                    .map(|f| token_score(f, token))
                    .max()
                    .unwrap_or(0);
                if !self.short || alias == 1000 {
                    value = value.max(alias * if self.short { 8 } else { 6 } / 10);
                }
            }
            if value == 0
                && typos
                && name
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| typo_in_word(w, token))
            {
                value = 450;
            }
            if value == 0 {
                if self.optional && filler(token) {
                    continue;
                }
                return None;
            }
            score += u64::from(value);
            count += 1;
        }
        let bonus = if self.tokens.len() > 1 && name.contains(self.phrase) {
            250
        } else {
            0
        };
        Some((score.checked_div(count)? as u16) + bonus)
    }

    pub fn score(&self, name: &str, fields: &[String], typos: bool) -> Option<u16> {
        self.score_iter(name, fields.iter().map(String::as_str), typos)
    }

    fn score_strs(&self, name: &str, fields: &[&str], typos: bool) -> Option<u16> {
        self.score_iter(name, fields.iter().copied(), typos)
    }
}

impl ThreadSubmenu {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Copy => "Copy other",
            Self::Snooze => "Snooze",
            Self::AutoSettle => "Auto-settle behavior",
        }
    }
    fn source(self, id: Id) -> Menu {
        match self {
            Self::Copy => Menu::CopyThread(id),
            Self::Snooze => Menu::Snooze(id),
            Self::AutoSettle => Menu::AutoSettle(id),
        }
    }
}

impl Item {
    pub(super) fn thread_suggestion(&self) -> bool {
        matches!(
            self.action,
            Act::Menu(Menu::Field(Field::Wake(_)))
                | Act::Request(Request::Edit(
                    _,
                    Edit::NeverSettle(_) | Edit::Organize(Section::Snoozed, _)
                ))
        ) || matches!(self.action, Act::Copy(_)) && self.hint.is_empty()
    }
}

impl Workspace {
    /// Match the thread menu's availability, confirmations and per-project
    /// options. Keep the palette navigation and search independent of flyouts.
    pub(super) fn add_thread_commands(
        &self,
        id: Id,
        query: &str,
        cx: &App,
        add: &mut impl FnMut(&'static str, &str, &str, Act),
    ) {
        let filter = fast_normalized(query);
        for mut row in self.items_for(Menu::Header(id), cx) {
            let submenu = match row.action {
                Act::Menu(Menu::FindHere) | Act::Rename(..) | Act::ProjectSettings(_) => continue,
                Act::Menu(Menu::CopyThread(_)) => Some(ThreadSubmenu::Copy),
                Act::Menu(Menu::Snooze(_)) => Some(ThreadSubmenu::Snooze),
                Act::Menu(Menu::AutoSettle(_)) => {
                    row.icon = "timer";
                    Some(ThreadSubmenu::AutoSettle)
                }
                _ => None,
            };
            if let Some(submenu) = submenu {
                add(
                    row.icon,
                    submenu.label(),
                    "›",
                    Act::Menu(Menu::PaletteThread(id, submenu)),
                );
                if !filter.starts_with('>')
                    && !fast_normalized(submenu.label()).starts_with(filter.as_ref())
                {
                    for child in self.palette_submenu(id, submenu, "", cx) {
                        let title = format!("{}: {}", submenu.label(), child.title);
                        add(child.icon, &title, &child.hint, child.action);
                    }
                }
                continue;
            }
            let command = match row.action {
                Act::Settle(..) => {
                    row.icon = "circle-check";
                    Some("thread.settle")
                }
                Act::Request(Request::Edit(_, Edit::RegenerateTitle)) => {
                    Some("thread.regenerateTitle")
                }
                Act::Request(Request::Edit(
                    _,
                    Edit::Unpin | Edit::Organize(Section::Pinned, _),
                ))
                | Act::Menu(Menu::ConfirmOrganize(_, Section::Active)) => {
                    if row.title == "Unpin thread" {
                        row.icon = "pin-off";
                    }
                    Some("thread.pin")
                }
                _ => None,
            };
            if let Some(binding) = command
                .map(|key| self.binding(key))
                .filter(|key| !key.is_empty())
            {
                row.hint = shortcuts::label(binding);
            }
            add(row.icon, &row.title, &row.hint, row.action);
        }
    }

    pub(super) fn palette_submenu(
        &self,
        id: Id,
        submenu: ThreadSubmenu,
        filter: &str,
        cx: &App,
    ) -> Vec<Item> {
        let mut items = self.items_for(submenu.source(id), cx);
        if submenu != ThreadSubmenu::Copy {
            for item in &mut items {
                item.icon = "";
            }
        }
        let filter = fast_normalized(filter);
        if filter.is_empty() {
            return items;
        }
        let query = PaletteQuery::new(filter.as_ref());
        let normalized_titles: Vec<_> = items
            .iter()
            .map(|item| fast_normalized(&item.title))
            .collect();
        for typos in [false, true] {
            let mut found = items
                .iter()
                .zip(&normalized_titles)
                .filter_map(|(item, title)| {
                    let rank = query.score_strs(title.as_ref(), &[], typos)?;
                    Some((Reverse(rank), item))
                })
                .collect::<Vec<_>>();
            if !found.is_empty() {
                found.sort_by_key(|&(rank, _)| rank);
                return found.into_iter().map(|(_, item)| item.clone()).collect();
            }
        }
        Vec::new()
    }

    // Search this submenu first. If it has no results, retain the Back
    // button and filter, but display all matching launcher groups.
    pub(super) fn submenu_results(&self, menu: Menu, cx: &App) -> (Menu, Vec<Item>) {
        let items = self.items_for(menu, cx);
        if items.is_empty() && !self.query.read(cx).value().trim().is_empty() {
            (Menu::Palette, self.items_for(Menu::Palette, cx))
        } else {
            (menu, items)
        }
    }
}

impl Workspace {
    pub(super) fn latest_project_thread(&self, project_id: Id) -> Option<Id> {
        self.state
            .threads
            .iter()
            .filter(|t| {
                t.section != Section::Archived
                    && !t.unsent
                    && !t.side_chat
                    && t.project
                        .is_some_and(|pid| self.project_group_id(pid) == project_id)
            })
            .max_by_key(|t| (t.latest_user_at.unwrap_or(t.updated), t.updated, t.id))
            .map(|t| t.id)
    }

    pub(super) fn palette_project_id(&self, item: &Item) -> Option<Id> {
        if !matches!(item.icon, "palette-project" | "palette-new") {
            return None;
        }
        match item.action {
            Act::New(Some(id)) | Act::HostProject(_, Some(id)) => Some(id),
            Act::Open(thread_id) | Act::HostThread(_, thread_id)
                if item.icon == "palette-project" =>
            {
                self.state
                    .threads
                    .iter()
                    .find(|t| t.id == thread_id)
                    .and_then(|t| t.project)
                    .map(|pid| self.project_group_id(pid))
            }
            _ => None,
        }
    }

    pub(super) fn palette_items(
        &self,
        commands: Vec<(Item, &'static str)>,
        text: &str,
        cx: &App,
    ) -> Vec<Item> {
        let text = fast_normalized(text);
        let actions_only = text.starts_with('>');
        let query = PaletteQuery::new(text.trim_start_matches('>').trim());
        // Submenu options are searchable by their complete action title.
        // Typing the submenu stem itself should still show the parent only.
        let suggest_new_thread = !actions_only
            && !query.tokens.is_empty()
            && !"new thread in".starts_with(query.phrase)
            && commands
                .iter()
                .any(|(item, _)| matches!(item.action, Act::Menu(Menu::NewThread)));
        let time = now();
        let command_titles: Vec<Cow<'_, str>> = commands
            .iter()
            .map(|(item, _)| {
                if let Act::Appearance(mode) = item.action {
                    Cow::Owned(format!("appearance {}", mode.to_lowercase()))
                } else {
                    fast_normalized(&item.title)
                }
            })
            .collect();
        let current = self.current();
        let active_project = current.and_then(|t| t.project).map(|id| self.scope_key(id));
        let hosts = if actions_only {
            Vec::new()
        } else {
            self.search_hosts(cx)
        };
        let show_machine = hosts.len() > 1;
        let open = |owner: &Workspace, id| {
            if owner.host_id == self.host_id {
                Act::Open(id)
            } else {
                Act::HostThread(owner.host_id, id)
            }
        };
        let new_in = |owner: &Workspace, id| {
            if owner.host_id == self.host_id {
                Act::New(Some(id))
            } else {
                Act::HostProject(owner.host_id, Some(id))
            }
        };

        // Prepare each logical project once. Thread and visit identities always
        // include their server, even if two checkouts share a repository.
        struct PreparedProject<'a> {
            owner: &'a Workspace,
            id: Id,
            label: &'a str,
            norm_label: Cow<'a, str>,
            hint: String,
            locations: Vec<String>,
            fields: Vec<String>,
            new_thread_norm: Option<String>,
        }
        struct PreparedThread<'a> {
            owner: &'a Workspace,
            thread: &'a Thread,
            project_raw: &'a str,
            project_norm: Cow<'a, str>,
            norm_title: Cow<'a, str>,
            extra_fields: Vec<String>,
        }
        let mut prepared_projects = Vec::<PreparedProject>::new();
        let mut prepared_threads = Vec::new();
        let mut seen = HashMap::<Id, usize>::new();
        for &owner in &hosts {
            let machine = owner.desktop_host_name(cx);
            let location = if owner.client.remote {
                "Remote"
            } else {
                "Local"
            };
            let display = if owner.client.remote {
                machine.as_str()
            } else {
                location
            };
            let norm_machine = fast_normalized(&machine);
            for p in owner.active_projects() {
                let key = owner.scope_key(p.id);
                let path = p.path.to_string_lossy();
                let fields = [
                    fast_normalized(&projects::search_path(&path)).into_owned(),
                    location.to_ascii_lowercase(),
                    norm_machine.to_string(),
                    fast_normalized(&p.name).into_owned(),
                ];
                if let Some(&index) = seen.get(&key) {
                    let entry = &mut prepared_projects[index];
                    entry.fields.extend(fields);
                    if !entry.locations.iter().any(|name| name == display) {
                        if owner.client.remote {
                            entry.locations.push(display.to_owned());
                        } else {
                            entry.locations.insert(0, display.to_owned());
                        }
                    }
                    continue;
                }
                seen.insert(key, prepared_projects.len());
                let label = owner.group_label_on(p.id, hosts.iter().copied());
                let norm_label = fast_normalized(label);
                let new_thread_norm = (suggest_new_thread && active_project != Some(key))
                    .then(|| format!("new thread in {norm_label}"));
                prepared_projects.push(PreparedProject {
                    owner,
                    id: p.id,
                    label,
                    norm_label,
                    new_thread_norm,
                    hint: format!("{display} · {path}"),
                    locations: vec![display.to_owned()],
                    fields: fields.into(),
                });
            }
            let names: HashMap<_, _> = owner
                .state
                .projects
                .iter()
                .map(|p| (p.id, (p.name.as_str(), fast_normalized(&p.name))))
                .collect();
            for t in owner
                .state
                .threads
                .iter()
                .filter(|t| t.section != Section::Archived && !t.unsent && !t.side_chat)
            {
                let (project_raw, project_norm) = t
                    .project
                    .and_then(|id| names.get(&id))
                    .cloned()
                    .unwrap_or(("No project", Cow::Borrowed("no project")));
                let mut extra_fields = Vec::new();
                if show_machine {
                    extra_fields.push(fast_normalized(display).into_owned());
                }
                if !t.labels.is_empty() {
                    extra_fields.push(fast_normalized(&t.labels.join(" ")).into_owned());
                }
                if let Some(branch) = owner.thread_branch(t) {
                    extra_fields.push(fast_normalized(branch).into_owned());
                }
                for link in &t.linked_pulls {
                    extra_fields.push(
                        fast_normalized(&format!(
                            "#{} {} {}",
                            link.number, link.title, link.head_ref_name
                        ))
                        .into_owned(),
                    );
                }
                prepared_threads.push(PreparedThread {
                    owner,
                    thread: t,
                    project_raw,
                    project_norm,
                    norm_title: fast_normalized(&t.title),
                    extra_fields,
                });
            }
        }

        let hidden = sidebar::moved_copies(prepared_threads.iter().map(|p| (p.owner, p.thread)));
        prepared_threads.retain(|p| !hidden.contains(&(p.owner.host_id, p.thread.id)));
        let mut actions = Vec::new();
        let mut suggestions = Vec::new();
        let mut threads = Vec::new();
        let mut projects = Vec::new();
        let mut settings = Vec::new();
        let mut contents = Vec::new();
        for typos in [false, true] {
            for ((item, alias), title) in commands.iter().zip(&command_titles) {
                let title = title.as_ref();
                let alias_slice: &[&str] = if alias.is_empty() { &[] } else { &[*alias] };
                let Some(mut score) = query
                    .score_strs(title, alias_slice, typos)
                    .or_else(|| query.tokens.is_empty().then_some(1))
                else {
                    continue;
                };
                // A complete action alias, such as “thread id”, has the same
                // match class as a whole word in a nested command's label.
                if matches!(item.action, Act::CopyReference) && score < 1000 {
                    if query.tokens.len() > 1
                        && query.tokens.iter().all(|t| token_score(alias, t) == 1000)
                    {
                        score = 1000;
                    } else if query.short && token_score(title, query.phrase) == 0 {
                        score = score.min(600);
                    }
                }
                // The scratch destination is also listed in Suggestions. An
                // exact match on its "no project" alias should put the
                // top-level action first, just like a match on its label.
                if matches!(item.action, Act::New(None))
                    && item.icon == "message-square-dashed"
                    && query
                        .score_strs("new thread in no project", &[], false)
                        .is_some()
                {
                    score = score.max(1000);
                }
                if item.thread_suggestion()
                    || matches!(item.action, Act::Theme(_) | Act::Appearance(_))
                {
                    suggestions.push((score, item.clone()));
                } else {
                    actions.push((score, item.clone()));
                }
            }
            if !actions_only {
                if suggest_new_thread
                    && self.state.scratch_workspace_root.is_some()
                    && current.is_none_or(|t| t.project.is_some())
                    && let Some(score) = query.score_strs("new thread in no project", &[], typos)
                {
                    suggestions.push((
                        score.min(1000),
                        Item {
                            icon: "message-square-dashed",
                            title: "New thread in No project".into(),
                            hint: shortcuts::label(self.binding("chat.newWithoutProject")),
                            action: Act::New(None),
                        },
                    ));
                }
                for p in &prepared_projects {
                    let proj_score = query.score_iter(
                        p.norm_label.as_ref(),
                        p.fields.iter().map(String::as_str),
                        typos,
                    );
                    let new_score = p
                        .new_thread_norm
                        .as_deref()
                        .and_then(|norm| query.score_strs(norm, &[], typos));
                    if proj_score.is_some() || new_score.is_some() {
                        if let Some(score) = proj_score {
                            let action = p.owner.latest_project_thread(p.id).map_or_else(
                                || new_in(p.owner, p.id),
                                |thread| open(p.owner, thread),
                            );
                            projects.push((
                                score,
                                Item {
                                    icon: "palette-project",
                                    title: p.label.to_owned(),
                                    hint: if p.locations.len() > 1 {
                                        p.locations.join(" · ")
                                    } else {
                                        p.hint.clone()
                                    },
                                    action,
                                },
                            ));
                        }
                        if let Some(score) = new_score {
                            suggestions.push((
                                score.min(1000),
                                Item {
                                    icon: "palette-new",
                                    title: format!("New thread in {}", p.label),
                                    hint: p.hint.clone(),
                                    action: new_in(p.owner, p.id),
                                },
                            ));
                        }
                    }
                }
                for pt in &prepared_threads {
                    let t = pt.thread;
                    let field_match = query.score_iter(
                        pt.norm_title.as_ref(),
                        std::iter::once(pt.project_norm.as_ref())
                            .chain(pt.extra_fields.iter().map(String::as_str)),
                        typos,
                    );
                    let by_id = field_match.is_none() && query.matches_thread_id(t.id);
                    if let Some(score) = field_match.or_else(|| by_id.then_some(600)) {
                        threads.push((
                            pt.owner.thread_search.usage.title_key(
                                t,
                                score,
                                time,
                                Some(query.phrase),
                            ),
                            score,
                            Item {
                                icon: "message-square",
                                title: t.title.clone(),
                                hint: if by_id {
                                    format!("ID or link: {}", query.phrase)
                                } else if token_score(pt.project_norm.as_ref(), query.phrase) > 0
                                    && token_score(pt.norm_title.as_ref(), query.phrase) == 0
                                {
                                    format!("Project: {}", pt.project_raw)
                                } else if show_machine
                                    && token_score(pt.norm_title.as_ref(), query.phrase) == 0
                                    && pt
                                        .extra_fields
                                        .first()
                                        .is_some_and(|name| token_score(name, query.phrase) > 0)
                                {
                                    format!(
                                        "Environment: {}",
                                        if pt.owner.client.remote {
                                            pt.owner.desktop_host_name(cx)
                                        } else {
                                            "Local".into()
                                        }
                                    )
                                } else {
                                    pt.project_raw.to_owned()
                                },
                                action: open(pt.owner, t.id),
                            },
                        ));
                    } else if let Some((index, hit)) = self
                        .palette_search
                        .matches
                        .hits
                        .iter()
                        .enumerate()
                        .find(|(_, h)| h.host == pt.owner.host_id && h.message.thread == t.id)
                    {
                        let message = Box::new(hit.message.clone());
                        contents.push((
                            index,
                            Item {
                                icon: "message-square",
                                title: t.title.clone(),
                                hint: if show_machine {
                                    format!(
                                        "{} · {}",
                                        pt.project_raw,
                                        pt.owner.desktop_host_name(cx)
                                    )
                                } else {
                                    pt.project_raw.to_owned()
                                },
                                action: if hit.host == self.host_id {
                                    Act::OpenMatch(message)
                                } else {
                                    Act::HostMatch(hit.host, message)
                                },
                            },
                        ));
                    }
                }
                for (score, page, key) in self.palette_settings(&query, typos) {
                    settings.push((
                        score,
                        Item {
                            icon: "settings",
                            title: key.to_owned(),
                            hint: format!("Settings · {page}"),
                            action: Act::Setting(page, key),
                        },
                    ));
                }
            }
            if typos
                || !actions.is_empty()
                || !suggestions.is_empty()
                || !threads.is_empty()
                || !projects.is_empty()
                || !settings.is_empty()
            {
                break;
            }
            contents.clear();
        }
        let limit = if threads.is_empty() { usize::MAX } else { 3 };
        threads.sort_by_key(|(key, _, item)| {
            (
                matches!(item.action, Act::Open(id) if Some(id)==self.selected),
                Reverse(*key),
            )
        });
        let threads = threads
            .into_iter()
            .map(|(_, quality, item)| (quality, item))
            .collect();
        for rows in [&mut actions, &mut suggestions, &mut projects, &mut settings] {
            rows.sort_by_key(|(score, _)| Reverse(*score));
        }
        let mut groups = [
            (actions, limit),
            (suggestions, 3),
            (threads, 20),
            (projects, limit),
            (settings, limit),
        ];
        for (rows, limit) in &mut groups {
            rows.truncate(*limit);
        }
        // Whole names and complete words outrank a prefix in another group.
        groups.sort_by_key(|(rows, _)| {
            Reverse(match rows.iter().map(|r| r.0).max() {
                Some(1500..) => 4,
                Some(1000..) => 3,
                Some(700..) => 2,
                Some(_) => 1,
                None => 0,
            })
        });
        let mut results = groups
            .into_iter()
            .flat_map(|(rows, _)| rows.into_iter().map(|(_, item)| item))
            .collect::<Vec<_>>();
        contents.sort_by_key(|(index, _)| *index);
        results.extend(contents.into_iter().take(10).map(|(_, item)| item));
        results
    }
}

impl Item {
    pub(super) fn palette_metadata(&self) -> bool {
        matches!(self.action, Act::Open(_) | Act::HostThread(..))
            && !["Project: ", "Environment: ", "ID or link: "]
                .iter()
                .any(|prefix| self.hint.starts_with(prefix))
    }

    pub(super) fn palette_host(&self) -> Option<EntityId> {
        match self.action {
            Act::HostProject(id, _) | Act::HostThread(id, _) | Act::HostMatch(id, _) => Some(id),
            _ => None,
        }
    }

    pub(super) fn palette_owner<'a>(
        &self,
        active: &'a Workspace,
        cx: &'a App,
    ) -> Option<&'a Workspace> {
        let Some(id) = self.palette_host() else {
            return Some(active);
        };
        active
            .other_hosts(cx)
            .into_iter()
            .find_map(|(host, owner)| (host == id).then_some(owner))
    }

    pub(super) fn palette_thread<'a>(&self, owner: &'a Workspace) -> Option<&'a Thread> {
        let id = match &self.action {
            Act::Open(id) | Act::HostThread(_, id) => *id,
            Act::OpenMatch(hit) | Act::HostMatch(_, hit) => hit.thread,
            _ => return None,
        };
        owner.state.threads.iter().find(|t| t.id == id)
    }
}

impl Workspace {
    pub(super) fn palette_conversation(
        &self,
        t: &Thread,
        item: &Item,
        query: &str,
        cx: &App,
    ) -> Div {
        let muted = self.dim().opacity(0.72);
        let title = div()
            .min_w_0()
            .truncate()
            .child(broadcast::label(t.title.clone(), cx));
        let body = col().min_w_0().flex_shrink(1.);
        let detail = row()
            .min_w_0()
            .gap(px(4.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(muted);
        if let Act::OpenMatch(hit) | Act::HostMatch(_, hit) = &item.action {
            let user = matches!(hit.role, api::Role::User);
            return body
                .child(
                    row().gap(px(6.)).child(title).child(
                        small()
                            .truncate()
                            .text_color(muted)
                            .child(item.hint.clone()),
                    ),
                )
                .child(
                    detail
                        .child(
                            div()
                                .flex_none()
                                .text_color(if user { rgb(0x6098ff) } else { rgb(0x06d6a0) })
                                .child(if user { "You:" } else { "Agent:" }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(self.search_snippet(hit, query, cx)),
                        ),
                );
        }
        if item.hint.starts_with("ID or link: ") {
            return body
                .child(
                    row().gap(px(6.)).child(title).child(
                        small()
                            .truncate()
                            .text_color(muted)
                            .child(self.project_name(t.project)),
                    ),
                )
                .child(detail.child(div().min_w_0().truncate().child(item.hint.clone())));
        }
        if let Some((kind, value)) = item
            .hint
            .split_once(": ")
            .filter(|(kind, _)| matches!(*kind, "Project" | "Environment"))
        {
            let extra = if kind == "Environment" {
                self.project_name(t.project)
            } else if self.client.remote {
                self.desktop_host_name(cx)
            } else {
                self.localized("Local").to_owned()
            };
            return body
                .child(
                    row()
                        .min_w_0()
                        .gap(px(6.))
                        .child(title)
                        .child(small().truncate().text_color(muted).child(extra)),
                )
                .child(
                    detail.child(format!("{kind}:")).child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.fg())
                            .child(value.to_owned()),
                    ),
                );
        }
        let location_label: SharedString = if self.client.remote {
            format!("· {}", self.desktop_host_name(cx)).into()
        } else {
            let loc = self.localized("Local");
            if loc == "Local" {
                SharedString::new_static("· Local")
            } else {
                format!("· {loc}").into()
            }
        };
        let branch = self.thread_branch(t);
        body.child(title).child(
            detail
                .h(px(18.))
                .when(t.project.is_some(), |s| {
                    s.child(self.project_badge_at(t.project, 12.))
                })
                .child(div().min_w_0().truncate().child(item.hint.clone()))
                .child(div().flex_none().child(location_label))
                .when_some(branch, |s, name| {
                    let worktree = self
                        .state
                        .projects
                        .iter()
                        .any(|p| Some(p.id) == t.project && p.path != t.cwd);
                    s.child("·")
                        .child(
                            icon(if worktree { "folder-git-2" } else { "folder" })
                                .size(px(12.))
                                .flex_none(),
                        )
                        .child(layout::branch_label(name.to_owned()).flex_initial())
                })
                .child("·")
                .child(
                    provider_icon(self.driver_for(&t.selection.provider))
                        .size(px(12.))
                        .flex_none()
                        .text_color(muted),
                )
                .when(
                    item.palette_host().is_none() && self.selected == Some(t.id),
                    |s| s.child("·").child(self.tr("Current thread")),
                ),
        )
    }
}
