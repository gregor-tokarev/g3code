use super::*;
use PickerFocus::*;

impl Workspace {
    fn has_side_picker_trigger(&self, id: Id) -> bool {
        self.side_selection(id).is_some_and(|selection| {
            self.state
                .threads
                .iter()
                .find(|t| t.id == id)
                .is_some_and(|t| self.has_composer_model(t, selection))
        })
    }

    // The keyboard pickers are positioned against the model trigger. Signed-out
    // drafts without a model show the provider setup button in its place.
    pub(in crate::ui) fn has_picker_trigger(&self, window: &Window, cx: &App) -> bool {
        if let Some(Panel::Side(id)) = self.panel
            && self.side_input_focused(window, cx)
        {
            return self.has_side_picker_trigger(id);
        }
        self.current().is_some_and(|t| {
            self.queue.editing(t.id).is_some()
                || self.has_multiple_models()
                || self.has_composer_model(t, self.composer_selection())
                || self.retained_unavailable_model(t)
        })
    }

    pub(in crate::ui) fn permissions_shortcut(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.current() else {
            return;
        };
        let (side, show_standalone) = if let Some(Panel::Side(id)) = self.panel
            && self.side_input_focused(window, cx)
            && let Some(selection) = self.side_selection(id)
        {
            (Some(id), self.show_permission_chip(thread, selection))
        } else {
            let setup = self.setting_up.contains_key(&thread.id)
                && self.submissions.values().any(|s| s.0 == thread.id);
            let fresh = !thread.side_chat && self.messages.is_empty() && !thread.running && !setup;
            let has_strip = fresh || self.pref_on("composer-context", false);
            (
                None,
                has_strip || self.show_permission_chip(thread, self.composer_selection()),
            )
        };
        if show_standalone {
            self.composer_menu(Menu::Permissions, side, window, cx);
        } else {
            self.composer_menu(Menu::Models, side, window, cx);
            self.focus_picker(Mode(self.permission_index()), window, cx);
        }
    }

    pub(in crate::ui::menus) fn start_picker(
        &mut self,
        effort: bool,
        side: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Focus has already moved to the search field. The last layout still
        // tells us which of the two composer triggers opened this popup.
        let height = if side.is_some() {
            self.side_menu_bounds(Menu::Attachments)
                .unwrap_or_default()
                .size
                .height
        } else {
            self.composer_bounds.get().size.height
        };
        self.model_picker = ModelPickerState {
            outlined_trigger: self.preferences.open_model.is_some()
                && matches!(self.settings, Some("Threads" | "Projects"))
                && (self.model_picker.outlined_trigger || window.last_input_was_keyboard()),
            resting: self.preferences.open_model.is_none()
                && window.viewport_size().width < px(640.)
                && height > px(0.)
                && height < px(100.),
            side,
            setting: self.preferences.open_model.take(),
            ..Default::default()
        };
        if self.menu == Some(Menu::Permissions) {
            self.model_picker.keyboard = window.last_input_was_keyboard();
            self.focus_picker(Mode(self.permission_index()), window, cx);
            return;
        }
        let selected = self.picker_selection();
        if catalog::legacy_model(&selected.provider, &selected.model)
            && !self.favorite(&selected.provider, &selected.model)
        {
            let provider = selected.provider.clone();
            self.model_picker.expanded_legacy.insert(provider);
        }
        let providers = self.picker_entries();
        let favorites = providers.iter().any(|p| {
            !Self::setup_needed(p) && self.catalog(p).iter().any(|m| !m.hidden && m.favorite)
        });
        let needs_setup = providers
            .iter()
            .any(|p| p.name == self.picker_selection().provider && Self::setup_needed(p));
        let filter = if favorites && !needs_setup {
            "*".into()
        } else {
            providers
                .iter()
                .find(|p| p.name == self.picker_selection().provider)
                .or_else(|| providers.first())
                .map(|p| p.name.clone())
                .unwrap_or_default()
        };
        self.model_picker.filter = filter;
        self.focus_selected_model(cx);
        if effort {
            self.model_picker.keyboard = true;
            self.focus_picker(self.effort_focus(), window, cx);
        }
    }

    fn selected_model_row(&self, items: &[Item]) -> usize {
        let selected = self.picker_selection();
        // Settings seeds its cursor from the full catalog. A collapsed
        // legacy group can put it on the disclosure or past the last row.
        if self.model_picker.setting.is_some()
            && self.model_picker.filter == selected.provider
            && !self
                .model_picker
                .expanded_legacy
                .contains(&selected.provider)
            && items
                .iter()
                .any(|item| matches!(item.action, Act::ToggleLegacyModels))
            && let Some(p) = self
                .state
                .providers
                .iter()
                .find(|p| p.name == selected.provider)
            && let Some(index) = self
                .catalog(p)
                .iter()
                .filter(|entry| !entry.hidden)
                .position(|entry| entry.slug == selected.model)
        {
            match items.get(index) {
                None => return usize::MAX,
                Some(item) if matches!(item.action, Act::ToggleLegacyModels) => return index,
                // Keep Enter from selecting a different model.
                _ => {}
            }
        }
        items
            .iter()
            .position(|item| {
                matches!(&item.action, Act::Choose(choice)
                if choice.provider == selected.provider && choice.model == selected.model)
            })
            .unwrap_or_default()
    }

    // Keep Enter on the active model when opening the picker or clearing its search.
    pub(in crate::ui) fn focus_selected_model(&mut self, cx: &App) {
        let items = self.items(cx);
        self.cursor = self.selected_model_row(&items);
        self.model_picker.pointer_left_row = false;
        // The disclosure can sit just below the last visible model. Only
        // reveal it within the catalog, leaving the search field in view.
        if self.model_picker.setting.is_none()
            || items
                .get(self.cursor)
                .is_some_and(|item| matches!(item.action, Act::ToggleLegacyModels))
        {
            self.menu_scroll.scroll_to_item(self.cursor);
        }
    }

    // Reveal the highlighted row in the outer popup after the inner
    // list has scrolled. A compact popup can clip either end of the list.
    pub(in crate::ui::menus) fn reveal_picker_row(&self, index: usize, disclosure: bool) {
        let outer = &self.model_picker.popup_scroll;
        if !self
            .model_picker
            .settings_layout
            .get()
            .is_some_and(|l| l.catalog_height > l.height)
            || outer.max_offset().y <= px(0.)
        {
            return;
        }
        let Some(row) = self.menu_scroll.bounds_for_item(index) else {
            return;
        };
        let view = self.menu_scroll.bounds();
        let top = (row.top() + self.menu_scroll.offset().y).clamp(
            view.top(),
            (view.bottom() - row.size.height).max(view.top()),
        );
        let visible = outer.bounds();
        let mut offset = outer.offset();
        let bottom = top + row.size.height - px(if disclosure { 4. } else { 0. });
        offset.y += (visible.top() - top).max(px(0.)) - (bottom - visible.bottom()).max(px(0.));
        offset.y = offset.y.clamp(-outer.max_offset().y, px(0.));
        outer.set_offset(offset);
    }

    pub(in crate::ui) fn toggle_legacy_models(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let filter = self.model_picker.filter.clone();
        let folding = self.model_picker.expanded_legacy.remove(&filter);
        if !folding {
            self.model_picker.expanded_legacy.insert(filter);
        }
        // The clicked disclosure leaves the pointer when the list expands.
        // Paint the row underneath without selecting it until the mouse moves.
        // Keyboard expansion keeps the disclosure's index instead.
        self.model_picker.pointer_left_row =
            !window.last_input_was_keyboard() || folding && !self.thread_model_picker();
        // Clicking Show more or Show less does not move keyboard focus out
        // of the reasoning column. The next arrow still adjusts that level.
        if self.model_picker.focus == Models {
            self.focus_picker(Models, window, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn thread_model_picker(&self) -> bool {
        self.model_picker.setting.is_some() && matches!(self.settings, Some("Threads" | "Projects"))
    }

    // Browser focus scrolls a partially visible button just far enough to
    // expose it. A fully hidden button is centered when space permits.
    fn reveal_model_button(
        view: &ScrollHandle,
        middle: Pixels,
        half: Pixels,
        center_hidden: bool,
    ) -> Pixels {
        let bounds = view.bounds();
        let top = middle - half;
        let bottom = middle + half;
        let delta = if center_hidden && (top >= bounds.bottom() || bottom <= bounds.top()) {
            bounds.center().y - middle
        } else {
            (bounds.top() - top).max(px(0.)) - (bottom - bounds.bottom()).max(px(0.))
        };
        let old = view.offset();
        let y = (old.y + delta).clamp(-view.max_offset().y, px(0.));
        view.set_offset(point(old.x, y));
        middle + (y - old.y)
    }

    fn reveal_model_focus(&self, focus: PickerFocus, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layout) = self.model_picker.settings_layout.get() else {
            return;
        };
        let outer = &self.model_picker.popup_scroll;
        let clipped = layout.catalog_height > layout.height;
        let list = &self.menu_scroll;
        let (middle, half) = match focus {
            Favorite(i) => {
                let Some(row) = list.bounds_for_item(i) else {
                    return;
                };
                let half = px(if layout.viewport.width < px(640.) {
                    14.
                } else {
                    12.
                });
                let middle = row.center().y + list.offset().y;
                let middle = Self::reveal_model_button(list, middle, row.size.height / 2., true);
                (middle, half)
            }
            ProviderRail(i) if clipped => {
                let rail = &self.model_picker.rail_scroll;
                let Some(button) = rail.bounds_for_item(i + usize::from(i > 0)) else {
                    return;
                };
                (button.center().y + rail.offset().y, button.size.height / 2.)
            }
            Models => {
                // Focus first reveals the search box. Its active descendant
                // then scrolls back into view, even if that hides the input.
                let before = outer.offset().y;
                if clipped {
                    Self::reveal_model_button(
                        outer,
                        outer.bounds().top() + before + px(23.),
                        px(14.),
                        true,
                    );
                }
                if self.model_picker.pointer_left_row {
                    return;
                }
                let Some(row) = list.bounds_for_item(self.cursor) else {
                    return;
                };
                let half = row.size.height / 2.;
                let middle =
                    Self::reveal_model_button(list, row.center().y + list.offset().y, half, false);
                if clipped {
                    let disclosure = self
                        .items(cx)
                        .get(self.cursor)
                        .is_some_and(|item| matches!(item.action, Act::ToggleLegacyModels));
                    let inset = px(if disclosure { 2. } else { 0. });
                    Self::reveal_model_button(
                        outer,
                        middle + (outer.offset().y - before) - inset,
                        half - inset,
                        false,
                    );
                }
                return;
            }
            _ => return,
        };
        if clipped {
            let before = outer.offset();
            Self::reveal_model_button(outer, middle, half, true);
            if outer.offset() != before {
                // The hint needs the row's screen position after layout.
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }
        }
    }

    pub(super) fn focus_picker(
        &mut self,
        focus: PickerFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Tab gives the newly focused star the shared tooltip even when the
        // pointer stays over a different star. Arrows leave hover alone.
        if matches!(focus, Favorite(_))
            && self
                .hint
                .as_ref()
                .is_some_and(|h| h.trigger.starts_with("model-star-"))
        {
            self.hint = None;
        }
        let from = self.model_picker.focus;
        self.model_picker.preview = None;
        self.model_picker.focus = focus;
        self.model_picker.rail_hint_dismissed = false;
        if focus == Models {
            self.query.update(cx, |q, cx| {
                q.focus(window, cx);
                // Shift+Tab from the results selects the previous filter,
                // so typing immediately replaces it in either picker.
                if window.last_input_was_keyboard()
                    && matches!(from, Favorite(_) | EmptyModels)
                    && !q.value().is_empty()
                {
                    q.select_all(window, cx);
                }
            });
        } else if focus == SettingButton && self.model_picker.setting.is_none() {
            self.area_focus.rest_model.focus(window, cx);
        } else if focus == SettingButton
            && let Some(button) = self
                .model_picker
                .setting
                .as_ref()
                .and_then(|menu| self.preferences.model_button(menu))
        {
            button.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        let thread_picker = self.thread_model_picker();
        if thread_picker && from != focus && window.last_input_was_keyboard() {
            self.reveal_model_focus(focus, window, cx);
        }
        match focus {
            Favorite(_) if thread_picker => {}
            Favorite(i) => self.menu_scroll.scroll_to_item(i),
            Effort(i) => self.model_picker.effort_scroll.scroll_to_item(i),
            OptionRow(i) => {
                if let Some(n) = self.option_rows().iter().position(|v| *v == i) {
                    self.model_picker
                        .effort_scroll
                        .scroll_to_item(self.picker_efforts().len() + 2 * n + 1);
                }
            }
            OptionChoice(_, j) => self.model_picker.option_scroll.scroll_to_item(j),
            Access => self
                .model_picker
                .effort_scroll
                .scroll_to_item(self.picker_efforts().len() + 1),
            ProviderRail(i) => self
                .model_picker
                .rail_scroll
                .scroll_to_item(i + usize::from(i > 0)),
            Setup(i) => self.model_picker.setup_scroll.scroll_to_item(i),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn filter_models(
        &mut self,
        provider: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .model_picker
            .setting
            .as_ref()
            .is_some_and(|m| !m.allows_setup())
            && self
                .state
                .providers
                .iter()
                .any(|p| p.name == provider && Self::setup_needed(p))
        {
            self.focus_picker(Models, window, cx);
            return;
        }
        // Clicking the active rail icon focuses search without changing
        // the currently highlighted row or the provider's scroll positions.
        if self.model_picker.filter == provider && self.query.read(cx).value().is_empty() {
            self.focus_picker(Models, window, cx);
            return;
        }
        self.model_picker.filter = provider;
        self.model_picker.setup_scroll.set_offset(Point::default());
        self.cursor = 0;
        self.menu_scroll.set_offset(Point::default());
        self.query.update(cx, |q, cx| q.set_value("", window, cx));
        if self.thread_model_picker() && !self.model_items("").is_empty() {
            self.model_picker.revisited_catalog = true;
        }
        self.model_picker.hovered_row = None;
        self.focus_selected_model(cx);
        self.focus_picker(Models, window, cx);
    }

    pub(super) fn choose_permission(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = Selection {
            permission: MODES[index].0.clone(),
            ..self.picker_selection().clone()
        };
        if self.menu == Some(Menu::Models) {
            self.model_picker.keyboard = true;
            self.apply_picker_choice(selection, Some(Permissions), window, cx);
        } else {
            self.act(Act::Choose(selection), window, cx);
        }
    }

    pub(super) fn apply_picker_choice(
        &mut self,
        selection: Selection,
        focus: Option<PickerFocus>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.model_picker.setting.is_some() && self.unavailable_model(&selection) {
            return;
        }
        if let Some(mut setting) = self.model_picker.setting.take() {
            setting.current = selection.clone();
            self.save_thread_model(setting.target, Some(selection));
            let button = self.preferences.model_button(&setting);
            if (self.model_picker.keyboard || self.model_picker.outlined_trigger)
                && !setting.align_left()
            {
                self.preferences.model_return = Some(setting);
            }
            self.act(Act::Dismiss, window, cx);
            if let Some(button) = button {
                button.focus(window, cx);
            }
            return;
        }
        // The docked picker stays open so one visit can set model, effort and speed.
        if focus.is_none()
            && self.model_picker.side.is_none()
            && let Some(id) = self.selected
        {
            self.multiple_models.remove(&id);
        }
        if self.picker_selection() != &selection {
            self.apply_selection(self.model_picker.side, selection);
        }
        let next = focus.unwrap_or_else(|| self.effort_focus());
        // A click transfers focus to reasoning without a keyboard highlight.
        // The next arrow key reveals the cursor at the new level.
        if next == Models {
            self.model_picker.pointer_left_row = true;
        }
        self.focus_picker(next, window, cx);
    }

    fn effort_focus(&self) -> PickerFocus {
        let levels = self.picker_efforts();
        if levels.is_empty() {
            Models
        } else {
            let current = self.resolved_effort(self.picker_selection());
            Effort(
                levels
                    .iter()
                    .position(|l| l.as_str() == current)
                    .unwrap_or(0),
            )
        }
    }

    fn choose_row(
        &mut self,
        i: usize,
        model_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(item) = self.items(cx).into_iter().nth(i) {
            match item.action {
                Act::Choose(sel) => self.apply_picker_choice(sel, None, window, cx),
                action if !model_only => self.activate(action, window, cx),
                _ => {}
            }
        }
    }

    pub(super) fn toggle_picker_model(
        &mut self,
        choice: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.draft_model_picker() {
            self.toggle_draft_model(choice);
            self.model_picker.pointer_left_row = false;
            self.focus_picker(Models, window, cx);
            cx.notify();
        } else {
            self.apply_picker_choice(choice, None, window, cx);
        }
    }

    // Both pickers expose the stars inside their model rows as tab stops.
    // The disclosure and disabled choices have no interactive star.
    fn model_list_stops(&self, cx: &App) -> Vec<PickerFocus> {
        let searching = !self.query.read(cx).value().trim().is_empty();
        let providers = self.picker_entries();
        let items = self.items(cx);
        let empty = items.is_empty();
        let count = self.setup_providers(&providers, searching, empty).len();
        let mut order = vec![Models];
        // After switching back to a populated tab, setup links are next
        // in the tab order. Resizing alone leaves the original stop intact.
        let direct_setup = count > 0
            && self.thread_model_picker()
            && self.model_picker.revisited_catalog
            && self
                .model_picker
                .setting
                .as_ref()
                .is_some_and(|m| !m.for_titles());
        if empty && !direct_setup && (!searching || !self.model_items("").is_empty()) {
            order.push(EmptyModels);
        }
        for (i, item) in items.iter().enumerate() {
            if let Act::Choose(s) = &item.action
                && !s.model.is_empty()
                && (self.model_picker.setting.is_none() || !self.unavailable_model(s))
            {
                order.push(Favorite(i));
            }
        }
        order.extend((0..count).map(Setup));
        order
    }

    // In thread settings, Tab continues through setup links and then returns
    // to the next setting. The composer has its own controls after the list.
    fn thread_picker_tab(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let searching = !self.query.read(cx).value().trim().is_empty();
        let rail = !searching && !self.picker_entries().is_empty();
        let focus = self.model_picker.focus;
        let next = match (focus, back) {
            // The trigger belongs to the popup's tab order until we leave it.
            (Models, true) | (SettingButton | RemovedFavorite, false) if rail => {
                Some(ProviderRail(self.rail_index()))
            }
            (ProviderRail(_) | Models | RemovedFavorite, true) => Some(SettingButton),
            (SettingButton | ProviderRail(_), false) | (EmptyModels, true) => Some(Models),
            (Models | EmptyModels | Favorite(_) | Setup(_), _) => {
                let order = self.model_list_stops(cx);
                order
                    .iter()
                    .position(|f| *f == focus)
                    .and_then(|i| i.checked_add_signed(if back { -1 } else { 1 }))
                    .and_then(|i| order.get(i).copied())
            }
            _ => None,
        };
        if let Some(next) = next {
            self.focus_picker(next, window, cx);
            return;
        }
        self.preferences.model_return = self.model_picker.setting.take();
        self.act(Act::Dismiss, window, cx);
        self.tab_from_model(back, window, cx);
    }

    pub(super) fn toggle_picker_favorite(
        &mut self,
        i: usize,
        key: String,
        value: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state
            .options
            .preferences
            .insert(key.clone(), value.to_string());
        self.save_settings();
        let items = self.items(cx);
        self.cursor = items.len().saturating_sub(1).min(i);
        // Favoriting can move a row to the top. Keep keyboard focus on that
        // same button unless it disappeared from the Favorites list.
        let focus = if self.model_picker.focus == Favorite(i)
            && let Some(index) = items.iter().position(|item| {
                matches!(&item.action, Act::Choose(s) if format!("favorite.{}.{}", s.provider, s.model) == key)
            }) {
            self.cursor = index;
            Favorite(index)
        } else if self.thread_model_picker()
            && self.model_picker.focus == Favorite(i)
            && window.last_input_was_keyboard()
        {
            // The focused button disappeared. Tab resumes at the provider
            // rail and Shift+Tab returns to the picker trigger.
            RemovedFavorite
        } else {
            Models
        };
        self.focus_picker(focus, window, cx);
    }

    fn picker_tab(&self, back: bool, cx: &App) -> PickerFocus {
        let focus = self.model_picker.focus;
        if matches!(focus, Mode(_)) {
            return Permissions;
        }
        let effort = self.effort_focus();
        let docked = self.model_picker.setting.is_none();
        let mut order = if docked {
            self.model_list_stops(cx)
        } else {
            vec![Models]
        };
        if docked && effort != Models {
            order.push(effort);
        }
        let controls = self.model_controls(self.picker_selection());
        if docked {
            order.extend(self.option_rows().into_iter().map(OptionRow));
        }
        if docked && controls.standard_access {
            order.push(Access);
        }
        if docked {
            order.extend(Tier::available(&controls).map(Speed));
        }
        if docked
            && self
                .picker_selection()
                .supports_ultracode(self.driver_for(&self.picker_selection().provider))
        {
            order.push(Ultracode);
        }
        if docked {
            order.push(Permissions);
            if !self.model_picker.is_side() {
                order.push(SettingButton);
            }
        }
        if self.query.read(cx).value().trim().is_empty() && !self.picker_entries().is_empty() {
            order.push(ProviderRail(self.rail_index()));
        }
        let i = order
            .iter()
            .position(|f| {
                std::mem::discriminant(f) == std::mem::discriminant(&focus)
                    && (!matches!(focus, Favorite(_) | Setup(_) | Speed(_) | OptionRow(_))
                        || *f == focus)
            })
            .unwrap_or(0);
        order[(i + if back { order.len() - 1 } else { 1 }) % order.len()]
    }

    fn rail_index(&self) -> usize {
        self.picker_entries()
            .iter()
            .position(|p| p.name == self.model_picker.filter && self.rail_available(p))
            .map_or(0, |i| i + 1)
    }

    fn rail_available(&self, provider: &Provider) -> bool {
        !self
            .model_picker
            .setting
            .as_ref()
            .is_some_and(|m| !m.allows_setup())
            || !Self::setup_needed(provider)
    }

    fn next_rail_index(&self, current: usize, down: bool) -> usize {
        let providers = self.picker_entries();
        let count = providers.len() + 1;
        (1..=count)
            .map(|offset| (current + if down { offset } else { count - offset }) % count)
            .find(|&i| i == 0 || self.rail_available(providers[i - 1]))
            .unwrap_or(0)
    }

    pub(super) fn toggle_ultracode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut next = self.picker_selection().clone();
        if next.supports_ultracode(self.driver_for(&next.provider)) {
            next.ultracode = !next.ultracode;
            self.apply_picker_choice(next, Some(Ultracode), window, cx);
        }
    }

    fn rail_name(&self, i: usize) -> Option<String> {
        if i == 0 {
            return Some("*".into());
        }
        self.picker_entries().get(i - 1).map(|p| p.name.clone())
    }

    // Only selectable models receive a number. Legacy disclosure rows and
    // unavailable choices in Settings do not consume a jump shortcut.
    pub(super) fn picker_jumps<'a>(
        &'a self,
        items: &[Item],
    ) -> std::vec::IntoIter<(usize, &'a str)> {
        let commands = shortcuts::COMMANDS
            .iter()
            .filter(|(id, _, _)| id.starts_with("modelPicker.jump."));
        items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let Act::Choose(sel) = &item.action else {
                    return None;
                };
                (!sel.model.is_empty()
                    && !(self.model_picker.setting.is_some() && self.unavailable_model(sel)))
                .then_some(i)
            })
            .zip(commands)
            .map(|(i, (id, _, _))| (i, self.binding(id)))
            .collect::<Vec<_>>()
            .into_iter()
    }

    pub(in crate::ui) fn picker_key(
        &mut self,
        k: &Keystroke,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let focus = self.model_picker.focus;
        let key = k.key.as_str();
        let mods = k.modifiers;
        let plain = !mods.alt && !mods.control && !mods.platform;
        let down = matches!(key, "down" | "right");
        let nested = self.menu == Some(Menu::Models);
        if nested
            && key != "escape"
            && self
                .model_picker
                .setting
                .as_ref()
                .is_some_and(|s| self.preferences.model_button_clipped(s))
        {
            // Never commit an invisible selection after a resize.
            return !(primary && key == "q");
        }
        let thread_picker = self.thread_model_picker();
        // Moving the pointer can clear the row highlight without changing
        // which outline to restore on the settings button.
        self.model_picker.outlined_trigger |= thread_picker;
        if thread_picker && key == "escape" {
            match focus {
                Favorite(_) => return true,
                ProviderRail(_) if !self.model_picker.rail_hint_dismissed => {
                    self.model_picker.rail_hint_dismissed = true;
                    cx.notify();
                    return true;
                }
                _ => {}
            }
        }
        let command = self.bound_command(&shortcuts::chord(k), window, cx);
        let entering_modes = !nested && !self.model_picker.keyboard;
        if focus == Models && self.model_picker.pointer_left_row {
            // Once the highlight is gone, neither Right nor Enter should
            // commit a model the pointer crossed. Returning from reasoning
            // or the provider rail must also leave the list unselected.
            self.cursor = usize::MAX;
            if plain && key == "enter" {
                return true;
            }
        }
        self.model_picker.keyboard = true;
        self.model_picker.pointer_left_row = false;
        let can_open_models = || {
            self.model_picker.side.map_or_else(
                || self.has_picker_trigger(window, cx),
                |id| self.has_side_picker_trigger(id),
            )
        };
        let next = if key == "escape"
            || (focus == SettingButton && plain && matches!(key, "space" | "enter"))
        {
            if let OptionChoice(i, _) = focus {
                OptionRow(i)
            } else if focus == AccessChoice {
                Access
            } else if nested && matches!(focus, Mode(_)) {
                Permissions
            } else {
                self.preferences.model_return =
                    self.model_picker.setting.take().filter(|m| !m.align_left());
                self.act(Act::Dismiss, window, cx);
                if let Some(button) = self
                    .preferences
                    .model_return
                    .as_ref()
                    .and_then(|menu| self.preferences.model_button(menu))
                {
                    button.focus(window, cx);
                }
                return true;
            }
        } else if command == Some("composer.model") {
            if nested || !can_open_models() {
                self.act(Act::Dismiss, window, cx);
            } else {
                self.composer_menu(Menu::Models, self.model_picker.side, window, cx);
            }
            return true;
        } else if self.model_picker.setting.is_none() && command == Some("composer.effort") {
            if !nested {
                if can_open_models() {
                    self.composer_menu(Menu::Effort, self.model_picker.side, window, cx);
                } else {
                    self.act(Act::Dismiss, window, cx);
                }
                return true;
            }
            let target = self.effort_focus();
            if matches!(
                focus,
                Effort(_) | Access | AccessChoice | OptionRow(_) | OptionChoice(_, _)
            ) || target == focus
            {
                self.act(Act::Dismiss, window, cx);
                return true;
            }
            target
        } else if self.model_picker.setting.is_none() && command == Some("composer.permissions") {
            if matches!(focus, Mode(_)) {
                self.act(Act::Dismiss, window, cx);
                return true;
            }
            Mode(self.permission_index())
        } else if let Mode(i) = focus {
            // Only the keyboard cursor can confirm a permission. Hover is a preview.
            match key {
                "enter" | "space" if plain && !mods.shift => {
                    self.choose_permission(i, window, cx);
                    return true;
                }
                "left" => Mode(i.saturating_sub(1)),
                "right" => Mode((i + 1).min(MODES.len() - 1)),
                "home" => Mode(0),
                "end" => Mode(MODES.len() - 1),
                "down" if entering_modes => Mode(0),
                "up" if entering_modes => Mode(MODES.len() - 1),
                "up" | "down" => Mode((i + if down { 1 } else { MODES.len() - 1 }) % MODES.len()),
                "tab" if plain && nested => Permissions,
                "tab" if plain => {
                    let draft =
                        !self.model_picker.is_side() && self.current().is_some_and(|t| t.unsent);
                    self.act(Act::Dismiss, window, cx);
                    if draft {
                        self.area_focus.rest_permission.focus(window, cx);
                        if !mods.shift {
                            self.draft_strip_key(k, window, cx);
                        }
                    }
                    return true;
                }
                _ => return !(primary && key == "q"),
            }
        } else if command == Some("modelPicker.previousProvider")
            || command == Some("modelPicker.nextProvider")
        {
            let i = self.next_rail_index(
                self.rail_index(),
                command == Some("modelPicker.nextProvider"),
            );
            if let Some(provider) = self.rail_name(i) {
                self.filter_models(provider, window, cx);
            }
            return true;
        } else if let Some(n) = command
            .and_then(|id| id.strip_prefix("modelPicker.jump."))
            .and_then(|n| n.parse::<usize>().ok())
        {
            let index = self
                .picker_jumps(&self.items(cx))
                .nth(n - 1)
                .map(|(row, _)| row);
            if let Some(i) = index {
                self.choose_row(i, true, window, cx);
            }
            return true;
        } else if !plain {
            return matches!(key, "enter" | "up" | "down");
        } else if key == "tab" {
            if self.model_picker.setting.is_none()
                && !self.model_picker.is_side()
                && ((focus == Permissions && !mods.shift) || (focus == SettingButton && mods.shift))
            {
                self.act(Act::Dismiss, window, cx);
                self.area_focus.rest_model.focus(window, cx);
                if !self.draft_strip_key(k, window, cx) {
                    if mods.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                }
                return true;
            }
            if thread_picker {
                self.thread_picker_tab(mods.shift, window, cx);
                return true;
            }
            self.picker_tab(mods.shift, cx)
        } else {
            match focus {
                Models => {
                    let query = self.query.read(cx);
                    match key {
                        // Keyboard collapse keeps the old disclosure position,
                        // now outside the list. Up clears it before wrapping.
                        "up" if thread_picker
                            && self.cursor != usize::MAX
                            && self.cursor >= self.items(cx).len() =>
                        {
                            self.cursor = usize::MAX;
                            return true;
                        }
                        "home" | "end" if !mods.shift => {
                            let before = self.menu_scroll.offset();
                            self.cursor = usize::MAX;
                            self.move_menu_selection(key == "end", cx);
                            // End stops at the bottom of the model list before
                            // the disclosure's six pixels of trailing padding.
                            if thread_picker
                                && key == "end"
                                && self.items(cx).last().is_some_and(|item| {
                                    matches!(item.action, Act::ToggleLegacyModels)
                                })
                            {
                                let mut offset = self.menu_scroll.offset();
                                offset.y = (offset.y + px(6.)).min(before.y);
                                self.menu_scroll.set_offset(offset);
                            }
                            cx.notify();
                            // The caret moves to the same end of the input.
                            return false;
                        }
                        "pageup" | "pagedown" if !mods.shift => {
                            let popup = &self.model_picker.popup_scroll;
                            if key == "pageup" {
                                popup.set_offset(Point::default());
                            } else {
                                popup.scroll_to_bottom();
                            }
                            cx.notify();
                            return true;
                        }
                        "left"
                            if query.value().is_empty()
                                && !mods.shift
                                && !self.picker_entries().is_empty() =>
                        {
                            ProviderRail(self.rail_index())
                        }
                        "right"
                            if self.model_picker.setting.is_none()
                                && !mods.shift
                                && query.selected_range().start == query.value().len() =>
                        {
                            if let Some(Item {
                                action: Act::Choose(sel),
                                ..
                            }) = self.items(cx).into_iter().nth(self.cursor)
                            {
                                self.apply_picker_choice(sel, None, window, cx);
                            } else {
                                self.focus_picker(self.effort_focus(), window, cx);
                            }
                            return true;
                        }
                        "enter" => {
                            if mods.shift
                                && let Some(Item {
                                    action: Act::Choose(sel),
                                    ..
                                }) = self.items(cx).into_iter().nth(self.cursor)
                            {
                                self.toggle_picker_model(sel, window, cx);
                                return true;
                            }
                            self.choose_row(self.cursor, false, window, cx);
                            return true;
                        }
                        // The regular menu handler already wraps Up/Down and scrolls the list.
                        _ => return false,
                    }
                }
                ProviderRail(i) => match key {
                    "right" => Models,
                    "up" | "down" => ProviderRail(self.next_rail_index(i, down)),
                    "enter" | "space" => {
                        if let Some(provider) = self.rail_name(i) {
                            self.filter_models(provider, window, cx);
                        }
                        return true;
                    }
                    _ => return true,
                },
                SettingButton | RemovedFavorite => return true,
                Favorite(i) => {
                    if matches!(key, "enter" | "space")
                        && let Some(Item {
                            action: Act::Choose(sel),
                            ..
                        }) = self.items(cx).get(i)
                    {
                        let key = format!("favorite.{}.{}", sel.provider, sel.model);
                        self.toggle_picker_favorite(
                            i,
                            key.clone(),
                            !self.pref_on(&key, false),
                            window,
                            cx,
                        );
                    }
                    return true;
                }
                EmptyModels | Setup(_) => {
                    if matches!(key, "enter" | "space")
                        && let Setup(i) = focus
                    {
                        let providers = self.picker_entries();
                        if let Some(p) = self
                            .setup_providers(&providers, false, self.items(cx).is_empty())
                            .get(i)
                        {
                            self.open_picker_setup(p.name.clone(), window, cx);
                        }
                    }
                    return true;
                }
                Effort(i) => {
                    let levels = self.picker_efforts();
                    let n = levels.len();
                    match key {
                        "left" => Models,
                        "up" => Effort(i.saturating_sub(1)),
                        "down" if i + 1 >= n && !self.option_rows().is_empty() => {
                            OptionRow(self.option_rows()[0])
                        }
                        "down"
                            if i + 1 >= n
                                && self.model_controls(self.picker_selection()).standard_access =>
                        {
                            Access
                        }
                        "down" => Effort((i + 1).min(n.saturating_sub(1))),
                        "space" | "enter" => {
                            if let Some(level) = levels.get(i) {
                                let sel = Selection {
                                    effort: level.clone(),
                                    ..self.picker_selection().clone()
                                };
                                self.apply_picker_choice(sel, Some(focus), window, cx);
                            }
                            return true;
                        }
                        _ if key.len() == 1 => {
                            let next = (1..=n).map(|offset| (i + offset) % n).find(|&j| {
                                effort_display(&levels[j])
                                    .to_lowercase()
                                    .starts_with(&key.to_lowercase())
                            });
                            Effort(next.unwrap_or(i))
                        }
                        _ => return true,
                    }
                }
                OptionRow(i) => {
                    let rows = self.option_rows();
                    let pos = rows.iter().position(|&v| v == i).unwrap_or_default();
                    match key {
                        "left" => Models,
                        "up" if pos > 0 => OptionRow(rows[pos - 1]),
                        "up" => self
                            .picker_efforts()
                            .len()
                            .checked_sub(1)
                            .map(Effort)
                            .unwrap_or(Models),
                        "down" => rows.get(pos + 1).copied().map(OptionRow).unwrap_or(focus),
                        "right" | "space" | "enter" => {
                            self.activate_option(i, None, window, cx);
                            return true;
                        }
                        _ => return true,
                    }
                }
                OptionChoice(i, j) => {
                    let options = self.custom_options(self.picker_selection());
                    let count = options.get(i).map_or(0, |opt| opt.choices.len());
                    match key {
                        "left" => OptionRow(i),
                        "up" if count > 0 => OptionChoice(i, (j + count - 1) % count),
                        "down" if count > 0 => OptionChoice(i, (j + 1) % count),
                        "space" | "enter" => {
                            self.activate_option(i, Some(j), window, cx);
                            return true;
                        }
                        _ => return true,
                    }
                }
                Access => match key {
                    "left" => Models,
                    "up" => Effort(self.picker_efforts().len().saturating_sub(1)),
                    "right" | "space" | "enter" => AccessChoice,
                    _ => return true,
                },
                AccessChoice => match key {
                    "left" | "space" | "enter" => Access,
                    _ => return true,
                },
                Speed(tier) => match key {
                    "left" | "right" => {
                        let options: Vec<_> =
                            Tier::available(&self.model_controls(self.picker_selection()))
                                .collect();
                        let i = options.iter().position(|t| *t == tier).unwrap_or(0);
                        let next = if down { i + 1 } else { i.saturating_sub(1) };
                        Speed(options.get(next).copied().unwrap_or(tier))
                    }
                    "enter" | "space" => {
                        let sel = tier.apply(self.picker_selection());
                        self.apply_picker_choice(sel, Some(focus), window, cx);
                        return true;
                    }
                    _ => return true,
                },
                Ultracode => {
                    if matches!(key, "space" | "enter") {
                        self.toggle_ultracode(window, cx);
                    }
                    return true;
                }
                Permissions => match key {
                    "up" | "down" | "space" | "enter" => Mode(self.permission_index()),
                    _ => return true,
                },
                Mode(_) => unreachable!(),
            }
        };
        self.focus_picker(next, window, cx);
        true
    }
}
