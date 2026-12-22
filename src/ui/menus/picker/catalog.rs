use super::*;
use unicode_normalization::UnicodeNormalization;

// "legacy" entries in the upstream server's provider/model-manifest.json.
// Classification belongs to the serving provider. A Claude model offered
// through Codex can have a different status than the native Claude one.
pub(super) fn legacy_model(provider: &str, model: &str) -> bool {
    match provider {
        "Codex" => matches!(
            model,
            "gpt-6-sol"
                | "gpt-5.6-sol"
                | "gpt-5.6-terra"
                | "gpt-5.6-luna"
                | "gpt-5.5"
                | "gpt-5.4-mini"
                | "gpt-5.3-codex-spark"
        ),
        "Claude" => matches!(
            model,
            "claude-fable-5-1"
                | "claude-fable-5"
                | "claude-opus-5"
                | "claude-opus-4-8"
                | "claude-opus-4-7"
                | "claude-opus-4-6"
                | "claude-opus-4-5"
                | "claude-sonnet-5"
                | "claude-sonnet-4-6"
                | "claude-haiku-4-5"
        ),
        "Antigravity" => matches!(
            model,
            "gemini-3.7-flash-high"
                | "gemini-3.7-flash-medium"
                | "gemini-3.7-flash-low"
                | "gemini-3.6-flash-high"
                | "gemini-3.6-flash-medium"
                | "gemini-3.6-flash-low"
                | "gemini-pro-agent"
                | "gemini-3.1-pro-low"
        ),
        _ => false,
    }
}

fn picker_label(model: &str) -> String {
    if model.starts_with("claude-") {
        let name = model_name(model);
        if let Some((family, version)) = name.split_once(' ')
            && matches!(family, "Haiku" | "Sonnet" | "Opus")
            && (version == "4" || version.starts_with("4."))
        {
            return format!("Claude {version} {family}");
        }
        if let Some(name) = name.strip_suffix(" High") {
            return format!("Claude {name} (High)");
        }
        return format!("Claude {name}");
    }
    let name = model_name(model);
    if model.starts_with("gpt-") {
        format!("GPT {name}")
    } else {
        name
    }
}

// T3 ranks a token by its best matching field. Prefer words to partial
// substrings and only allow a non-contiguous match for three or more letters.
fn token_score(field: &str, token: &str) -> Option<i64> {
    if field == token {
        return Some(0);
    }
    if field.starts_with(token) {
        return Some(2);
    }
    if field.contains(token) {
        let boundary = field
            .match_indices(token)
            .any(|(i, _)| field[..i].ends_with([' ', '-', '_', '/']));
        return Some(if boundary { 4 } else { 6 });
    }
    if token.encode_utf16().count() < 3 {
        return None;
    }
    let mut chars = field.encode_utf16();
    let mut score = 100;
    for (i, ch) in token.encode_utf16().enumerate() {
        let skipped = chars.position(|c| c == ch)?;
        if i > 0 {
            score += skipped as i64 * 4;
        }
    }
    Some(score)
}

pub(in crate::ui) fn model_rank(
    query: &str,
    title: &str,
    provider: &str,
    display_name: &str,
    slug: &str,
    favorite: bool,
) -> Option<i64> {
    if query.is_empty() {
        return Some(0);
    }
    let normalized = |s: &str| s.trim().to_lowercase().nfc().collect::<String>();
    let name = normalized(title);
    // A model may have a separately reported short name. A shortened
    // trigger caption is not searchable metadata. Repeating it here creates
    // false cross-word matches, e.g. "Sol" across two copies of "Opus".
    if name == query {
        return Some(-1000);
    }
    let driver = normalized(if provider == "Claude" {
        "claudeAgent"
    } else {
        provider
    });
    let display_name = normalized(display_name);
    let combined = format!("{name} {driver} {display_name}");
    let slug = normalized(slug);
    let fields = [
        (&name, 0),
        (&driver, 30),
        (&display_name, 40),
        (&combined, 50),
        (&slug, 60),
    ];
    let mut score = if favorite { -24 } else { 0 };
    for token in query.split_whitespace() {
        score += fields
            .iter()
            .filter_map(|(field, base)| token_score(field, token).map(|s| s + base))
            .min()?;
    }
    Some(score)
}

impl Workspace {
    pub(in crate::ui) fn setup_needed(p: &Provider) -> bool {
        matches!(p.driver_name(), "Claude" | "Codex")
            && (!p.installed
                || p.health.probe_exit.is_some()
                || (!p.ready && p.health.checked_at != 0 && !p.health.auth_unknown))
    }

    pub(in crate::ui) fn current_model(p: &Provider, id: &str) -> bool {
        !legacy_model(p.driver_name(), id)
    }

    pub(in crate::ui) fn picker_providers(&self) -> Vec<&Provider> {
        self.provider_entries(false)
    }

    // Setup tabs are reachable through the composer and settings, but must
    // never become automatic defaults just because the provider is enabled.
    pub(super) fn picker_entries(&self) -> Vec<&Provider> {
        self.provider_entries(true)
    }

    fn provider_entries(&self, with_setup: bool) -> Vec<&Provider> {
        // A CLI-created thread can predate desktop configuration. Offer
        // setup, never usable defaults, for the affected built-in agents.
        let retained = with_setup
            && self.model_picker.setting.is_none()
            && self
                .current()
                .is_some_and(|t| !t.unsent || self.model_history.has_model_seed(t))
            && self
                .state
                .providers
                .iter()
                .any(|p| p.name == self.picker_selection().provider && Self::setup_needed(p));
        // Onboarding can configure just one agent. Thread settings still
        // show setup for other built-ins unless explicitly switched off.
        let offer_setup = retained || self.thread_model_picker();
        let mut providers = self
            .state
            .providers
            .iter()
            .filter(|p| {
                if !Self::setup_needed(p) {
                    return p.installed && self.provider_enabled(&p.name);
                }
                let unconfigured = !p.custom
                    && !self
                        .state
                        .options
                        .preferences
                        .contains_key(&format!("agent.{}", p.name));
                with_setup
                    && (self.provider_enabled(&p.name)
                        || (offer_setup
                            && unconfigured
                            && (matches!(p.name.as_str(), "Codex" | "Claude")
                                || p.name == self.picker_selection().provider)))
            })
            .filter(|p| {
                !self
                    .model_picker
                    .setting
                    .as_ref()
                    .is_some_and(|m| m.for_titles())
                    || (!p.custom && matches!(p.name.as_str(), "Codex" | "Claude"))
            })
            .collect::<Vec<_>>();
        if self
            .model_picker
            .setting
            .as_ref()
            .is_some_and(|m| m.includes_generators())
        {
            providers.extend(
                self.state
                    .generators
                    .iter()
                    .filter(|g| g.enabled)
                    .map(|g| &g.catalog),
            );
        }
        // Keep the rail stable when the user switches providers.
        providers.sort_by_key(|p| match p.name.as_str() {
            "Codex" => 0,
            "Claude" => 1,
            _ => 2,
        });
        providers
    }

    pub(in crate::ui) fn favorite(&self, provider: &str, model: &str) -> bool {
        !model.is_empty()
            && model != "default"
            && self.pref_on(&format!("favorite.{provider}.{model}"), false)
    }

    pub(in crate::ui) fn catalog_label(&self, p: &Provider, model: &str) -> String {
        p.model_labels
            .get(model)
            .cloned()
            .unwrap_or_else(|| picker_label(model))
    }

    pub(in crate::ui) fn picker_efforts(&self) -> Vec<String> {
        self.selection_efforts(self.picker_selection())
    }

    pub(in crate::ui) fn selection_efforts(&self, selection: &Selection) -> Vec<String> {
        if self.unavailable_model(selection) {
            return Vec::new();
        }
        let options = self.custom_options(selection);
        if !options.is_empty() {
            let driver = self.driver_for(&selection.provider);
            return options
                .iter()
                .find(|d| d.reasoning(driver))
                .into_iter()
                .flat_map(|d| d.choices.iter().map(|c| c.id.clone()))
                .collect();
        }
        self.state
            .providers
            .iter()
            .find(|p| p.name == selection.provider)
            .map(|p| {
                p.efforts_for(self.model_option_source(p, &selection.model))
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(in crate::ui::menus) fn model_items(&self, query: &str) -> Vec<Item> {
        let query = query
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .nfc()
            .collect::<String>();
        let mut ranked = Vec::new();
        let mut legacy = Vec::new();
        let filter = &self.model_picker.filter;
        let selected = self.picker_selection();
        for p in self.picker_entries() {
            if query.is_empty() && filter != "*" && filter != &p.name {
                continue;
            }
            let display_name = self.state.generator(&p.name).map_or_else(
                || self.preference(&format!("provider-label.{}", p.name), &p.name),
                |g| g.name.as_str(),
            );
            let keep_current = selected.provider == p.name
                && (self.model_picker.setting.is_some()
                    || self.model_picker.is_side()
                    || self
                        .current()
                        .is_some_and(|t| !t.unsent || self.model_history.has_model_seed(t)));
            // A refresh or expired sign-in can remove the saved model from
            // a runtime catalog. Keep the ID in saved preferences and chats.
            if keep_current
                && self.unavailable_model(selected)
                && !self
                    .model_picker
                    .setting
                    .as_ref()
                    .is_some_and(|menu| menu.for_titles() && self.saved_custom_model(selected))
            {
                let favorite = self.favorite(&p.name, &selected.model);
                if (!query.is_empty() || filter != "*" || favorite)
                    && let Some(score) = model_rank(
                        &query,
                        &selected.model,
                        p.driver_name(),
                        display_name,
                        &selected.model,
                        favorite,
                    )
                {
                    ranked.push((
                        score,
                        !favorite,
                        Item {
                            icon: if favorite { "star" } else { "bot" },
                            title: selected.model.clone(),
                            hint: p.name.clone(),
                            action: Act::Choose(selected.clone()),
                        },
                    ));
                }
            }
            if Self::setup_needed(p) {
                continue;
            }
            // An ACP agent can manage its own model without publishing a catalog.
            // Offer the agent itself without inventing a model or a favorite.
            let catalog = self.catalog(p);
            if p.models.is_empty() && catalog.is_empty() && filter == &p.name && query.is_empty() {
                ranked.push((
                    0,
                    true,
                    Item {
                        icon: "bot",
                        title: format!("Use {display_name}"),
                        hint: p.name.clone(),
                        action: Act::Choose(p.selection_for("", selected)),
                    },
                ));
            }
            for entry in catalog {
                if entry.hidden && !(keep_current && entry.slug == selected.model) {
                    continue;
                }
                let model = entry.slug.as_str();
                let favorite = entry.favorite;
                if query.is_empty() && filter == "*" && !favorite {
                    continue;
                }
                let title = entry.name;
                let Some(score) = model_rank(
                    &query,
                    &title,
                    p.driver_name(),
                    display_name,
                    model,
                    favorite,
                ) else {
                    continue;
                };
                let remembered = if self.model_picker.setting.is_none()
                    && (p.name != selected.provider || model != selected.model)
                {
                    self.model_history.options_for(&p.name, model).or_else(|| {
                        self.state
                            .threads
                            .iter()
                            .find(|t| {
                                Some(t.id) == self.model_picker.side.or(self.selected)
                                    && t.selection.provider == p.name
                                    && t.selection.model == model
                            })
                            .map(|t| &t.selection)
                    })
                } else {
                    None
                };
                let mut selection = self.choose_model(p, model, remembered.unwrap_or(selected));
                if remembered.is_some() {
                    // Recalling a model must not carry over tool permissions or mode.
                    selection.permission = selected.permission.clone();
                    selection.plan = selected.plan;
                    let source = self.model_option_source(p, model);
                    if p.driver_name() == "Codex"
                        && self.custom_options(&selection).is_empty()
                        && !p.efforts_for(source).contains(&selection.effort.as_str())
                    {
                        selection.effort = p.selection_for(source, &Selection::default()).effort;
                    }
                }
                let item = Item {
                    icon: if favorite { "star" } else { "bot" },
                    title,
                    hint: p.name.clone(),
                    action: Act::Choose(selection),
                };
                if query.is_empty() && !favorite && legacy_model(p.driver_name(), model) {
                    legacy.push(item);
                } else {
                    ranked.push((score, !favorite, item));
                }
            }
        }
        ranked.sort_by_key(|(score, normal, _)| (*score, *normal));
        let mut rows = ranked
            .into_iter()
            .map(|(_, _, item)| item)
            .collect::<Vec<_>>();
        if filter != "*" && query.is_empty() {
            if !legacy.is_empty() {
                let expanded = self.model_picker.expanded_legacy.contains(filter);
                if expanded {
                    rows.extend(legacy);
                }
                rows.push(Item {
                    icon: if expanded {
                        "chevron-up"
                    } else {
                        "chevron-down"
                    },
                    title: if expanded { "Show less" } else { "Show more" }.into(),
                    hint: String::new(),
                    action: Act::ToggleLegacyModels,
                });
            }
            if filter == &selected.provider
                && self.state.providers.iter().any(|p| {
                    &p.name == filter && !Self::setup_needed(p) && (p.custom || p.models.is_empty())
                })
            {
                rows.push(Item {
                    icon: "pencil",
                    title: "Custom model ID".into(),
                    hint: self.picker_selection().provider.clone(),
                    action: Act::Menu(Menu::Field(Field::Model)),
                });
            }
        }
        rows
    }
}
