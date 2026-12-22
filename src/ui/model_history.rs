//! Model choices belong to the device and the environment, not the agent's
//! saved session. In particular a choice must never carry an access grant into
//! a new thread, or overwrite that thread's plan mode.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub(super) enum DraftRoute {
    Waiting,
    Selected,
}

#[derive(Serialize, Deserialize)]
pub(super) struct DraftPermission {
    pub permission: Permission,
    pub explicit: bool,
}

#[derive(Serialize, Deserialize, Default)]
pub(super) struct ModelHistory {
    #[serde(skip)]
    path: PathBuf,
    recent: Vec<Selection>,
    /// Remember traits explicitly adjusted in a composer independently of
    /// the most recently used provider. A model pick alone does not set them.
    #[serde(default)]
    options: Vec<Selection>,
    // An unavailable model carried over from the open conversation lasts
    // for this session. Explicit selections remain in drafts across restarts.
    #[serde(skip)]
    inherited: HashSet<Id>,
    drafts: HashMap<Id, Selection>,
    // A reused draft's server selection still contains its creation-time
    // permission. Remember the replacement for this unsent thread only.
    #[serde(default)]
    draft_permissions: HashMap<Id, DraftPermission>,
    /// Drafts created here, scoped to this device and environment.
    /// Recheck the live thread before reusing any of these IDs.
    #[serde(default)]
    project_drafts: HashMap<Id, Id>,
    /// Only drafts opened without a model seed follow changes in Settings.
    /// Older profiles lack this information, so preserve their saved model.
    #[serde(default)]
    automatic_drafts: HashSet<Id>,
    /// An automatic draft stays on the chosen machine. Reopening a draft
    /// with text must never move its contents to a different server.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    routing: HashMap<Id, DraftRoute>,
    /// Built-in choice at startup, for recognizing an older draft carrying
    /// a different model even when its local origin was lost.
    #[serde(skip)]
    built_in: Selection,
    /// A project or conversation can supply a model on creation or reuse.
    /// This is separate from an explicit composer choice and recent models.
    #[serde(default)]
    reseeded: HashMap<Id, Selection>,
}

fn model_only(mut s: Selection) -> Selection {
    s.permission = Permission::Supervised;
    s.plan = false;
    s
}

impl ModelHistory {
    pub(super) fn load(client: &Client) -> Self {
        let path = client
            .local_state_path("model-history")
            .with_extension("json");
        let mut history = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .unwrap_or_default();
        // Early builds persisted unavailable models inherited by an empty
        // draft. Explicit selections always also recorded the provider.
        history
            .drafts
            .retain(|_, choice| history.recent.iter().any(|r| r.provider == choice.provider));
        history.path = path;
        history
    }

    // The primary window owns the per-machine file. The pop-out hands
    // back only its own thread's model choice, never a stale copy of it.
    pub(super) fn for_window(&mut self) {
        self.path.clear();
    }

    fn save(&self) -> anyhow::Result<()> {
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        let Some(dir) = self.path.parent() else {
            return Ok(());
        };
        std::fs::create_dir_all(dir)?;
        let file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(file.as_file(), self)?;
        file.persist(&self.path)?;
        Ok(())
    }

    pub(super) fn last_for(&self, name: &str) -> Option<&Selection> {
        self.recent.iter().find(|s| s.provider == name)
    }

    pub(super) fn options_for(&self, provider: &str, model: &str) -> Option<&Selection> {
        self.options
            .iter()
            .find(|s| s.provider == provider && s.model == model)
    }

    pub(super) fn has_draft(&self, id: Id) -> bool {
        self.inherited.contains(&id) || self.drafts.contains_key(&id)
    }

    // A seed can come from a project default or a preceding conversation.
    // It doesn't count as a manual edit to the draft.
    pub(super) fn has_model_seed(&self, thread: &api::Thread) -> bool {
        self.has_draft(thread.id)
            || (!self.automatic_drafts.contains(&thread.id)
                && (self.reseeded.contains_key(&thread.id)
                    || thread.selection.provider != self.built_in.provider
                    || thread.selection.model != self.built_in.model
                    || self.last_draft(thread.project) == Some(thread.id)))
    }

    pub(super) fn last_draft(&self, project: Option<Id>) -> Option<Id> {
        self.project_drafts
            .get(&project.unwrap_or_default())
            .copied()
    }

    pub(super) fn follows_default(&self, id: Id) -> bool {
        self.automatic_drafts.contains(&id) && !self.has_draft(id)
    }

    pub(super) fn remember_draft(&mut self, thread: &api::Thread, automatic: bool) {
        // The project pointer is only for reusing its most recent empty
        // draft. Older drafts still need their own model origin on reopen.
        let id = thread.id;
        self.project_drafts
            .insert(thread.project.unwrap_or_default(), id);
        if automatic {
            self.automatic_drafts.insert(id);
        } else {
            self.automatic_drafts.remove(&id);
            self.reseeded
                .insert(id, model_only(thread.selection.clone()));
        }
        if let Err(err) = self.save() {
            eprintln!("Could not remember draft: {err}");
        }
    }

    pub(super) fn seed_draft(&mut self, id: Id) {
        self.inherited.insert(id);
    }

    pub(super) fn reseed(&mut self, id: Id, selection: &Selection, automatic: bool) {
        let seed = model_only(selection.clone());
        self.inherited.remove(&id);
        let had_choice = self.drafts.remove(&id).is_some();
        let changed = if automatic {
            self.automatic_drafts.insert(id)
        } else {
            self.automatic_drafts.remove(&id)
        };
        if !changed && !had_choice && self.reseeded.get(&id) == Some(&seed) {
            return;
        }
        self.reseeded.insert(id, seed);
        if let Err(err) = self.save() {
            eprintln!("Could not save the draft model: {err}");
        }
    }

    pub(super) fn restore(&self, thread: Id, mut base: Selection) -> Selection {
        if let Some(choice) = self
            .drafts
            .get(&thread)
            .or_else(|| self.reseeded.get(&thread))
        {
            base = Selection {
                permission: base.permission,
                plan: base.plan,
                ..choice.clone()
            };
        }
        base
    }

    pub(super) fn draft_permission(&self, id: Id) -> Option<&DraftPermission> {
        self.draft_permissions.get(&id)
    }

    pub(super) fn remember_permission(&mut self, id: Id, permission: &Permission, explicit: bool) {
        self.draft_permissions.insert(
            id,
            DraftPermission {
                permission: permission.clone(),
                explicit,
            },
        );
        if let Err(e) = self.save() {
            eprintln!("Could not remember draft permission: {e}");
        }
    }

    pub(super) fn route(&self, id: Id) -> Option<DraftRoute> {
        self.routing.get(&id).copied()
    }

    pub(super) fn set_route(&mut self, id: Id, route: Option<DraftRoute>) {
        if self.route(id) == route {
            return;
        }
        if let Some(route) = route {
            self.routing.insert(id, route);
        } else {
            self.routing.remove(&id);
        }
        if let Err(error) = self.save() {
            eprintln!("Could not save draft routing: {error}");
        }
    }

    pub(super) fn accepted(&mut self, id: Id, choice: &Selection) {
        self.inherited.remove(&id);
        let routed = self.routing.remove(&id).is_some();
        let automatic = self.automatic_drafts.remove(&id);
        let seeded = self.reseeded.remove(&id).is_some();
        let accepted = self
            .drafts
            .get(&id)
            .is_some_and(|draft| *draft == model_only(choice.clone()));
        if accepted {
            self.drafts.remove(&id);
        }
        if (self.draft_permissions.remove(&id).is_some()
            || automatic
            || seeded
            || accepted
            || routed)
            && let Err(e) = self.save()
        {
            eprintln!("Could not save model history: {e}");
        }
    }

    pub(super) fn clear_draft(&mut self, id: Id) {
        self.inherited.remove(&id);
        let routed = self.routing.remove(&id).is_some();
        let was_automatic = self.automatic_drafts.remove(&id);
        let seeded = self.reseeded.remove(&id).is_some();
        let permission = self.draft_permissions.remove(&id).is_some();
        if (self.drafts.remove(&id).is_some() || was_automatic || seeded || permission || routed)
            && let Err(e) = self.save()
        {
            eprintln!("Could not clear saved model: {e}");
        }
    }
}

impl Workspace {
    // Older builds removed a draft's automatic flag when a newer draft
    // replaced it in project_drafts. After a restart the reused empty
    // composer still had a copy of the built-in fallback in reseeded.
    // Only repair that combination when there is no model it could have
    // inherited. Keep the stored choice itself and all access settings.
    pub(super) fn recover_automatic_drafts(&mut self) {
        self.model_history
            .built_in
            .resolve_model(&self.state.providers);
        let history = &self.model_history;
        if history.reseeded.is_empty() || !history.recent.is_empty() {
            return;
        }
        let fallback = &history.built_in;
        if fallback.model.is_empty()
            || !self
                .state
                .providers
                .iter()
                .any(|p| p.name == fallback.provider && !p.installed)
            || self.state.threads.iter().any(|t| {
                !t.unsent
                    && t.selection.provider == fallback.provider
                    && t.selection.model == fallback.model
            })
        {
            return;
        }
        let lost: Vec<_> = self
            .state
            .threads
            .iter()
            .filter(|t| {
                t.unsent
                    && !t.side_chat
                    && !history.automatic_drafts.contains(&t.id)
                    && !history.has_draft(t.id)
                    && history.reseeded.get(&t.id) == Some(fallback)
                    && model_only(t.selection.clone()) == *fallback
                    && history
                        .last_draft(t.project)
                        .is_some_and(|id| history.follows_default(id))
                    && !self.has_configured_model(t.project)
            })
            .map(|t| t.id)
            .collect();
        if !lost.is_empty() {
            self.model_history.automatic_drafts.extend(lost);
            if let Err(err) = self.model_history.save() {
                eprintln!("Could not restore automatic draft choices: {err}");
            }
        }
    }

    // A conversation or a draft with an actual seed can supply its model
    // to the next draft. Never carry an automatic placeholder forward.
    pub(super) fn conversation_model(&self) -> Option<&Selection> {
        let thread = self.current()?;
        ((!thread.unsent || self.model_history.has_model_seed(thread))
            && !self.selection.model.is_empty()
            && (self.has_composer_model(thread, &self.selection)
                || self.retained_unavailable_model(thread)))
        .then_some(&self.selection)
    }

    pub(super) fn remember_model(&mut self, selection: &Selection) {
        self.remember_window_model(self.selected, selection);
    }

    pub(super) fn remember_window_model(&mut self, id: Option<Id>, selection: &Selection) {
        let choice = model_only(selection.clone());
        if id == self.selected && choice == model_only(self.selection.clone()) {
            return;
        }
        let history = &mut self.model_history;
        if self.selection.provider == choice.provider && self.selection.model == choice.model {
            history
                .options
                .retain(|s| s.provider != choice.provider || s.model != choice.model);
            history.options.insert(0, choice.clone());
            history.options.truncate(128);
        }
        history.recent.retain(|s| s.provider != choice.provider);
        history.recent.insert(0, choice.clone());
        history.recent.truncate(32);
        if let Some(id) = id {
            history.drafts.insert(id, choice);
        }
        if let Err(e) = history.save() {
            self.toast = Some(format!("Could not remember model choice: {e}"));
        }
    }
    pub(super) fn last_available_model(&self) -> Option<Selection> {
        self.model_history
            .recent
            .iter()
            .find(|s| {
                self.provider_enabled(&s.provider)
                    && self.state.providers.iter().any(|p| {
                        p.installed
                            && !Self::setup_needed(p)
                            && p.name == s.provider
                            && (p.models.contains(&s.model) || (p.custom && p.models.is_empty()))
                    })
            })
            .cloned()
    }
}
