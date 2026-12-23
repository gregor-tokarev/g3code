use super::*;
use std::path::Path;
use std::sync::Weak;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// All the worktrees in one multi-model send share a single Git result.
/// This value is never supplied by a client.
pub(super) type BatchBase = Arc<std::sync::OnceLock<Result<String, String>>>;

// Retain the registration until the same prompt has either reached the agent
// or failed. A later prompt on this thread must never inherit its cancellation.
pub(crate) struct Setup {
    pub(super) batch_base: Option<BatchBase>,
    server: Weak<Mutex<Engine>>,
    tx: broadcast::Sender<Event>,
    pub(super) cancelled: CancellationToken,
    name: Option<tokio::task::JoinHandle<Result<String>>>,
    naming: Naming,
    pub(super) temporary_branch: Option<String>,
    fallback: String,
    thread: Id,
    prompt: Id,
    started: Instant,
    stage: usize,
    labels: [String; 5],
    pub details: SetupDetails,
}

impl Setup {
    pub fn start(server: &Server, thread: Id, prompt: Id) -> Result<Self> {
        let cancelled = server.workspace_stop.child_token();
        {
            let mut e = server.inner.lock().unwrap();
            ensure!(
                !e.setting_up.contains_key(&thread),
                "Worktree setup is already in progress."
            );
            e.setting_up.insert(thread, (prompt, cancelled.clone()));
        }
        let setup = Self {
            batch_base: None,
            server: Arc::downgrade(&server.inner),
            tx: server.events.clone(),
            cancelled,
            name: None,
            naming: Naming::Semantic,
            temporary_branch: None,
            fallback: String::new(),
            thread,
            prompt,
            started: Instant::now(),
            stage: 0,
            labels: Default::default(),
            details: SetupDetails::default(),
        };
        setup.notify();
        Ok(setup)
    }
    pub fn check(&self) -> Result<()> {
        ensure!(
            !self.cancelled.is_cancelled(),
            "Worktree setup cancelled. Your message was not sent."
        );
        Ok(())
    }
    fn notify(&self) {
        let _ = self.tx.send(Event::SettingUp {
            thread: self.thread,
            prompt: self.prompt,
            stage: self.stage,
            labels: self.labels.clone(),
            details: self.details.clone(),
        });
    }
    pub fn complete(&mut self, label: Option<&str>) {
        let elapsed = self.started.elapsed();
        self.labels[self.stage] = label.map(str::to_owned).unwrap_or_else(|| {
            if elapsed.as_secs() > 0 {
                format!("{:.1}s", elapsed.as_secs_f32())
            } else {
                format!("{}ms", elapsed.as_millis())
            }
        });
        self.stage += 1;
        self.started = Instant::now();
        self.notify();
    }
    pub fn cancel(e: &Engine, thread: Id, prompt: Id) -> Result<()> {
        let (id, cancelled) = e
            .setting_up
            .get(&thread)
            .context("Worktree setup has already finished.")?;
        ensure!(*id == prompt, "This request has already finished.");
        cancelled.cancel();
        Ok(())
    }
}
impl Drop for Setup {
    fn drop(&mut self) {
        if let Some(task) = self.name.take() {
            task.abort();
        }
        if let Some(engine) = self.server.upgrade()
            && let Ok(mut e) = engine.lock()
        {
            e.setting_up.remove(&self.thread);
        }
    }
}

enum Naming {
    Static(String),
    Semantic,
    Custom,
}

fn clean_segment(text: &str, prefix: bool) -> String {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    let mut value = String::new();
    for c in text.nfd().filter(|c| !is_combining_mark(*c)) {
        if c.is_ascii_alphanumeric() || c == '_' {
            value.push(if prefix { c } else { c.to_ascii_lowercase() });
        } else if (prefix || !matches!(c, '\'' | '"' | '`')) && !value.ends_with('-') {
            value.push('-');
        }
    }
    value.trim_matches('-').to_owned()
}

impl Setup {
    pub(super) fn start_naming(
        &mut self,
        engine: &Engine,
        thread: &Thread,
        prompt: &Prompt,
        branch: &mut String,
    ) -> Result<()> {
        let pref = |key| engine.state.options.project_setting(thread.project, key);
        self.naming = match pref("branch-naming") {
            Some("Manual") => return Ok(()),
            Some("Custom instructions") => Naming::Custom,
            Some("Semantic prefix") => Naming::Semantic,
            _ => Naming::Static(
                pref("worktree-prefix")
                    .unwrap_or("g3")
                    .split('/')
                    .map(|part| clean_segment(part, true))
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("/"),
            ),
        };
        let instruction = match &self.naming {
            Naming::Static(_) => "Use 2 to 6 lowercase words separated by hyphens. Omit the prefix and slash.".to_owned(),
            Naming::Semantic => "Use 2 to 6 lowercase words separated by hyphens with a semantic prefix such as feat/, fix/, refactor/, docs/ or chore/.".to_owned(),
            Naming::Custom => format!("Return the complete name following these instructions. {}", pref("branch-name-instructions").unwrap_or_default().chars().take(4000).collect::<String>()),
        };
        self.name = engine.branch_generator(thread, prompt, instruction)?;
        ensure!(
            self.name.is_some() || !matches!(self.naming, Naming::Custom),
            "Choose a text generation model in Settings → Threads before using custom branch naming."
        );
        if !matches!(self.naming, Naming::Custom) {
            self.fallback = branch.clone();
        }
        let token = &Id::new_v4().simple().to_string()[..8];
        *branch = match &self.naming {
            Naming::Static(prefix) if prefix.is_empty() => token.to_owned(),
            Naming::Static(prefix) => format!("{prefix}/{token}"),
            _ => format!("g3/{token}"),
        };
        self.temporary_branch = Some(branch.clone());
        Ok(())
    }

    fn generated_name(&mut self) -> Option<String> {
        let task = self.name.as_mut()?;
        let value = tokio::runtime::Handle::current().block_on(async {
            tokio::select! {
                result = task => result.ok()?.ok(),
                _ = self.cancelled.cancelled() => None,
            }
        })?;
        if matches!(self.naming, Naming::Custom) {
            return Some(value);
        }
        let mut slug = value
            .split('/')
            .map(|s| clean_segment(s, false))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        slug.truncate(64);
        let slug = slug.trim_matches(['/', '-', '_']);
        if slug.is_empty() {
            return None;
        }
        Some(match &self.naming {
            Naming::Static(prefix) if !prefix.is_empty() => format!("{prefix}/{slug}"),
            _ => slug.to_string(),
        })
    }

    /// Rename only the worktree we just created. A failed suggestion leaves
    /// the new checkout on its temporary branch. Git never force-moves refs.
    pub(super) fn finish_naming(&mut self, path: &Path, branch: &mut String) {
        if self.check().is_err() {
            return;
        }
        let name = self
            .generated_name()
            .unwrap_or_else(|| self.fallback.clone());
        if name.is_empty()
            || name.len() > 240
            || name.starts_with(['-', '/'])
            || name.starts_with("refs/")
            || name.contains("@{")
            || name.contains(char::is_control)
        {
            return;
        }
        // Serialize selection and rename across simultaneous launches, outside
        // the engine lock. Git protects against other processes racing us.
        static RENAME: Mutex<()> = Mutex::new(());
        let _guard = RENAME.lock().unwrap();
        if self.check().is_err() {
            return;
        }
        let git = |args: &[&str]| workspace::run(path, "git", args);
        if !git(&["branch", "--show-current"]).is_ok_and(|v| v.trim_end() == branch) {
            return;
        }
        let target = if matches!(self.naming, Naming::Custom) {
            name
        } else {
            let Ok(refs) = git(&["for-each-ref", "--format=%(refname:strip=2)", "refs/heads/"])
            else {
                return;
            };
            available_name(&name, &refs)
        };
        if !git(&["check-ref-format", "--branch", &target]).is_ok_and(|v| v.trim_end() == target) {
            return;
        }
        if git(&["branch", "-m", "--", branch, &target]).is_ok()
            || git(&["branch", "--show-current"]).is_ok_and(|v| v.trim_end() == target)
        {
            *branch = target;
            self.details.branch.clone_from(branch);
            self.notify();
        }
    }
}

fn available_name(name: &str, refs: &str) -> String {
    use std::collections::HashSet;
    let refs: HashSet<_> = refs.lines().map(str::to_lowercase).collect();
    let name = if name
        .match_indices('/')
        .any(|(i, _)| refs.contains(&name[..i].to_lowercase()))
    {
        name.replace('/', "-")
    } else {
        name.to_owned()
    };
    let mut blocked = HashSet::new();
    for other in &refs {
        blocked.insert(other.as_str());
        blocked.extend(other.match_indices('/').map(|(i, _)| &other[..i]));
    }
    let mut candidate = name.clone();
    let mut suffix = 0;
    while blocked.contains(candidate.to_lowercase().as_str()) {
        suffix += 1;
        candidate = format!("{name}-{suffix}");
    }
    candidate
}
