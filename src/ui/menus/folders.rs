use super::*;
use gpui_kit::component::{VirtualListScrollHandle, v_virtual_list};
use std::rc::Rc;
use unicode_normalization::UnicodeNormalization;

#[derive(Default)]
pub(in crate::ui) struct ProjectSources {
    pub(in crate::ui) root: Option<PathBuf>,
    pub(in crate::ui) github: Option<String>,
    pub(in crate::ui) github_unknown: bool,
    pub(in crate::ui) source_filter: String,
    pub(in crate::ui) hosts: Vec<EntityId>,
    pub(in crate::ui) notice: Option<ProjectNotice>,
    failures: Vec<ProjectFailure>,
}

pub(in crate::ui) struct ProjectNotice {
    pub(in crate::ui) title: String,
    pub(in crate::ui) detail: String,
    pub(in crate::ui) success: bool,
    _expiry: Option<Task<()>>,
}

struct ProjectFailure {
    id: Id,
    title: &'static str,
    message: String,
    copied: Option<Task<()>>,
}

impl ProjectSources {
    pub(super) fn filter(candidates: Vec<(Item, &'static str)>, query: &str) -> Vec<Item> {
        let text = settings::normalized(query);
        // The actions-only shortcut excludes the Sources group.
        if text.starts_with('>') {
            return Vec::new();
        }
        let query = PaletteQuery::new(&text);
        let mut results = Vec::new();
        for typos in [false, true] {
            for (item, aliases) in &candidates {
                let title = settings::normalized(&item.title);
                let mut terms = vec![aliases.to_string()];
                if matches!(item.action, Act::HostAdd(_)) {
                    terms.push(settings::normalized(&item.hint));
                }
                if let Some(score) = query.score(&title, &terms, typos) {
                    // A title prefix wins a tie with an alias, e.g. "git"
                    // in GitHub repository and New project's "git init".
                    results.push(((score, title.starts_with(&text)), item));
                }
            }
            if !results.is_empty() {
                break;
            }
        }
        results.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        results.into_iter().map(|(_, item)| item.clone()).collect()
    }

    pub(super) fn github_available(&self) -> bool {
        self.github_unknown || self.github.is_some()
    }

    fn push_failure(&mut self, title: &'static str, message: String) -> Id {
        if let Some(previous) = self.failures.last_mut() {
            previous.copied = None;
        }
        if self.failures.len() == 3 {
            self.failures.remove(0);
        }
        let id = Id::new_v4();
        self.failures.push(ProjectFailure {
            id,
            title,
            message,
            copied: None,
        });
        id
    }
}

impl Workspace {
    pub(in crate::ui) fn project_submission_pending(&self) -> bool {
        self.folders.submitting.is_some()
    }

    pub(in crate::ui) fn can_open_projects(&self) -> bool {
        self.writable_host() && self.has_scope(g3_server::transport::pairing::Scope::Read)
    }

    pub(in crate::ui) fn can_create_projects(&self) -> bool {
        use g3_server::transport::pairing::Scope;
        self.can_open_projects() && self.has_scope(Scope::Write) && self.has_scope(Scope::Git)
    }

    pub(in crate::ui) fn can_add_project_anywhere(&self, cx: &App) -> bool {
        self.can_open_projects()
            || self
                .other_hosts(cx)
                .iter()
                .any(|(_, host)| host.can_open_projects())
    }

    pub(in crate::ui) fn git_action_failure(&mut self, error: &str, cx: &mut Context<Self>) {
        // Git failures stay visible for copying until dismissed.
        self.project_sources
            .push_failure("Action failed", error.into());
        cx.notify();
    }

    pub(in crate::ui) fn tracked_folder_failure(&mut self, error: String, cx: &mut Context<Self>) {
        self.project_notice("Failed to add folder", error, cx);
    }

    fn project_notice(&mut self, title: &'static str, error: String, cx: &mut Context<Self>) {
        let id = self.project_sources.push_failure(title, error);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(5))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.project_sources
                    .failures
                    .retain(|failure| failure.id != id);
                cx.notify();
            });
        })
        .detach();
    }
}

pub(super) struct FolderControls {
    pub(super) back: FocusHandle,
    submit: FocusHandle,
    pub(super) chooser: FocusHandle,
    pub(super) name_option: usize,
}

enum PublishTarget {
    Account(String),
    Unknown,
}

struct FolderRecovery {
    thread: Id,
    project: Option<Id>,
    previous: PathBuf,
}

#[derive(Default)]
pub(in crate::ui) struct FolderBrowser {
    recovery: Option<FolderRecovery>,
    pub(in crate::ui) shared_link: Option<prompt_links::Link>,
    directory: String,
    leaf: String,
    pub(super) origin: Option<String>,
    repository_input: Option<String>,
    repository: Option<String>,
    lookup: Option<u64>,
    publish: Option<PublishTarget>,
    pinned: String,
    cwd: Option<PathBuf>,
    loading: Option<u64>,
    submitting: Option<u64>,
    submit_on_load: bool,
    pub(super) controls: Option<FolderControls>,
    entries: Option<Vec<String>>,
    rows: Rc<Vec<String>>,
    exact: Option<String>,
    scroll: ScrollHandle,
    viewport: Option<Size<Pixels>>,
    restore_hover: bool,
    sizes: Rc<Vec<Size<Pixels>>>,
    error: Option<String>,
    pub(super) palette_query: bool,
    picker: Option<Id>,
    pub(super) footer_focus: Option<FocusHandle>,
}

fn anchored_path(path: &str) -> bool {
    let path = path.trim();
    path.starts_with('/') || path.starts_with("~/") || relative_path(path)
}

fn relative_path(path: &str) -> bool {
    ["./", "../", ".\\", "..\\"]
        .iter()
        .any(|p| path.starts_with(p))
}

// A backslash in an absolute Unix path belongs to the filename.
fn browse_separator(path: &str) -> impl Fn(char) -> bool + use<> {
    let absolute = path.starts_with('/');
    move |ch| ch == '/' || (!absolute && ch == '\\')
}

fn normalized(text: &str) -> String {
    text.nfc().collect()
}

// Measure the shaped name before adding the ellipsis. Summing individual
// character widths loses kerning and can hide another letter on a long path.
fn folder_label(name: &str, width: Pixels, window: &Window) -> Div {
    use unicode_segmentation::UnicodeSegmentation;

    if width <= px(0.) || name.contains(['\n', '\r']) {
        return div().truncate().child(name.to_owned());
    }
    let style = window.text_style();
    let size = style.font_size.to_pixels(window.rem_size());
    let shape = |text: SharedString| {
        let run = style.to_run(text.len());
        window.text_system().shape_line(text, size, &[run], None)
    };
    let line = shape(name.to_owned().into());
    let label = if line.width > width {
        let available = width - shape("…".into()).width;
        let limit = line.index_for_x(available).unwrap_or(name.len());
        let end = name
            .grapheme_indices(true)
            .take_while(|(i, _)| *i <= limit)
            .last()
            .map_or(0, |(i, _)| i);
        format!("{}…", &name[..end]).into()
    } else {
        line.text
    };
    div().overflow_hidden().whitespace_nowrap().child(label)
}

fn retain_common_prefix(prefix: &mut String, other: impl Iterator<Item = char>) {
    let bytes = prefix
        .chars()
        .zip(other)
        .take_while(|(left, right)| left.to_lowercase().eq(right.to_lowercase()))
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    prefix.truncate(bytes);
}

impl FolderBrowser {
    const HEADING: f32 = 36.;
    const SUMMARY: f32 = 84.;

    // The heading scrolls with the directory rows. Include both in the list
    // measurements so that dragging the thumb and using the arrows agree.
    fn reveal(&self, index: usize) {
        let scroll = &self.scroll;
        if index + 1 == self.rows.len() && index > 0 {
            // Choose the final rows before layout, then stay at the bottom
            // if wrapping the footer changes the viewport during layout.
            scroll.set_offset(point(px(0.), -scroll.max_offset().y));
            scroll.scroll_to_bottom();
            return;
        }
        let y = -unscale_px(scroll.offset().y);
        let viewport = unscale_px(scroll.bounds().size.height);
        let start = FolderBrowser::HEADING + 32. * index as f32;
        let margin = 24_f32.min(((viewport - 32.) / 2.).max(0.));
        let offset = if index == 0 {
            0.
        } else if start < y + margin {
            start - margin
        } else if start + 32. > y + viewport - margin {
            start + 32. + margin - viewport
        } else {
            return;
        };
        scroll.set_offset(point(
            px(0.),
            -px(offset).clamp(px(0.), scroll.max_offset().y),
        ));
    }

    fn resolve(&self, path: &str) -> Option<String> {
        let path = path.trim();
        if path.starts_with('/') || path.starts_with("~/") {
            Some(path.to_owned())
        } else if relative_path(path) {
            Some(self.cwd.as_ref()?.join(path).to_string_lossy().into_owned())
        } else {
            None
        }
    }

    fn parent(&self) -> Option<String> {
        // An unresolved relative path shows only the explanation. It has no
        // parent row for the arrow keys, Enter or Tab to select.
        if self.cwd.is_none() && relative_path(&self.directory) {
            return None;
        }
        let directory = self
            .directory
            .trim_end_matches(browse_separator(&self.directory));
        let index = directory.rfind(browse_separator(directory))?;
        let parent = &directory[..=index];
        // Absolute Unix paths are rebuilt from their segments when going
        // up. Keep the user's spelling in the input and in ~/ or ./ paths.
        if parent.starts_with('/') && parent.contains("//") {
            let mut path = String::from("/");
            for part in parent.split('/').filter(|part| !part.is_empty()) {
                path.push_str(part);
                path.push('/');
            }
            return Some(path);
        }
        Some(parent.into())
    }

    fn page(&self, up: bool) {
        // Keyboard paging excludes the two 24 px scroll margins and keeps
        // one eighth of the remaining rows in view, like the desktop picker.
        let scroll = &self.scroll;
        let height = scroll.bounds().size.height;
        let step = ((height - px(48.)) * 0.875).round().max(px(1.));
        let offset = scroll.offset().y + if up { step } else { -step };
        scroll.set_offset(point(px(0.), offset.clamp(-scroll.max_offset().y, px(0.))));
    }

    fn filter(&mut self) {
        let query = normalized(&self.leaf);
        let typed = self.leaf.to_lowercase();
        let filter = if self.leaf == self.pinned {
            String::new()
        } else {
            query.to_lowercase()
        };
        let mut rows = Vec::new();
        self.exact = None;
        if self.parent().is_some() {
            rows.push("..".to_owned());
        }
        if let Some(entries) = &self.entries {
            let mut equivalents = Vec::new();
            for entry in entries {
                if entry.starts_with('.') && !filter.starts_with('.') {
                    continue;
                }
                if query.is_empty() {
                    rows.push(entry.clone());
                    continue;
                }
                let name = normalized(entry);
                if name == query {
                    equivalents.push(entry);
                }
                if filter.is_empty() {
                    rows.push(entry.clone());
                } else if entry.to_lowercase().starts_with(&typed)
                    || name.to_lowercase().starts_with(&filter)
                {
                    // Preserve the server's alphabetical directory ordering.
                    rows.push(entry.clone());
                }
            }
            self.exact = match equivalents.as_slice() {
                [one] => Some((*one).clone()),
                _ => equivalents
                    .into_iter()
                    .find(|name| **name == self.leaf)
                    .cloned(),
            };
        }
        let mut sizes = vec![size(px(0.), px(32.)); rows.len() + 2];
        sizes[0].height = px(FolderBrowser::HEADING);
        sizes[rows.len() + 1].height = px(8.);
        self.sizes = Rc::new(sizes);
        self.rows = Rc::new(rows);
    }

    fn first_prefix_match(&self) -> Option<usize> {
        if self.leaf.is_empty() {
            return None;
        }
        let typed = self.leaf.to_lowercase();
        let prefix = normalized(&self.leaf).to_lowercase();
        self.rows.iter().position(|name| {
            name != ".."
                && (name.to_lowercase().starts_with(&typed)
                    || normalized(name).to_lowercase().starts_with(&prefix))
        })
    }

    fn needs_creation(&self) -> bool {
        self.entries.is_none() || (!self.leaf.is_empty() && self.exact.is_none())
    }

    fn completion(&self) -> Option<(String, bool)> {
        let typed = self.leaf.to_lowercase();
        let prefix = normalized(&self.leaf).to_lowercase();
        let mut matches = self.rows.iter().filter(|name| {
            *name != ".."
                && (name.to_lowercase().starts_with(&typed)
                    || normalized(name).to_lowercase().starts_with(&prefix))
        });
        let first = matches.next()?;
        let mut spelling = first.clone();
        let mut composed = normalized(first);
        let mut complete = true;
        for other in matches {
            complete = false;
            retain_common_prefix(&mut spelling, other.chars());
            retain_common_prefix(&mut composed, other.nfc());
        }
        if complete {
            return Some((first.clone(), true));
        }
        // Keep the actual spelling when possible. Mixed NFC and decomposed
        // names may have a longer prefix in their composed forms.
        [(spelling, typed), (composed, prefix)]
            .into_iter()
            .find_map(|(name, filter)| {
                let lower = name.to_lowercase();
                (lower.starts_with(&filter) && lower.len() > filter.len()).then_some((name, false))
            })
    }
}

fn github_owner(owner: &str, allow_underscore: bool) -> bool {
    owner.len() <= 39
        && owner
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && owner
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || (allow_underscore && c == b'_'))
}

const INVALID_CLONE_URL_HELP: &str = "Enter an HTTPS, HTTP, SSH, or file:// Git repository URL, or a local path starting with / or ~/.";

fn is_valid_clone_source(source: &str) -> bool {
    let source = source.trim();
    if source.is_empty() || source.chars().any(char::is_control) || source.contains("::") {
        return false;
    }
    if source.starts_with('/') || source.starts_with("~/") {
        return true;
    }
    if source.chars().any(char::is_whitespace) {
        return false;
    }
    if let Some(rest) = source.strip_prefix("git@") {
        return rest.split_once(':').is_some_and(|(host, path)| {
            !host.is_empty() && !host.contains('/') && !path.is_empty()
        });
    }
    let Ok(url) = url::Url::parse(source) else {
        return false;
    };
    match url.scheme() {
        "https" | "http" | "ssh" => url.host_str().is_some_and(|h| !h.is_empty()),
        "file" => !url.path().is_empty(),
        _ => false,
    }
}

// The confirmation view keeps the pasted text as the title. Only the URL
// in its second line and the suggested directory use the resolved remote.
fn clone_remote(input: &str) -> String {
    let input = input.trim();
    if let Some((owner, repo)) = input.split_once('/')
        && github_owner(owner, false)
        && !repo.is_empty()
        && repo
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        let suffix = if repo.ends_with(".git") { "" } else { ".git" };
        return format!("https://github.com/{owner}/{repo}{suffix}");
    }
    let Ok(mut url) = url::Url::parse(input) else {
        return input.into();
    };
    if url.scheme() == "file" {
        if !input.chars().any(char::is_control)
            && !input.contains("::")
            && let Ok(path) = url.to_file_path()
            && let Some(path) = path.to_str()
            && anchored_path(path)
        {
            return path.to_owned();
        }
        return input.into();
    }
    if !matches!(url.scheme(), "https" | "http")
        || input.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return input.into();
    }
    let host = url.host_str().unwrap_or_default();
    let has = |name| host.split('.').any(|s| s == name);
    let path = url.path();
    let parts: Vec<_> = path.trim_start_matches('/').split('/').collect();
    let count = if has("github")
        || host.ends_with(".ghe.com")
        || has("gitcafe")
        || matches!(host, "git.cafe" | "staging.git.cafe")
    {
        matches!(parts.as_slice(), [_, _, "tree" | "blob", name, ..] if !name.is_empty())
            .then_some(2)
    } else if has("bitbucket") {
        matches!(parts.as_slice(), [_, _, "src", name, ..] if !name.is_empty()).then_some(2)
    } else if host == "codeberg.org" || has("forgejo") || has("gitea") {
        parts.windows(3).enumerate().find_map(|(i, route)| {
            (i >= 2
                && matches!(route, ["src", "branch" | "tag" | "commit", name] if !name.is_empty())
                && !path.trim_end_matches('/').ends_with(".git"))
            .then_some(i)
        })
    } else if has("gitlab") || !path.trim_end_matches('/').ends_with(".git") {
        parts
            .iter()
            .position(|s| *s == "-")
            .filter(|&i| i >= 2 && i + 1 < parts.len())
    } else {
        None
    };
    let Some(n) = count else {
        return input.into();
    };
    let repo = parts[..n].join("/");
    url.set_path(&repo);
    url.set_query(None);
    url.set_fragment(None);
    url.into()
}

// The destination page is a preview. Only the server can resolve a local
// source or decide which transports it accepts when the user clicks Clone.
fn clone_path(source: &str, by_host: bool) -> String {
    let source = source.trim();
    let local = anchored_path(source);
    let scheme = source.split_once("://");
    let scp = scheme.is_none()
        && !local
        && source.split_once(':').is_some_and(|(host, path)| {
            host.len() > 1 && !host.contains(['/', '\\']) && !path.starts_with(':')
        });
    let (host, path) = if let Some((_, addr)) = scheme {
        addr.split_once('/').unwrap_or((addr, ""))
    } else if scp {
        source.split_once(':').unwrap()
    } else {
        ("", source)
    };
    let ssh = scp || matches!(scheme, Some(("ssh", _)));
    let path = if local {
        path
    } else if ssh {
        path.split('?').next().unwrap_or_default()
    } else {
        path.split(['?', '#']).next().unwrap_or_default()
    };
    if by_host
        && !matches!(scheme, Some(("file", _)))
        && let Some(relative) = host_clone_path(host, path, scp)
    {
        return relative;
    }
    // Flat suggestions keep URI escapes and the literal # in SSH paths.
    let name = path
        .rsplit(['/', '\\', ':'])
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("");
    let name = name.strip_suffix(".git").unwrap_or(name);
    if matches!(name, "." | "..") || name.chars().any(char::is_control) {
        return String::new();
    }
    name.to_owned()
}

fn host_clone_path(host: &str, path: &str, scp: bool) -> Option<String> {
    let host = host.rsplit('@').next()?.split(':').next()?;
    if host.is_empty() || host.contains(['[', ']']) {
        return None;
    }
    let decoded = if scp {
        std::borrow::Cow::Borrowed(path)
    } else {
        percent_encoding::percent_decode_str(path)
            .decode_utf8()
            .ok()?
    };
    let mut parts = vec![host];
    parts.extend(decoded.split('/').filter(|s| !s.is_empty()));
    if parts.len() < 2 {
        return None;
    }
    let name = parts.last_mut()?;
    *name = name.strip_suffix(".git").unwrap_or(name);
    if parts.iter().any(|s| {
        matches!(*s, "" | "." | "..")
            || s.contains([':', '\\', '*', '?', '"', '<', '>', '|'])
            || s.ends_with([' ', '.'])
            || s.chars().any(char::is_control)
    }) {
        return None;
    }
    Some(parts.join("/"))
}

impl Workspace {
    pub(super) fn project_root(&self) -> String {
        let setting = self.preference("project-root", "").trim();
        if setting.is_empty() || setting == "~" {
            return "~/".into();
        }
        let prefix = if anchored_path(setting) { "" } else { "~/" };
        format!("{prefix}{}/", setting.trim_end_matches('/'))
    }

    pub(super) fn start_folders(&mut self, path: &str, origin: Option<String>) {
        let cwd = self
            .current()
            .and_then(|t| t.project)
            .and_then(|id| self.state.projects.iter().find(|p| p.id == id))
            .map(|p| p.path.clone());
        let pinned = if origin.is_some() {
            path.rsplit('/').next().unwrap_or("").to_owned()
        } else {
            String::new()
        };
        self.folders = FolderBrowser {
            origin,
            pinned,
            cwd,
            ..Default::default()
        };
        self.browse_path(path);
    }

    fn missing_root(&self, t: &Thread) -> Option<Id> {
        t.project.filter(|id| {
            self.state
                .projects
                .iter()
                .any(|p| p.id == *id && p.path == t.cwd)
        })
    }

    fn can_recover_folder(&self, t: &Thread) -> bool {
        self.selected == Some(t.id)
            && self.status.missing
            && self.writable_host()
            && self.has_scope(g3_server::transport::pairing::Scope::Read)
            && !t.has_live_provider()
            && !t.side_chat
            && t.delegation.is_none()
            && !t.conversation_locked()
            && t.section != Section::Archived
    }

    pub(in crate::ui) fn can_leave_missing(&self, t: &Thread) -> bool {
        self.can_recover_folder(t) && !t.unsent && self.state.scratch_workspace_root.is_some()
    }

    pub(in crate::ui) fn replacement_folder_label(&self, t: &Thread) -> Option<&'static str> {
        if !self.can_recover_folder(t) {
            return None;
        }
        if self.missing_root(t).is_some() {
            self.has_scope(g3_server::transport::pairing::Scope::Settings)
                .then_some("Change project folder")
        } else {
            Some("Choose folder")
        }
    }

    pub(in crate::ui) fn choose_replacement_folder(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self
            .current()
            .filter(|t| t.id == id && self.replacement_folder_label(t).is_some())
        else {
            return;
        };
        let recovery = FolderRecovery {
            thread: id,
            project: self.missing_root(t),
            previous: t.cwd.clone(),
        };
        self.show_menu(Menu::Field(Field::Project), window, cx);
        self.folders.recovery = Some(recovery);
        self.query.update(cx, |q, cx| {
            q.set_placeholder("Choose a workspace folder", window, cx)
        });
        cx.notify();
    }

    pub(in crate::ui) fn toggle_publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu != Some(Menu::Field(Field::Create)) || self.folders.submitting.is_some() {
            return;
        }
        if self.folders.publish.take().is_none() && self.offer_github() {
            self.folders.publish = Some(match &self.project_sources.github {
                Some(owner) => PublishTarget::Account(owner.clone()),
                None => PublishTarget::Unknown,
            });
        }
        self.query.update(cx, |q, cx| q.focus(window, cx));
        cx.notify();
    }

    pub(super) fn publishes(&self) -> bool {
        self.offer_github() && self.folders.publish.is_some()
    }

    pub(super) fn create_named_project(&mut self, name: String, cx: &mut Context<Self>) {
        if self.folders.submitting.is_some() {
            return;
        }
        if !self.can_create_projects() {
            self.temporary_notice("This environment cannot create projects.".into(), cx);
            return;
        }
        if !self.offer_github() {
            self.folders.publish = None;
        }
        let publish = match &self.folders.publish {
            Some(PublishTarget::Unknown) => {
                self.project_notice(
                    "Failed to create project",
                    "Sign in to GitHub and reopen New project to confirm the destination.".into(),
                    cx,
                );
                cx.notify();
                return;
            }
            Some(PublishTarget::Account(owner))
                if self.project_sources.github.as_ref() == Some(owner) =>
            {
                Some(owner.clone())
            }
            Some(PublishTarget::Account(_)) => {
                self.folders.publish = None;
                self.temporary_notice(
                    "The GitHub account changed. Confirm where to publish.".into(),
                    cx,
                );
                return;
            }
            None => None,
        };
        let request = Request::CreateProject {
            name,
            origin: None,
            publish,
        };
        match self.client.send(request) {
            Ok(serial) => self.folders.submitting = Some(serial),
            Err(error) => self.toast = Some(error.to_string()),
        }
        cx.notify();
    }

    pub(in crate::ui) fn clone_destination(
        &mut self,
        value: String,
        github: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if github {
            if value.ends_with('/') && github_owner(value.trim_end_matches('/'), true) {
                self.project_notice(
                    "Repository name incomplete",
                    "Enter the full owner/repository name.".into(),
                    cx,
                );
                cx.notify();
                return;
            }
            if self.folders.lookup.is_none() {
                self.folders.error = None;
                match self.client.send(Request::GithubRepository(value)) {
                    Ok(serial) => self.folders.lookup = Some(serial),
                    Err(error) => self.folders.error = Some(error.to_string()),
                }
                cx.notify();
            }
            return;
        }
        let value = value.trim().to_owned();
        let url = clone_remote(&value);
        if !is_valid_clone_source(&url) {
            self.project_notice("Invalid repository URL", INVALID_CLONE_URL_HELP.into(), cx);
            cx.notify();
            return;
        }
        let relative = clone_path(&url, self.pref_on("clone-into-host", false));
        let target = format!("{}{relative}", self.project_root());
        self.menu = Some(Menu::Field(Field::Project));
        self.start_folders(&target, Some(url));
        self.folders.repository_input = Some(value);
        self.query.update(cx, |q, cx| {
            q.set_value(target, window, cx);
            q.set_scroll_offset(point(px(-1_000_000.), px(0.)), cx);
            q.set_placeholder("Choose a destination path", window, cx);
            q.focus(window, cx);
        });
        cx.notify();
    }

    pub(in crate::ui) fn folder_input(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.folders.recovery.is_none()
            && path.is_empty()
            && ((self.menu == Some(Menu::Field(Field::Project)) && self.folders.origin.is_none())
                || self.menu == Some(Menu::Palette) && self.folders.palette_query)
        {
            if self.back_menu.is_empty() {
                self.folders = FolderBrowser::default();
                self.menu = Some(Menu::Palette);
                self.cursor = usize::MAX;
            } else {
                self.act(Act::MenuBack, window, cx);
            }
            return;
        }
        match self.menu {
            Some(Menu::Palette) if self.folders.palette_query && anchored_path(path) => {
                self.folders.palette_query = false;
                self.menu = Some(Menu::Field(Field::Project));
                self.browse_path(path);
            }
            Some(Menu::Field(Field::Project))
                if !anchored_path(path)
                    && self.folders.origin.is_none()
                    && self.folders.recovery.is_none()
                    && self.back_menu.is_empty() =>
            {
                // Editing away a path prefix in the root palette returns to
                // command search. Inside Add project -> Local folder, stay scoped.
                self.folders.palette_query = true;
                self.menu = Some(Menu::Palette);
            }
            Some(Menu::Field(Field::Project)) => self.browse_path(path),
            Some(menu @ (Menu::Palette | Menu::AddProject))
                if self.can_open_projects() && anchored_path(path) =>
            {
                // A path typed into the main palette changes its contents in
                // place. Only Sources adds a Back button and a focus stop.
                if menu == Menu::AddProject {
                    self.back_menu.push((menu, String::new()));
                }
                self.menu = Some(Menu::Field(Field::Project));
                self.start_folders(path, None);
            }
            Some(Menu::Field(Field::Clone(_))) => {
                self.folders.error = None;
                self.folders.lookup = None;
            }
            _ => {}
        }
    }

    fn browse_path(&mut self, path: &str) {
        self.cursor = usize::MAX;
        let folders = &mut self.folders;
        folders.submit_on_load = false;
        let path = path.trim();
        // Preserve what the user typed in the input until they navigate.
        let root;
        let path = if !cfg!(windows) && path.starts_with("//") {
            root = format!("/{}", path.trim_start_matches('/'));
            &root
        } else {
            path
        };
        let split = path.rfind(browse_separator(path)).map_or(0, |i| i + 1);
        let (directory, leaf) = path.split_at(split);
        folders.leaf = leaf.into();
        if folders.directory != directory || folders.error.is_some() || directory.is_empty() {
            // Editing only the leaf keeps the current position. A different
            // directory always starts at its heading.
            folders.scroll = ScrollHandle::new();
            folders.directory = directory.into();
            folders.error = None;
            folders.entries = None;
            folders.loading = None;
            match folders.resolve(directory) {
                Some(full) => match self.client.send(Request::BrowseFolders(full)) {
                    Ok(serial) => folders.loading = Some(serial),
                    Err(error) => folders.error = Some(error.to_string()),
                },
                None if directory.starts_with('.') => {
                    folders.error = Some("Relative paths require an active project.".into())
                }
                None if path.is_empty() && folders.origin.is_some() => {}
                None => folders.error = Some("Enter a folder path starting with ~/ or /.".into()),
            }
        }
        folders.filter();
    }

    fn set_path(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.folder_input(&path, window, cx);
        self.query.update(cx, |q, cx| {
            q.set_value(path, window, cx);
            // InputState normally reveals the start after set_value. Paths are
            // edited at the end, including after pasting a long absolute path.
            q.set_scroll_offset(point(px(-1_000_000.), px(0.)), cx);
            q.focus(window, cx);
        });
        cx.notify();
    }

    // Both Ctrl+V and the edit menu dispatch Paste. Only a complete path
    // after a directory separator, or a quoted path at the end of the
    // field, replaces the whole value. Other edits belong at the caret.
    pub(super) fn paste_folder_path(
        &mut self,
        _: &kit::component::input::Paste,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.query.read(cx);
        let selection = input.selected_range();
        let value = input.value();
        if selection.end != value.len() {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
            return;
        };
        let quoted = text.starts_with(['\'', '"']);
        let pasted = if quoted { text.trim_end() } else { &text };
        let append_to_folder = selection.is_empty() && value.ends_with(['/', '\\']);
        if !quoted && (selection.start != 0 && !append_to_folder || pasted.len() < 2) {
            return;
        }
        let path = if quoted || pasted.contains('\\') {
            shlex::split(pasted)
                .filter(|parts| parts.len() == 1)
                .and_then(|mut parts| parts.pop())
                .unwrap_or_else(|| pasted.into())
        } else {
            pasted.into()
        };
        if !path.starts_with('/') && !path.starts_with("~/") {
            return;
        }
        // Only rewritten paths are navigation. A literal paste into a
        // blank or fully selected field keeps the editor's undo history.
        if selection.start == 0 && path == text {
            return;
        }
        self.menu_navigated = false;
        self.set_path(path, window, cx);
        cx.stop_propagation();
    }

    fn enter_folder(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let folders = &self.folders;
        if folders.submitting.is_some() {
            return;
        }
        let mut path = if name == ".." {
            let Some(parent) = folders.parent() else {
                return;
            };
            parent
        } else {
            let separator =
                if !folders.directory.starts_with('/') && folders.directory.contains('\\') {
                    '\\'
                } else {
                    '/'
                };
            format!("{}{name}{separator}", folders.directory)
        };
        if name != folders.pinned {
            path.push_str(&folders.pinned);
        }
        self.set_path(path, window, cx);
    }

    pub(in crate::ui) fn folder_key(
        &mut self,
        key: &str,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.query_menu_key(key, window, cx) {
            return true;
        }
        let shift = window.modifiers().shift;
        if self
            .folders
            .footer_focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window))
        {
            if key == "tab" {
                self.folder_tab(shift, window, cx);
                return true;
            }
            if matches!(key, "up" | "down") {
                self.query.update(cx, |q, cx| q.focus(window, cx));
            } else {
                return matches!(key, "enter" | "space" | "home" | "end");
            }
        }
        if self.focus.is_focused(window) && self.folders.scroll.max_offset().y > px(1.) {
            // A scrollbar press leaves focus between Add and the list.
            if key == "tab" {
                if shift {
                    self.folder_tab(false, window, cx);
                } else {
                    self.area_focus.navigation["project-results"].focus(window, cx);
                }
                return true;
            }
            if matches!(key, "enter" | "space") {
                return true;
            }
        }
        if self.area_focus.navigation["project-results"].is_focused(window) {
            if key == "tab" {
                self.folder_tab(shift, window, cx);
                return true;
            }
            if matches!(key, "pageup" | "pagedown" | "space") && !primary && !window.modifiers().alt
            {
                self.folders
                    .page(key == "pageup" || key == "space" && shift);
                cx.notify();
                return true;
            }
        }
        if let Some(buttons) = &self.folders.controls {
            let submit = buttons.submit.is_focused(window);
            let chooser = buttons.chooser.is_focused(window);
            let back = buttons.back.is_focused(window);
            if chooser && matches!(key, "up" | "down") {
                self.query.update(cx, |q, cx| q.focus(window, cx));
            } else if submit || chooser || back {
                match key {
                    "enter" | "space" if submit => self.submit_folder(cx),
                    "enter" | "space" if chooser => self.pick_project_path(window, cx),
                    "enter" | "space" => {
                        self.pop_palette(Menu::Field(Field::Project), true, window, cx)
                    }
                    "tab" => self.folder_tab(shift, window, cx),
                    "up" | "down" => {}
                    _ => return false,
                }
                return true;
            }
        }
        let count = self.folders.rows.len();
        match key {
            "tab" if shift => self.folder_tab(true, window, cx),
            "home" | "end" | "up" | "down" if count > 0 => {
                self.menu_navigated = true;
                let previously_unselected = self.cursor >= count;
                self.cursor = if key == "home" {
                    0
                } else if key == "end" {
                    count - 1
                } else if previously_unselected {
                    if key == "up" { count - 1 } else { 0 }
                } else if (key == "up" && self.cursor == 0)
                    || (key == "down" && self.cursor + 1 == count)
                {
                    usize::MAX
                } else if key == "up" {
                    self.cursor - 1
                } else {
                    self.cursor + 1
                };
                if self.cursor < count {
                    self.folders.reveal(self.cursor);
                    // Selecting a directory adds Enter / Select to the footer.
                    // In short windows that can take a row away from the list.
                    if previously_unselected && window.viewport_size().width < px(640.) {
                        cx.on_next_frame(window, |this, _, cx| {
                            if this.menu == Some(Menu::Field(Field::Project))
                                && this.folder_selected()
                            {
                                this.folders.reveal(this.cursor);
                                cx.notify();
                            }
                        });
                    }
                }
                cx.notify();
                if matches!(key, "home" | "end") {
                    // Home and End move both the highlight and the text caret.
                    return shift;
                }
            }
            "up" | "down" => {}
            "tab" | "enter" if !primary && self.cursor < count => {
                let name = self.folders.rows[self.cursor].clone();
                self.enter_folder(&name, window, cx);
            }
            "tab" => {
                if let Some((name, complete)) = self.folders.completion() {
                    if complete {
                        self.enter_folder(&name, window, cx);
                    } else if self.folders.pinned.is_empty() {
                        // A shared prefix keeps the same stretch of the path
                        // visible. Entering a unique match reveals its slash.
                        let prefix = format!("{}{name}", self.folders.directory);
                        self.browse_path(&prefix);
                        self.query.update(cx, |q, cx| {
                            let offset = q.scroll_offset();
                            q.set_value(prefix, window, cx);
                            q.set_scroll_offset(offset, cx);
                        });
                        cx.notify();
                    }
                } else if let Some(index) = self.folders.first_prefix_match() {
                    // Repeated Tab on an ambiguous prefix keeps focus in the
                    // path input and highlights the first matching candidate
                    // instead of moving focus onto Create & Add.
                    self.menu_navigated = true;
                    self.cursor = index;
                    self.folders.reveal(index);
                    cx.notify();
                } else if self.folders.loading.is_none() {
                    self.folder_tab(false, window, cx);
                }
            }
            "enter" => self.submit_folder(cx),
            _ => return false,
        }
        true
    }

    pub(super) fn palette_form_key(
        &mut self,
        menu: Menu,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.modifiers.control || key.modifiers.platform || key.modifiers.alt {
            return false;
        }
        if self.query_menu_key(&key.key, window, cx) {
            return true;
        }
        if key.key == "tab" {
            self.folder_tab(key.modifiers.shift, window, cx);
            return true;
        }
        let Some(buttons) = &self.folders.controls else {
            return false;
        };
        let submit = buttons.submit.is_focused(window);
        if !submit && !buttons.back.is_focused(window) {
            return false;
        }
        match key.key.as_str() {
            "enter" | "space" if submit => self.submit_field(window, cx),
            "enter" | "space" => self.pop_palette(menu, true, window, cx),
            "up" | "down" => {}
            _ => return false,
        }
        true
    }

    fn needs_writable_destination(&self) -> bool {
        let folders = &self.folders;
        folders.recovery.is_none()
            && folders.loading.is_none()
            && !self.can_create_projects()
            && (folders.origin.is_some() || folders.needs_creation())
    }

    fn can_submit_project_form(&self, menu: Menu, cx: &App) -> bool {
        self.folders.submitting.is_none()
            && match menu {
                Menu::Field(Field::Project) => {
                    !self.needs_writable_destination()
                        && self.folders.resolve(&self.folders.directory).is_some()
                }
                Menu::Field(Field::Create | Field::Clone(_)) => {
                    self.can_create_projects()
                        && self.folders.lookup.is_none()
                        && !self.query.read(cx).value().trim().is_empty()
                }
                _ => false,
            }
    }

    // Tab completes local paths first. Otherwise cycle through enabled controls.
    fn folder_tab(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu else { return };
        let can_submit = self.can_submit_project_form(menu, cx);
        let buttons = self.folders.controls.get_or_insert_with(|| FolderControls {
            back: cx.focus_handle(),
            submit: cx.focus_handle(),
            chooser: cx.focus_handle(),
            name_option: 0,
        });
        let input = self.query.read(cx).focus_handle(cx);
        let mut order = vec![&input];
        if can_submit && !matches!(menu, Menu::Field(Field::Project | Field::Clone(_))) {
            order.push(&buttons.submit);
        }
        let list = &self.area_focus.navigation["project-results"];
        let focus_results = match menu {
            Menu::Field(Field::Project) => self.folders.scroll.max_offset().y > px(1.),
            Menu::Palette
            | Menu::PaletteThread(..)
            | Menu::AddProject
            | Menu::ProjectHosts
            | Menu::Field(Field::Create) => {
                self.menu_scroll.max_offset().y > px(1.) && (!backwards || list.is_focused(window))
            }
            _ => false,
        };
        if focus_results {
            order.push(list);
        }
        if menu == Menu::Field(Field::Project) && !self.client.remote {
            order.push(&buttons.chooser);
        }
        let footer = order.len();
        if !self.back_menu.is_empty() {
            order.push(&buttons.back);
        }
        let current = order.iter().position(|f| f.is_focused(window)).unwrap_or(0);
        let next = if self
            .folders
            .footer_focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window))
        {
            // A click outside the controls leaves the tab order just after
            // Open in Files, before Back (or the input at the top level).
            if backwards {
                footer - 1
            } else {
                footer % order.len()
            }
        } else {
            (current + if backwards { order.len() - 1 } else { 1 }) % order.len()
        };
        if menu == Menu::Field(Field::Create) {
            // The name field remembers its option when tabbing away. The
            // scrollable options start with a separate empty highlight.
            if current == 0 {
                buttons.name_option = std::mem::take(&mut self.cursor);
            } else if next == 0 {
                self.cursor = std::mem::take(&mut buttons.name_option);
                if self.cursor == 1 {
                    self.menu_scroll.set_offset(Point::default());
                } else if self.cursor > 1 {
                    self.menu_scroll.scroll_to_bottom();
                }
            }
        }
        order[next].focus(window, cx);
        if next == 0 && (!self.back_menu.is_empty() || menu == Menu::Field(Field::Project)) {
            self.query.update(cx, |q, cx| {
                q.select_all(window, cx);
                q.set_scroll_offset(Point::default(), cx);
            });
        } else if current == 0 {
            // Single-line form fields return to the start on blur.
            self.query
                .update(cx, |q, cx| q.set_scroll_offset(Point::default(), cx));
        }
        cx.notify();
    }

    pub(super) fn submit_folder(&mut self, cx: &mut Context<Self>) {
        if self.needs_writable_destination() {
            return;
        }
        let folders = &mut self.folders;
        if folders.loading.is_some() {
            folders.submit_on_load = true;
            return;
        }
        let leaf = folders.exact.as_deref().unwrap_or(folders.leaf.trim());
        let raw = format!("{}{leaf}", folders.directory.trim_start());
        let Some(path) = folders.resolve(raw.trim()) else {
            return;
        };
        let create = folders.needs_creation();
        self.open_project_path(path, create, cx);
    }

    fn open_project_path(&mut self, path: String, create: bool, cx: &mut Context<Self>) {
        let path = path.trim().to_owned();
        let can_create = self.can_create_projects();
        let folders = &mut self.folders;
        if folders.submitting.is_some() {
            return;
        }
        folders.error = None;
        let req = if let Some(r) = &folders.recovery {
            let blocked = self.state.threads.iter().any(|t| {
                (t.id == r.thread
                    || r.project.is_some() && t.project == r.project && t.cwd == r.previous)
                    && (self.popouts.contains(t.id)
                        || self
                            .docs
                            .get(&t.id)
                            .is_some_and(|d| d.dirty(cx) || d.reviewing(cx) || d.saving.is_some()))
            });
            if blocked {
                folders.error = Some(
                    "Save or discard edits and bring affected threads back to this window first."
                        .into(),
                );
                cx.notify();
                return;
            }
            Request::RecoverWorkspace {
                thread: r.thread,
                project: r.project,
                previous: r.previous.clone(),
                path,
            }
        } else if !can_create && (create || folders.origin.is_some()) {
            folders.error = Some("Choose an existing folder. Creating or cloning requires file write and Git permissions.".into());
            cx.notify();
            return;
        } else {
            Request::OpenProjectFolder {
                path,
                create,
                origin: folders.origin.clone(),
            }
        };
        match self.client.send(req) {
            Ok(serial) => folders.submitting = Some(serial),
            Err(error) => folders.error = Some(error.to_string()),
        }
        cx.notify();
    }

    pub(in crate::ui) fn folder_response(
        &mut self,
        serial: u64,
        event: &api::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let folders = &mut self.folders;
        if folders.lookup == Some(serial) {
            folders.lookup = None;
            if self.menu == Some(Menu::Field(Field::Clone(true))) {
                match event {
                    api::Event::GithubRepository { name, url } => {
                        self.clone_destination(url.clone(), false, window, cx);
                        self.folders.repository = Some(name.clone());
                    }
                    api::Event::Error(error) => {
                        self.project_notice("Repository lookup failed", error.clone(), cx)
                    }
                    _ => {}
                }
            }
            return true;
        }
        if folders.loading == Some(serial) {
            folders.loading = None;
            if self.menu != Some(Menu::Field(Field::Project)) {
                return true;
            }
            match event {
                api::Event::Folders(entries) => {
                    folders.entries = entries.clone();
                    folders.filter();
                    if folders.submit_on_load {
                        self.submit_folder(cx);
                    }
                }
                api::Event::Error(error) => folders.error = Some(error.clone()),
                _ => (),
            }
            return true;
        }
        if folders.submitting == Some(serial) {
            folders.submitting = None;
            if let Some(recovery) = &folders.recovery {
                let project = recovery.project.is_some();
                match event {
                    api::Event::Error(error) if self.menu == Some(Menu::Field(Field::Project)) => {
                        folders.error = Some(error.clone())
                    }
                    api::Event::Ok => {
                        if self.menu == Some(Menu::Field(Field::Project)) {
                            self.act(Act::Dismiss, window, cx);
                        }
                        self.temporary_notice(
                            if project {
                                "Project folder updated".into()
                            } else {
                                Self::MOVE_SUCCESS.into()
                            },
                            cx,
                        );
                    }
                    _ => return false,
                }
                cx.notify();
                return true;
            }
            if matches!(self.menu, Some(Menu::Field(Field::Project | Field::Create))) {
                if let api::Event::Error(error) = event {
                    if self.menu == Some(Menu::Field(Field::Create)) {
                        self.toast = Some(error.clone());
                    } else {
                        let cloning = folders.origin.is_some();
                        let message =
                            if cloning && error == "Enter an HTTPS or SSH Git repository URL" {
                                INVALID_CLONE_URL_HELP.into()
                            } else {
                                error.clone()
                            };
                        self.project_notice(
                            if cloning {
                                "Clone failed"
                            } else {
                                "Failed to add project"
                            },
                            message,
                            cx,
                        );
                        return true;
                    }
                    folders.error = Some(error.clone());
                    return true;
                }
                let linked = folders.shared_link.take();
                self.project_return = None;
                self.project_sources
                    .failures
                    .retain(|failure| failure.title == "Action failed");
                self.act(Act::Dismiss, window, cx);
                if let Some(link) = linked
                    && let api::Event::Project(project) | api::Event::CreatedProject(project, _) =
                        event
                {
                    if !self.state.projects.iter().any(|p| p.id == project.id) {
                        self.state.projects.push(project.clone());
                        self.normalize_project_filters();
                    }
                    self.settings = None;
                    self.link_in_project(project.id, link, window, cx);
                    return true;
                }
                if let api::Event::CreatedProject(project, warning) = event {
                    let notice = if let Some(warning) = warning {
                        ProjectNotice {
                            title: warning.title.clone(),
                            detail: warning.detail.clone(),
                            success: false,
                            _expiry: None,
                        }
                    } else {
                        ProjectNotice {
                            title: format!("Created {}", project.name),
                            detail: project.path.display().to_string(),
                            success: true,
                            _expiry: Some(cx.spawn(async move |this, cx| {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_secs(5))
                                    .await;
                                let _ = this.update(cx, |this, cx| {
                                    this.project_sources.notice = None;
                                    cx.notify();
                                });
                            })),
                        }
                    };
                    self.project_sources.notice = Some(notice);
                }
            }
        }
        false
    }

    fn system_folder(
        &self,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> Task<anyhow::Result<Option<PathBuf>>> {
        #[cfg(target_os = "linux")]
        let native = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let parent = match HasWindowHandle::window_handle(_window).map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Xcb(h)) => h.window.get(),
                Ok(RawWindowHandle::Xlib(h)) => h.window as u32,
                _ => 0,
            };
            let start = self
                .folders
                .resolve(&self.folders.directory)
                .unwrap_or_default();
            let path = if let Some(rel) = start.strip_prefix("~/") {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_default()
                    .join(rel.trim_start_matches('/'))
            } else {
                PathBuf::from(start)
            };
            cx.background_executor()
                .spawn(async move { crate::gtk_folder::select(parent, &path) })
        };
        cx.spawn(async move |weak, cx| {
            #[cfg(target_os = "linux")]
            if let Ok(selection) = native.await {
                return Ok(selection);
            }
            let paths = weak.update(cx, |this, cx| {
                cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(
                        if this.folders.recovery.is_some() {
                            "Use folder"
                        } else {
                            "Add project"
                        }
                        .into(),
                    ),
                })
            })?;
            Ok(paths.await??.and_then(|mut picked| picked.pop()))
        })
    }

    pub(in crate::ui) fn pick_project_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.client.remote || self.folders.picker.is_some() || self.folders.submitting.is_some()
        {
            return;
        }
        let id = Id::new_v4();
        self.folders.picker = Some(id);
        let paths = self.system_folder(window, cx);
        cx.spawn_in(window, async move |weak, cx| {
            let picked = paths.await;
            let _ = weak.update_in(cx, |this, window, cx| {
                if this.folders.picker != Some(id) || this.menu != Some(Menu::Field(Field::Project))
                {
                    return;
                }
                this.folders.picker = None;
                match picked {
                    Ok(Some(mut chosen)) => {
                        let pinned = &this.folders.pinned;
                        if !pinned.is_empty() && !chosen.ends_with(pinned) {
                            chosen.push(pinned);
                        }
                        this.open_project_path(
                            chosen.to_string_lossy().into_owned(),
                            this.folders.origin.is_some(),
                            cx,
                        );
                    }
                    Ok(None) => {
                        // Leave visible focus on "Open in Files" instead of an
                        // invisible footer container, without letting Enter
                        // submit the path cancelled in the native dialog.
                        let buttons = this.folders.controls.get_or_insert_with(|| FolderControls {
                            back: cx.focus_handle(),
                            submit: cx.focus_handle(),
                            chooser: cx.focus_handle(),
                            name_option: 0,
                        });
                        buttons.chooser.focus(window, cx);
                        cx.notify();
                        return;
                    }
                    _ => {
                        this.folders.error =
                            Some("File picker unavailable. Enter a path instead.".into())
                    }
                }
                this.query.update(cx, |q, cx| q.focus(window, cx));
                cx.notify();
            });
        })
        .detach();
    }
}

impl Workspace {
    pub(super) fn project_button_shadow(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: rgba(0x00000012).into(),
            offset: point(px(0.), px(1.)),
            blur_radius: px(2.),
            spread_radius: px(0.),
            inset: false,
        }]
    }

    pub(super) fn project_focus_outline(&self) -> Vec<BoxShadow> {
        let mut ring = self.inset_focus_ring(1.);
        ring[0].color.a *= 0.48;
        ring
    }

    pub(super) fn project_form_selection(&self) -> Rgba {
        self.scheme_color(
            "over",
            rgb(if self.state.options.light {
                0xf4f4f5
            } else {
                0x0a0a0a
            }),
        )
    }

    // The full field accepts clicks, but the caret is only as tall as the
    // text. Keep the editor's hit box and clip only its paint pass. The
    // selection overlay below still uses the entire field height.
    pub(super) fn folder_editor(input: Input, narrow: bool) -> AnyElement {
        canvas(
            move |bounds, window, cx| {
                let mut field = input.into_any_element();
                let field_size =
                    field.layout_as_root(bounds.size.map(AvailableSpace::Definite), window, cx);
                let y = (bounds.size.height - field_size.height) / 2.;
                field.prepaint_at(bounds.origin + point(px(0.), y), window, cx);
                field
            },
            move |mut bounds, mut field, window, cx| {
                let height = px(if narrow { 20. } else { 17. });
                bounds.origin.y += ((bounds.size.height - height) / 2.).floor();
                bounds.size.height = height;
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    field.paint(window, cx);
                });
            },
        )
        .size_full()
        .flex_1()
        .mr(px(-9.))
        .into_any_element()
    }

    // Linux's single-line selection fills the input, including the space
    // above and below the glyphs. Use the editor's measured range so partial
    // selections stay aligned while the path scrolls horizontally.
    pub(super) fn project_text_selection(&self, narrow: bool) -> impl IntoElement {
        let query = self.query.clone();
        let selection = rgb(if self.state.options.light {
            0x3367d1
        } else {
            0x00349e
        });
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let input = query.read(cx);
                let range = input.selected_range();
                if range.is_empty()
                    || !window.is_window_active()
                    || !input.focus_handle(cx).is_focused(window)
                    || input.is_composing()
                {
                    return;
                }
                let Some(selected) = input.range_to_bounds(&range) else {
                    return;
                };
                let left = selected.left().max(input.input_bounds().left());
                let right = selected.right().min(bounds.right());
                if right <= left {
                    return;
                }
                let highlight =
                    Bounds::from_corners(point(left, bounds.top()), point(right, bounds.bottom()));
                let value = input.value();
                let origin = input.text_bounds().unwrap_or(selected).origin;
                let mut run = window.text_style().to_run(value.len());
                run.color = rgb(0xffffff).into();
                let font_size = if narrow {
                    px(16.)
                } else {
                    window.rem_size() * 0.875
                };
                let line = window
                    .text_system()
                    .shape_line(value, font_size, &[run], None);
                window.paint_quad(fill(highlight, selection));
                window.with_content_mask(Some(ContentMask { bounds: highlight }), |window| {
                    let _ = line.paint(
                        origin,
                        selected.size.height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn folder_scroll_press(
        &self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scroll = &self.folders.scroll;
        let view = scroll.bounds();
        let end = scroll.max_offset().y;
        let track = view.size.height - px(16.);
        let y = event.position.y - view.top() - px(8.);
        if event.button != MouseButton::Left
            || end <= px(1.)
            || event.position.x < view.right() - px(6.)
            || !(px(0.)..track).contains(&y)
        {
            return;
        }
        self.focus.focus(window, cx);
        let thumb = (track * (view.size.height / (view.size.height + end))).max(px(17.));
        let offset = -scroll.offset().y;
        let start = (track - thumb) * (offset / end);
        if y >= start && y < start + thumb {
            return;
        }
        // The browser advances one page with an eighth of a page of overlap.
        // Only intercept the track. The toolkit owns dragging the thumb.
        let step = (view.size.height * 0.875).round();
        let offset = if y < start {
            offset - step
        } else {
            offset + step
        };
        scroll.set_offset(point(px(0.), -offset.clamp(px(0.), end)));
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn focus_folder_footer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.folders
            .footer_focus
            .get_or_insert_with(|| cx.focus_handle())
            .focus(window, cx);
        self.query
            .update(cx, |q, cx| q.set_scroll_offset(Point::default(), cx));
        cx.notify();
    }

    pub(super) fn project_button_edge(&self) -> Rgba {
        if self.state.options.light {
            self.scheme_color("edge", rgb(0xd4d4d8))
        } else {
            self.over()
        }
    }

    pub(super) fn folder_select_hint(&self) -> bool {
        self.folder_selected() || self.folders.resolve(&self.folders.directory).is_none()
    }

    pub(super) fn folder_selected(&self) -> bool {
        self.cursor < self.folders.rows.len()
    }

    // The text viewport has a fixed inset for each action, independent of
    // the measured button width and the font used for the keycap.
    pub(super) fn folder_input_inset(&self, menu: Menu) -> Pixels {
        px(match menu {
            Menu::Field(Field::Create) if self.cursor > 0 => 152.,
            Menu::Field(Field::Create | Field::Clone(_)) => 128.,
            _ if self.folders.recovery.is_some() => 158.,
            _ if self.folder_selected() => 120.,
            _ if self.folders.needs_creation() => 152.,
            _ => 96.,
        })
    }

    pub(super) fn folder_header(
        &self,
        menu: Menu,
        narrow: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let folders = &self.folders;
        let selected = self.folder_selected();
        let create = !selected
            && folders.loading.is_none()
            && folders.error.is_none()
            && self.can_create_projects()
            && folders.needs_creation();
        let label = match menu {
            Menu::Field(Field::Create) => "Create",
            Menu::Field(Field::Clone(false)) => "Continue",
            Menu::Field(Field::Clone(true)) => "Lookup",
            _ if folders.recovery.is_some() => "Use folder",
            _ => match (folders.origin.is_some(), create) {
                (true, true) => "Create & Clone",
                (true, false) => "Clone",
                (false, true) => "Create & Add",
                (false, false) => "Add",
            },
        };
        let confirm = menu == Menu::Field(Field::Project);
        let shortcut =
            if (selected && confirm) || (menu == Menu::Field(Field::Create) && self.cursor > 0) {
                if cfg!(target_os = "macos") {
                    "⌘ Enter"
                } else {
                    "Ctrl Enter"
                }
            } else {
                "Enter"
            };
        let disabled = !self.can_submit_project_form(menu, cx);
        let tooltip = format!("{label} ({shortcut})");
        let caption = if folders.lookup.is_some() {
            "Working"
        } else if folders.submitting.is_some() {
            match menu {
                Menu::Field(Field::Create) => "Creating",
                _ if folders.origin.is_some() => "Cloning",
                _ => "Saving…",
            }
        } else {
            label
        };
        let button = row()
            .id("create-it")
            .aria_label(tooltip.clone())
            .flex_none()
            .gap(px(5.))
            .font_weight(weight())
            .rounded(px(7.))
            .border_1()
            .when(!disabled, |s| {
                s.cursor_pointer().hover(|s| {
                    if self.state.options.light {
                        s.bg(self.scheme_color("over", rgb(0xf8f8f9)))
                    } else {
                        s.bg(self.scheme_color("over", rgb(0x121212)))
                            .border_color(self.scheme_color("edge", rgb(0x2c2c2c)))
                    }
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if !disabled {
                    this.submit_field(window, cx);
                }
            }))
            .h(px(if narrow { 28. } else { 24. }))
            .text_size(px(if narrow { 14. } else { 12. }))
            .pl(px(6.))
            .pr(px(5.))
            .map(|button| {
                if self.state.options.light {
                    button
                        .border_color(self.project_button_edge())
                        .bg(self.surface())
                } else {
                    button
                        .border_color(self.scheme_color("edge", rgb(0x242424)))
                        .bg(self.scheme_color("surface", rgb(0x090909)))
                }
            })
            .when(!disabled, |s| s.shadow(self.project_button_shadow()))
            .when(disabled, |r| r.cursor_default().opacity(0.65))
            .when_some(folders.controls.as_ref(), |r, buttons| {
                r.track_focus(&buttons.submit)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            })
            .child(caption)
            .child(
                layout::keycap(shortcut)
                    .text_color(self.dim())
                    .when(!self.state.options.light, |s| s.bg(rgba(0x88888820))),
            );
        if disabled {
            return button;
        }
        if folders
            .controls
            .as_ref()
            .is_some_and(|b| b.submit.is_focused(window))
        {
            return button.relative().child(
                deferred(
                    div()
                        .absolute()
                        .left(relative(0.5))
                        .when(!narrow, |s| s.top(px(-5.)))
                        .when(narrow, |s| s.bottom(px(-5.)))
                        .child(
                            anchored()
                                .anchor(if narrow {
                                    Anchor::TopCenter
                                } else {
                                    Anchor::BottomCenter
                                })
                                .snap_to_window_with_margin(px(5.))
                                .child(
                                    small()
                                        .font_weight(FontWeight::NORMAL)
                                        .px(px(8.))
                                        .py(px(4.))
                                        .border_1()
                                        .border_color(self.over())
                                        .rounded(px(6.))
                                        .bg(self.surface())
                                        .text_color(self.fg())
                                        .child(tooltip),
                                ),
                        ),
                )
                .priority(6),
            );
        }
        self.with_hint(button, "submit-project", tooltip, !narrow, cx)
    }

    fn folder_group_label(&self, name: &'static str) -> Div {
        row()
            .h(px(28.))
            .px(px(8.))
            .flex_none()
            .text_size(px(12.))
            .text_color(self.dim())
            .font_weight(weight())
            .child(name)
    }

    fn folder_heading(&self, cx: &App) -> Div {
        col()
            .line_height(px(20.))
            .px(px(8.))
            .pt(px(8.))
            .h(px(FolderBrowser::HEADING))
            .child(
                self.folder_group_label(if self.folders.origin.is_some() {
                    "Select where to clone"
                } else if let Some(r) = &self.folders.recovery {
                    if r.project.is_some() {
                        "Change folder for all threads using the project root"
                    } else {
                        "Change folder for this thread only"
                    }
                } else {
                    "Directories"
                })
                .when(self.client.remote, |label| {
                    label
                        .gap(px(6.))
                        .child(icon(self.machine_glyph()).size(px(14.)).flex_none())
                        .child(div().truncate().child(self.desktop_host_name(cx)))
                }),
            )
    }

    fn repository_summary(&self, url: &str) -> Div {
        let folders = &self.folders;
        col()
            .flex_none()
            .line_height(px(20.))
            .px(px(8.))
            .pt(px(8.))
            .h(px(FolderBrowser::SUMMARY))
            .child(self.folder_group_label("Repository"))
            .child(
                row()
                    .h(px(48.))
                    .flex_none()
                    .px(px(8.))
                    .gap(px(8.))
                    .child(
                        icon(if folders.repository.is_some() {
                            "github"
                        } else {
                            "link"
                        })
                        .text_color(self.dim())
                        .mb(px(16.)),
                    )
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div().truncate().child(
                                    folders
                                        .repository
                                        .as_ref()
                                        .or(folders.repository_input.as_ref())
                                        .map_or(url, String::as_str)
                                        .to_owned(),
                                ),
                            )
                            .child(
                                small()
                                    .text_color(self.dim().opacity(0.85))
                                    .truncate()
                                    .child(url.to_owned()),
                            ),
                    ),
            )
    }

    pub(super) fn folder_results(&self, menu: Menu, max_list: f32, cx: &Context<Self>) -> Div {
        let folders = &self.folders;
        let mut list = col().min_h_0().overflow_hidden();
        // The repository stays above the scrollport. Only the directory
        // label and results participate in paging and scrollbar hit testing.
        let mut max_list = max_list;
        if let Some(url) = &folders.origin {
            list = list.child(self.repository_summary(url));
            max_list = (max_list - FolderBrowser::SUMMARY).max(0.);
        }
        if folders.resolve(&folders.directory).is_none() && folders.directory.starts_with('.') {
            return list.child(
                row()
                    .h(px(100_f32.min(max_list)))
                    .justify_center()
                    .text_color(self.dim())
                    .child("Relative paths require an active project."),
            );
        }
        if let Some(error) = folders.error.as_deref().or_else(|| {
            (menu == Menu::Field(Field::Project) && self.needs_writable_destination())
                .then_some("Choose an existing folder. Creating or cloning requires file write and Git permissions.")
        }) {
            list = list.child(
                div()
                    .text_color(self.dim())
                    .px(px(16.))
                    .py(px(12.))
                    .child(broadcast::label(error.to_owned(), cx)),
            );
        }
        if let Menu::Field(Field::Clone(github)) = menu {
            return list.child(
                row()
                    .h(px(100.))
                    .justify_center()
                    .px(px(16.))
                    .text_color(self.dim())
                    .child(if github {
                        "Enter a repository path and press Enter to look it up."
                    } else {
                        "Enter an HTTPS, HTTP, SSH, or file:// Git URL, or a local / or ~/ path."
                    }),
            );
        }
        if folders.loading.is_some() {
            list = list.child(
                row()
                    .h(px(44.))
                    .px(px(16.))
                    .text_color(self.dim())
                    .child("Loading folders..."),
            );
        }
        let height = FolderBrowser::HEADING + (folders.rows.len() as f32 * 32.) + 8.;
        let entries = v_virtual_list(
            cx.entity(),
            "folders",
            folders.sizes.clone(),
            |this, range, window, cx| {
                // The pointer can re-enter the list without moving when the
                // window grows or the edit menu closes. A paste can also
                // replace the directory, so wait for the new rows to load.
                let viewport = window.viewport_size();
                let entered = this
                    .folders
                    .viewport
                    .replace(viewport)
                    .is_some_and(|previous| {
                        previous != viewport
                            && !Bounds::new(Point::default(), previous)
                                .contains(&window.mouse_position())
                    });
                if this.edit_menu.is_some() || entered {
                    this.folders.restore_hover = true;
                }
                if this.edit_menu.is_none()
                    && this.folders.loading.is_none()
                    && std::mem::take(&mut this.folders.restore_hover)
                {
                    cx.on_next_frame(window, |this, window, cx| {
                        let scroll = &this.folders.scroll;
                        let bounds = scroll.bounds();
                        let pointer = window.mouse_position();
                        let inset = if scroll.max_offset().y > px(1.) {
                            14.
                        } else {
                            8.
                        };
                        let y = pointer.y
                            - bounds.top()
                            - scroll.offset().y
                            - px(FolderBrowser::HEADING);
                        if this.menu == Some(Menu::Field(Field::Project))
                            && bounds.contains(&pointer)
                            && pointer.x >= bounds.left() + px(8.)
                            && pointer.x < bounds.right() - px(inset)
                            && y >= px(0.)
                        {
                            let index = (y / px(32.)) as usize;
                            if index < this.folders.rows.len() && this.cursor != index {
                                this.menu_navigated = true;
                                this.cursor = index;
                                cx.notify();
                            }
                        }
                    });
                }
                let right = if this.folders.scroll.max_offset().y > px(1.) {
                    px(14.)
                } else {
                    px(8.)
                };
                // Left inset, horizontal padding, folder icon and gap.
                let label_width = this.folders.scroll.bounds().size.width - right - px(48.);
                range
                    .map(|index| {
                        if index == 0 {
                            return this.folder_heading(cx);
                        }
                        let i = index - 1;
                        let Some(name) = this.folders.rows.get(i).cloned() else {
                            return div().h(px(8.));
                        };
                        let selection = this.project_form_selection();
                        let choice = row()
                            .id(("directory", i))
                            .line_height(px(20.))
                            .h(px(32.))
                            .gap(px(8.))
                            .px(px(8.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .when(i == this.cursor, |r| r.bg(selection))
                            .child(
                                icon(if name == ".." {
                                    "corner-left-up"
                                } else {
                                    "folder"
                                })
                                .text_color(this.dim()),
                            )
                            .child(folder_label(&name, label_width, window))
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.cursor != i {
                                    this.menu_navigated = true;
                                    this.cursor = i;
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.menu_navigated = true;
                                this.enter_folder(&name, window, cx);
                            }));
                        div().h(px(32.)).pl(px(8.)).pr(right).child(choice)
                    })
                    .collect()
            },
        )
        .track_scroll(&VirtualListScrollHandle::from(folders.scroll.clone()))
        // X11 sends three lines per wheel detent. Chromium scrolls by
        // 120 logical pixels per detent. Keep the text line height separate.
        .line_height(px(if cfg!(target_os = "linux") { 40. } else { 20. }))
        .size_full();
        list.child(
            self.scroll_results(entries, &folders.scroll, true)
                .id("directory-results")
                .capture_any_mouse_down(cx.listener(|this, event, window, cx| {
                    this.folder_scroll_press(event, window, cx);
                }))
                .track_focus(&self.area_focus.navigation["project-results"])
                .focus_visible(|s| {
                    s.rounded_t(px(10.))
                        .rounded_b(px(5.))
                        .shadow(self.project_focus_outline())
                })
                .h(px(height.min(max_list))),
        )
    }

    pub(in crate::ui) fn folder_failure(&self, width: f32, cx: &Context<Self>) -> Option<Div> {
        let failures = &self.project_sources.failures;
        let failure = failures.last()?;
        let tracked_folder = failure.title == "Failed to add folder";
        let multiline = tracked_folder
            || matches!(
                failure.title,
                "Action failed"
                    | "Clone failed"
                    | "Failed to add project"
                    | "Repository lookup failed"
                    | "Invalid repository URL"
            );
        let copied = failure.copied.is_some();
        let copy_label = if copied { "Copied error" } else { "Copy error" };
        let surface = if self.state.options.light {
            self.surface()
        } else {
            rgb(0x0f0f0f)
        };
        let copy = row()
            .id("copy-project-error")
            .cursor_pointer()
            .size(px(20.))
            .justify_center()
            .rounded(px(6.))
            .hover(|s| s.bg(self.over()))
            .aria_label(copy_label)
            .child(if copied {
                icon("check").size(px(12.)).text_color(rgb(0x00bc7d))
            } else {
                icon("copy")
                    .size(px(12.))
                    .text_color(self.dim())
                    .opacity(0.8)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if tracked_folder {
                    this.focus.focus(window, cx);
                }
                if let Some(failure) = this.project_sources.failures.last_mut() {
                    this.hint = None;
                    cx.write_to_clipboard(ClipboardItem::new_string(failure.message.clone()));
                    failure.copied = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(2))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if let Some(failure) = this.project_sources.failures.last_mut() {
                                failure.copied = None;
                                cx.notify();
                            }
                        });
                    }));
                    cx.notify();
                }
            }));
        let copy = self.with_hint(copy, "copy-project-error", copy_label.into(), true, cx);
        let close = row()
            .id("close-project-error")
            .absolute()
            .right(px(-6.))
            .top(px(-6.))
            .cursor_pointer()
            .size(px(24.))
            .justify_center()
            .rounded_full()
            .bg(surface)
            .border_1()
            .border_color(self.over())
            .hover(|s| s.bg(self.over()))
            .aria_label("Close")
            .child(icon("x").size(px(12.)).text_color(self.dim()))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.project_sources.failures.pop();
                cx.notify();
            }));
        let narrow = width < 640.;
        let mut stack = div()
            .absolute()
            .top(px(if narrow { 68. } else { 84. }))
            .right(px(if narrow { 16. } else { 32. }))
            .w(px((width - 32.).clamp(0., 360.)));
        for i in (1..failures.len()).rev() {
            let inset = px(i as f32 * 8.);
            stack = stack.child(
                div()
                    .absolute()
                    .bottom(-inset)
                    .left(inset)
                    .right(inset)
                    .h(px(36.))
                    .rounded(px(8.))
                    .bg(surface)
                    .border_1()
                    .border_color(self.over())
                    .opacity(0.75),
            );
        }
        Some(
            stack.child(
                row()
                    .id("project-error")
                    .relative()
                    .occlude()
                    .w_full()
                    .min_h(px(68.))
                    .gap(px(8.))
                    .pl(px(14.))
                    .pr(px(24.))
                    .py(px(if multiline { 12. } else { 10. }))
                    .rounded(px(8.))
                    .shadow_xl()
                    .bg(surface)
                    .border_1()
                    .border_color(self.over())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .gap(px(2.))
                            .child(
                                row()
                                    .gap(px(8.))
                                    .font_weight(weight())
                                    .child(icon("circle-alert").text_color(rgb(0xff2121)))
                                    .child(failure.title),
                            )
                            .child(
                                div()
                                    .text_color(self.dim())
                                    .when(multiline, |s| s.line_height(px(20.)).line_clamp(5))
                                    .when(!multiline, |s| s.truncate())
                                    .child(if tracked_folder {
                                        // Browser text wraps paths at hyphens before
                                        // falling back to an arbitrary slash. Keep
                                        // this display hint out of the clipboard.
                                        failure.message.replace('/', "/\u{2060}")
                                    } else {
                                        failure.message.clone()
                                    }),
                            ),
                    )
                    .child(copy)
                    .child(close),
            ),
        )
    }
}
