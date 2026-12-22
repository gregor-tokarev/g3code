use super::*;
use crate::usage::{Price, Prices};

mod view;

const HEADERS: [&str; 6] = [
    "Model ID",
    "Map to",
    "Input",
    "Output",
    "Cache read",
    "Cache write",
];

pub(super) struct Editor {
    pub targets: Vec<Destination>,
    saved: HashSet<Id>,
    pub apply: FocusHandle,
    dialog: FocusHandle,
    add: FocusHandle,
    close: FocusHandle,
    discard: FocusHandle,
    save: FocusHandle,
    horizontal: ScrollHandle,
    vertical: ScrollHandle,
    rows: Vec<Row>,
    pending: Option<Id>,
    status: Option<Result<String, String>>,
}

pub(super) struct Destination {
    pub id: Id,
    pub label: String,
    pub disabled: Option<&'static str>,
    pub selected: bool,
    original: Prices,
    expected: Option<String>,
}

struct Row {
    mixed: [bool; 6],
    edited_mixed: bool,
    fields: [Entity<InputState>; 6],
    original: Option<[String; 6]>,
    removed: bool,
    reset: FocusHandle,
}

#[derive(Default)]
struct Changes {
    tables: HashMap<Id, Prices>,
    dirty: bool,
    waiting: bool,
    errors: HashMap<usize, String>,
}

impl Changes {
    fn valid(&self) -> bool {
        self.dirty && !self.waiting && self.errors.is_empty()
    }
}

fn rate(text: &str) -> Option<f64> {
    let normalized = text.replace(',', ".");
    let value = normalized.parse::<f64>().ok()?;
    if !value.is_finite() || value < 0. || normalized.starts_with(['-', '+']) {
        return None;
    }
    // Reject a positive price that underflows to zero.
    let significant = normalized
        .split(['E', 'e'])
        .next()?
        .contains(['1', '2', '3', '4', '5', '6', '7', '8', '9']);
    (value != 0. || !significant).then_some(value)
}

fn valid_edit(value: &str) -> bool {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"^(?:[0-9]*[.,]?[0-9]*|(?:[0-9]+[.,]?[0-9]*|[.,][0-9]+)[eE][+-]?[0-9]*)$",
        )
        .unwrap()
    })
    .is_match(value.trim())
}

impl Row {
    fn new(
        values: Option<[String; 6]>,
        mixed: [bool; 6],
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let mapped = values.as_ref().is_some_and(|r| !r[1].is_empty());
        let fields = std::array::from_fn(|i| {
            let text = values.as_ref().map(|r| r[i].clone()).unwrap_or_default();
            let hint = match i {
                _ if mixed[i] => "Mixed",
                0 => HEADERS[0],
                1 if values.is_some() => "None",
                1 => "Optional",
                _ if mapped => "Automatic",
                2 | 3 => "0.00",
                _ => "Input rate",
            };
            let field = cx.new(|cx| {
                let state = InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(text.clone());
                if i < 2 {
                    return state;
                }
                let previous = std::cell::RefCell::new(text);
                state.validate(move |next, _| {
                    let mut old = previous.borrow_mut();
                    // A deletion can leave a temporarily incomplete exponent.
                    if !valid_edit(next) && next.len() >= old.len() {
                        return false;
                    }
                    old.clear();
                    old.push_str(next);
                    true
                })
            });
            cx.subscribe_in(
                &field,
                window,
                move |this, input, event: &InputEvent, w, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Some(editor) = &mut this.preferences.usage.prices
                    {
                        // A mixed cell starts empty. After typing and deleting
                        // the value, an empty cell explicitly clears it on all
                        // selected machines.
                        if let Some(row) =
                            editor.rows.iter_mut().find(|row| row.fields[i] == *input)
                            && std::mem::take(&mut row.mixed[i])
                        {
                            row.edited_mixed = true;
                            input.update(cx, |state, cx| {
                                state.set_placeholder(
                                    match i {
                                        1 => "None",
                                        2 | 3 => "0.00",
                                        _ => "Input rate",
                                    },
                                    w,
                                    cx,
                                )
                            });
                        }
                        editor.status = None;
                        cx.notify();
                    }
                },
            )
            .detach();
            field
        });
        Self {
            fields,
            original: values,
            mixed,
            edited_mixed: false,
            removed: false,
            reset: cx.focus_handle(),
        }
    }

    fn values(&self, cx: &App) -> [String; 6] {
        self.fields
            .each_ref()
            .map(|f| f.read(cx).value().to_string())
    }

    fn changed(&self, values: &[String; 6]) -> bool {
        self.removed
            || self.edited_mixed
            || self.original.as_ref().map_or_else(
                || values.iter().any(|v| !v.trim().is_empty()),
                |original| values != original,
            )
    }
}

fn columns(model: String, price: Option<&Price>) -> [String; 6] {
    let Some(price) = price else {
        return [
            model,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ];
    };
    let [input, output, mut read, mut write] = price
        .rates
        .map(|r| r.map(|v| v.to_string()))
        .unwrap_or_default();
    if price.implicit_cache[0] {
        read.clear();
    }
    if price.implicit_cache[1] {
        write.clear();
    }
    [model, price.target.clone(), input, output, read, write]
}

impl Editor {
    pub(super) fn locked(&self) -> bool {
        self.pending.is_some() || matches!(self.status, Some(Err(_)))
    }

    pub(super) fn destination_locked(&self, cx: &App) -> bool {
        self.locked()
            || self.rows.iter().any(|r| {
                let values = r.values(cx);
                r.changed(&values)
                    && (r.original.is_some() || values[1..].iter().any(|v| !v.trim().is_empty()))
            })
    }

    fn changes(&self, cx: &App) -> Changes {
        let mut all = Changes::default();
        let drafts: Vec<_> = self.rows.iter().map(|r| r.values(cx)).collect();
        all.dirty = self.rows.iter().zip(&drafts).any(|(r, f)| r.changed(f));
        for host in self.targets.iter().filter(|h| h.selected) {
            if host.disabled.is_some() {
                all.waiting = true;
                continue;
            }
            let fields = self
                .rows
                .iter()
                .zip(&drafts)
                .map(|(row, fields)| {
                    let mut fields = fields.clone();
                    if let Some(original) = &row.original {
                        let previous =
                            columns(original[0].clone(), host.original.get(&original[0]));
                        for i in 1..6 {
                            if row.mixed[i] {
                                fields[i] = previous[i].clone();
                            }
                        }
                    }
                    fields
                })
                .collect::<Vec<_>>();
            let prices = self.changes_for(host, &fields, &mut all);
            if prices != host.original {
                all.tables.insert(host.id, prices);
            }
        }
        if all.tables.is_empty() {
            all.waiting = true;
        }
        all
    }

    fn changes_for(
        &self,
        host: &Destination,
        drafts: &[[String; 6]],
        result: &mut Changes,
    ) -> Prices {
        let machine = &host.label;
        let mut prices = Prices::new();
        for (index, (row, fields)) in self.rows.iter().zip(drafts).enumerate() {
            if row.removed || (row.original.is_none() && !row.changed(fields)) {
                continue;
            }
            if let Some(original) = row.original.as_ref()
                && !host.original.contains_key(&original[0])
                && fields[1..].iter().all(|s| s.is_empty())
            {
                continue;
            }
            let [model, target, input, output, read, write] = fields.each_ref().map(|s| s.trim());
            let mut fail = |msg: String| {
                let errors = result.errors.entry(index).or_default();
                if !errors.is_empty() {
                    errors.push(' ');
                }
                errors.push_str(&msg);
            };
            if model.is_empty() {
                fail("Enter a model ID.".into());
            } else if row.original.is_none()
                && drafts
                    .iter()
                    .enumerate()
                    .any(|(i, other)| i != index && other[0].trim() == model)
            {
                fail("This model already has a row. Edit its prices there.".into());
            } else if target == model {
                fail("Map to a different model.".into());
            } else if row.mixed[1]
                && !target.is_empty()
                && [input, output, read, write].iter().any(|s| !s.is_empty())
            {
                fail(format!(
                    "{machine} maps this model. Clear its mapping or remove it from Apply to."
                ));
            } else if !target.is_empty() {
                prices.insert(
                    model.into(),
                    Price {
                        target: target.into(),
                        rates: None,
                        implicit_cache: [false; 2],
                    },
                );
            } else if [input, output, read, write].iter().all(|s| s.is_empty())
                && (row.original.is_none()
                    || host.original.get(model).is_none_or(|p| p.rates.is_none()))
            {
                // A model name by itself cannot be saved yet. Clearing an
                // existing mapping without entering prices restores automatic pricing.
                result.waiting |= row.original.is_none();
            } else if input.is_empty() || output.is_empty() {
                let name = if input.is_empty() { "Input" } else { "Output" };
                fail(format!("{name} is required on {machine}."));
            } else {
                let rates = [
                    input,
                    output,
                    if read.is_empty() { input } else { read },
                    if write.is_empty() { input } else { write },
                ]
                .map(rate);
                if let [Some(a), Some(b), Some(c), Some(d)] = rates {
                    prices.insert(
                        model.into(),
                        Price {
                            target: String::new(),
                            rates: Some([a, b, c, d]),
                            implicit_cache: [read.is_empty(), write.is_empty()],
                        },
                    );
                } else {
                    fail("Use non-negative numbers for prices.".into());
                }
            }
        }
        for (index, fields) in drafts.iter().enumerate() {
            if self.rows[index].removed || result.errors.contains_key(&index) {
                continue;
            }
            let mut model = fields[0].trim();
            let mut seen = HashSet::new();
            while let Some(price) = prices.get(model).filter(|p| !p.target.is_empty()) {
                if !seen.insert(model) {
                    result.errors.insert(
                        index,
                        format!("Model mappings cannot form a cycle on {machine}."),
                    );
                    break;
                }
                model = &price.target;
            }
        }
        prices
    }

    pub(super) fn no_targets(&self) -> bool {
        !self.targets.iter().any(|h| h.selected)
    }

    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Workspace>) {
        // Set price can open the editor before a destination is chosen.
        // Keep the prefilled ID across target changes until it has rates.
        let new_rows = std::mem::take(&mut self.rows)
            .into_iter()
            .filter(|r| r.original.is_none())
            .collect::<Vec<_>>();
        let selected = self
            .targets
            .iter()
            .filter(|d| d.selected)
            .collect::<Vec<_>>();
        let models = selected
            .iter()
            .flat_map(|h| h.original.keys())
            .collect::<std::collections::BTreeSet<_>>();
        self.rows = models
            .into_iter()
            .map(|model| {
                let mut shared = columns(model.clone(), selected[0].original.get(model));
                let mut mixed = [false; 6];
                for target in &selected[1..] {
                    let next = columns(model.clone(), target.original.get(model));
                    let rates =
                        |t: &Destination| t.original.get(model).is_some_and(|p| p.rates.is_some());
                    for i in 1..6 {
                        if next[i] != shared[i] || (i >= 2 && rates(target) != rates(selected[0])) {
                            mixed[i] = true;
                            shared[i].clear();
                        }
                    }
                }
                Row::new(Some(shared), mixed, window, cx)
            })
            .collect();
        for row in new_rows {
            let id = row.fields[0].read(cx).value();
            if !selected.iter().any(|h| h.original.contains_key(id.trim())) {
                self.rows.push(row);
            }
        }
        self.saved.clear();
        self.status = None;
    }

    fn tab(&self, window: &mut Window, cx: &mut App) {
        let changes = self.changes(cx);
        let mut stops = Vec::new();
        if !self.destination_locked(cx) {
            stops.push((&self.apply, None));
        }
        let mut fields = Vec::new();
        if !self.no_targets() && !self.locked() {
            stops.push((&self.add, Some((0, 6))));
            for (i, row) in self.rows.iter().enumerate() {
                if !row.removed {
                    let count = if row.fields[1].read(cx).value().trim().is_empty() {
                        6
                    } else {
                        2
                    };
                    let first = usize::from(row.original.is_some());
                    for (c, field) in row.fields.iter().enumerate().take(count).skip(first) {
                        fields.push((field.read(cx).focus_handle(cx), (i + 1, c)));
                    }
                }
                fields.push((row.reset.clone(), (i + 1, 6)));
            }
        }
        stops.extend(fields.iter().map(|(f, cell)| (f, Some(*cell))));
        if changes.dirty && self.pending.is_none() {
            stops.push((&self.discard, None));
        }
        if changes.valid() && !self.no_targets() && self.pending.is_none() {
            stops.push((&self.save, None));
        }
        stops.push((&self.close, None));
        let current = stops.iter().position(|(f, _)| f.is_focused(window));
        let count = stops.len();
        let next = if window.modifiers().shift {
            (current.unwrap_or(0) + count - 1) % count
        } else {
            current.map_or(0, |i| (i + 1) % count)
        };
        let (target, cell) = stops[next];
        target.focus(window, cx);
        if let Some((row, column)) = cell {
            self.reveal(row, column);
        } else if target == &self.apply {
            self.vertical.set_offset(Point::default());
        }
    }

    fn reveal(&self, row: usize, column: usize) {
        let scroll = &self.horizontal;
        let width = unscale_px(scroll.bounds().size.width);
        if width < 720. {
            let start = [8., 166., 296., 394., 492., 590., 688.][column];
            let end = [150., 280., 378., 476., 574., 672., 712.][column];
            let left = -unscale_px(scroll.offset().x);
            let offset = if start >= left + width || end <= left {
                (start + end - width) * 0.5
            } else if start < left {
                start
            } else if end > left + width {
                end - width - 1.
            } else {
                left
            };
            scroll.set_offset(point(px(-offset.clamp(0., 720. - width)), px(0.)));
        }
        if row == 0 {
            self.vertical.set_offset(Point::default());
        } else if let Some(bounds) = scroll.bounds_for_item(row) {
            let viewport = self.vertical.bounds();
            let top = bounds.top() + px(9.);
            let bottom = bounds.bottom() - px(8.);
            let dy = if bottom <= viewport.top() || top >= viewport.bottom() {
                viewport.center().y - bounds.center().y
            } else if top < viewport.top() {
                viewport.top() - top
            } else if bottom > viewport.bottom() {
                viewport.bottom() - bottom
            } else {
                return;
            };
            let offset = self.vertical.offset();
            self.vertical.set_offset(point(px(0.), offset.y + dy));
        }
    }
}

impl Workspace {
    pub(super) fn set_usage_price(&mut self, model: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.preferences.usage.model = None;
        self.edit_prices(w, cx);
        let Some(edit) = &mut self.preferences.usage.prices else {
            return;
        };
        if edit
            .rows
            .iter()
            .any(|r| r.original.as_ref().is_some_and(|r| r[0] == model))
        {
            return;
        }
        let row = Row::new(None, [false; 6], w, cx);
        row.fields[0].update(cx, |s, cx| s.set_value(model.to_string(), w, cx));
        if !edit.no_targets() {
            row.fields[2].read(cx).focus_handle(cx).focus(w, cx);
        }
        edit.rows.push(row);
        let scroll = edit.vertical.clone();
        w.on_next_frame(move |w, _| {
            scroll.scroll_to_bottom();
            w.refresh();
        });
    }

    pub(super) fn usage_prices(&self) -> Prices {
        serde_json::from_str(self.preference("usage.prices", "{}")).unwrap_or_default()
    }

    pub(super) fn choose_price_target(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self
            .preferences
            .usage
            .prices
            .as_mut()
            .filter(|e| !e.destination_locked(cx))
        else {
            return;
        };
        if index == 0 {
            let select = edit
                .targets
                .iter()
                .any(|t| t.disabled.is_none() && !t.selected);
            for target in &mut edit.targets {
                target.selected = select && target.disabled.is_none();
            }
        } else if let Some(host) = edit
            .targets
            .get_mut(index - 1)
            .filter(|t| t.disabled.is_none())
        {
            host.selected = !host.selected;
        }
        edit.rebuild(window, cx);
    }

    pub(super) fn edit_prices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use g3_server::transport::pairing::Scope;
        let view = &self.preferences.usage;
        let targets = self
            .usage_hosts(cx)
            .into_iter()
            .map(|host| {
                let expected = host
                    .view
                    .and_then(|h| h.state.options.preferences.get("usage.prices").cloned());
                let parsed = serde_json::from_str::<Prices>(expected.as_deref().unwrap_or("{}"));
                let disabled = match host.view {
                    None => Some("Offline"),
                    Some(h)
                        if !h.has_scope(Scope::Settings) || !h.has_scope(Scope::Diagnostics) =>
                    {
                        Some("Read only")
                    }
                    Some(h) if !h.state.model_prices => Some("Update required"),
                    _ if parsed.is_err() => Some("Invalid prices"),
                    _ => None,
                };
                let selected = disabled.is_none()
                    && view.prices.as_ref().map_or_else(
                        || !view.hidden_environments.contains(&host.id),
                        |p| p.targets.iter().any(|t| t.id == host.id && t.selected),
                    );
                Destination {
                    id: host.id,
                    label: host.name,
                    selected,
                    disabled,
                    original: parsed.unwrap_or_default(),
                    expected,
                }
            })
            .collect();
        let mut editor = Editor {
            targets,
            saved: HashSet::new(),
            rows: Vec::new(),
            apply: cx.focus_handle(),
            dialog: cx.focus_handle(),
            add: cx.focus_handle(),
            close: cx.focus_handle(),
            save: cx.focus_handle(),
            discard: cx.focus_handle(),
            horizontal: ScrollHandle::new(),
            vertical: ScrollHandle::new(),
            pending: None,
            status: None,
        };
        editor.rebuild(window, cx);
        if let Some(previous) = &self.preferences.usage.prices {
            // Saving or discarding replaces the table in the open dialog.
            // Keep its scroll position and restart Tab at the first control.
            editor.horizontal.set_offset(previous.horizontal.offset());
            editor.vertical.set_offset(previous.vertical.offset());
            editor.dialog.focus(window, cx);
        } else {
            editor.apply.focus(window, cx);
        }
        self.preferences.usage.prices = Some(editor);
    }

    pub(super) fn price_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(edit) = &self.preferences.usage.prices else {
            return false;
        };
        match key {
            "escape" => self.close_prices(window, cx),
            "tab" => edit.tab(window, cx),
            "enter" | "space" | "up" | "down"
                if edit.apply.is_focused(window) && !edit.destination_locked(cx) =>
            {
                self.open_price_filter(key == "up", cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn close_prices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .preferences
            .usage
            .prices
            .as_ref()
            .is_some_and(|e| e.pending.is_none())
        {
            self.preferences.usage.prices = None;
            self.return_from_prices(window, cx);
        }
    }

    fn save_prices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use g3_server::transport::pairing::Scope;
        let Some(edit) = self.preferences.usage.prices.as_ref() else {
            return;
        };
        let mut changes = edit.changes(cx);
        if !changes.valid() || edit.no_targets() || edit.pending.is_some() {
            return;
        }
        let mut batch = Vec::new();
        for target in edit
            .targets
            .iter()
            .filter(|t| t.selected && !edit.saved.contains(&t.id))
        {
            let Some(prices) = changes.tables.remove(&target.id) else {
                continue;
            };
            let view = if self.state.environment_id == target.id {
                Some(cx.weak_entity())
            } else {
                self.other_hosts(cx)
                    .into_iter()
                    .find(|(_, h)| h.state.environment_id == target.id)
                    .and_then(|(id, _)| self.other_host(id, cx))
                    .map(|h| h.downgrade())
            };
            batch.push((
                target.id,
                target.label.clone(),
                view,
                target.expected.clone(),
                prices,
            ));
        }
        let key = Id::new_v4();
        let edit = self.preferences.usage.prices.as_mut().unwrap();
        edit.pending = Some(key);
        edit.status = None;
        cx.spawn_in(window, async move |owner, cx| {
            let mut failures = Vec::new();
            let mut saved = Vec::new();
            for (id, name, view, previous, prices) in batch {
                let Some(view) = view else {
                    failures.push(format!("{name} is offline."));
                    continue;
                };
                let expected = previous.clone();
                let stored = serde_json::to_string(&prices).expect("model prices");
                let result = Self::call_host(&view, cx, |host| {
                    anyhow::ensure!(
                        host.connected_host() && host.state.environment_id == id,
                        "Disconnected."
                    );
                    anyhow::ensure!(
                        host.has_scope(Scope::Settings)
                            && host.has_scope(Scope::Diagnostics)
                            && host.state.model_prices,
                        "Cannot edit prices."
                    );
                    Ok(Request::SetModelPrices { previous, prices })
                })
                .await;
                match result {
                    Ok(api::Event::Ok) => {
                        saved.push(id);
                        let _ = view.update(cx, |ws, cx| {
                            let prefs = &mut ws.state.options.preferences;
                            if prefs.get("usage.prices") == expected.as_ref() {
                                prefs.insert("usage.prices".into(), stored);
                                cx.notify();
                            }
                        });
                    }
                    Err(e) => failures.push(format!("{name} · {e}")),
                    _ => failures.push(format!("{name} did not confirm the save.")),
                }
            }
            let _ = owner.update_in(cx, |ws, w, cx| {
                let Some(edit) = ws
                    .preferences
                    .usage
                    .prices
                    .as_mut()
                    .filter(|e| e.pending == Some(key))
                else {
                    return;
                };
                edit.pending = None;
                if failures.is_empty() {
                    let destinations = edit
                        .targets
                        .iter()
                        .filter(|t| saved.contains(&t.id) || edit.saved.contains(&t.id))
                        .map(|t| t.label.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    ws.edit_prices(w, cx);
                    ws.preferences.usage.prices.as_mut().unwrap().status = Some(Ok(destinations));
                } else {
                    edit.saved.extend(saved);
                    edit.status = Some(Err(failures.join(" ")));
                }
                cx.notify();
            });
        })
        .detach();
    }
}
