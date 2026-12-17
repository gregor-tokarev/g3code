use super::*;
use std::collections::BTreeMap;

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
    pub hide_environment: bool,
    pub apply: FocusHandle,
    dialog: FocusHandle,
    add: FocusHandle,
    close: FocusHandle,
    discard: FocusHandle,
    save: FocusHandle,
    horizontal: ScrollHandle,
    vertical: ScrollHandle,
    rows: Vec<Row>,
    pending: Option<(u64, String)>,
    pub(super) status: Option<Result<(), String>>,
}

struct Row {
    fields: [Entity<InputState>; 6],
    original: Option<[String; 6]>,
    removed: bool,
    reset: FocusHandle,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
pub(super) struct Price {
    pub target: String,
    pub rates: Option<[f64; 4]>,
    // Older profiles saved the input rate for both blank cache fields.
    // Only new rows can distinguish those from explicitly entered rates.
    #[serde(default)]
    implicit_cache: [bool; 2],
}
pub(super) type Prices = BTreeMap<String, Price>;

#[derive(Default)]
struct Changes {
    prices: Prices,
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
    fn new(values: Option<[String; 6]>, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let mapped = values.as_ref().is_some_and(|r| !r[1].is_empty());
        let fields = std::array::from_fn(|i| {
            let text = values.as_ref().map(|r| r[i].clone()).unwrap_or_default();
            let hint = match i {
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
            cx.subscribe(&field, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(editor) = &mut this.preferences.usage.prices
                {
                    editor.status = None;
                    cx.notify();
                }
            })
            .detach();
            field
        });
        Self {
            fields,
            original: values,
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
            || self.original.as_ref().map_or_else(
                || values.iter().any(|v| !v.trim().is_empty()),
                |original| values != original,
            )
    }
}

impl Editor {
    pub(super) fn locked(&self) -> bool {
        self.pending.is_some() || matches!(self.status, Some(Err(_)))
    }

    pub(super) fn destination_locked(&self, cx: &App) -> bool {
        self.locked() || self.rows.iter().any(|r| r.changed(&r.values(cx)))
    }

    fn changes(&self, machine: &str, cx: &App) -> Changes {
        let mut result = Changes::default();
        let drafts: Vec<_> = self.rows.iter().map(|r| r.values(cx)).collect();
        for (index, (row, fields)) in self.rows.iter().zip(&drafts).enumerate() {
            let changed = row.changed(fields);
            result.dirty |= changed;
            if row.removed || (!changed && row.original.is_none()) {
                continue;
            }
            let [model, target, input, output, read, write] = fields.each_ref().map(|s| s.trim());
            let mut fail = |msg: String| {
                result.errors.insert(index, msg);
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
            } else if !target.is_empty() {
                result.prices.insert(
                    model.into(),
                    Price {
                        target: target.into(),
                        rates: None,
                        implicit_cache: [false; 2],
                    },
                );
            } else if [input, output, read, write].iter().all(|s| s.is_empty())
                && row.original.as_ref().is_none_or(|r| !r[1].is_empty())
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
                    result.prices.insert(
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
            while let Some(price) = result.prices.get(model).filter(|p| !p.target.is_empty()) {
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
        result
    }

    fn rows(prices: Prices, window: &mut Window, cx: &mut Context<Workspace>) -> Vec<Row> {
        prices
            .into_iter()
            .map(|(model, price)| {
                let [input, output, mut read, mut write] = price
                    .rates
                    .map(|rates| rates.map(|v| v.to_string()))
                    .unwrap_or_default();
                if price.implicit_cache[0] {
                    read.clear();
                }
                if price.implicit_cache[1] {
                    write.clear();
                }
                Row::new(
                    Some([model, price.target, input, output, read, write]),
                    window,
                    cx,
                )
            })
            .collect()
    }

    fn tab(&self, window: &mut Window, cx: &mut App, machine: &str) {
        let changes = self.changes(machine, cx);
        let mut stops = Vec::new();
        if !self.destination_locked(cx) {
            stops.push((&self.apply, None));
        }
        let mut fields = Vec::new();
        if !self.hide_environment && !self.locked() {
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
        if changes.valid() && !self.hide_environment && self.pending.is_none() {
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
    pub(super) fn usage_prices(&self) -> Prices {
        serde_json::from_str(self.preference("usage.prices", "{}")).unwrap_or_default()
    }

    pub(super) fn edit_prices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = Editor {
            hide_environment: self.preferences.usage.hide_environment,
            rows: Editor::rows(self.usage_prices(), window, cx),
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
            "tab" => edit.tab(window, cx, self.machine()),
            "enter" | "space" | "up" | "down"
                if edit.apply.is_focused(window) && !edit.destination_locked(cx) =>
            {
                self.open_price_filter(key == "up");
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

    fn save_prices(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &self.preferences.usage.prices else {
            return;
        };
        let changes = edit.changes(self.machine(), cx);
        if !changes.valid() || edit.hide_environment || edit.pending.is_some() {
            return;
        }
        let mut options = self.server_settings();
        let value = serde_json::to_string(&changes.prices).expect("validated price table");
        options
            .preferences
            .insert("usage.prices".into(), value.clone());
        let edit = self.preferences.usage.prices.as_mut().unwrap();
        match self.client.send(Request::Settings(options)) {
            Ok(serial) => {
                edit.pending = Some((serial, value));
                edit.status = None;
            }
            Err(e) => edit.status = Some(Err(e.to_string())),
        }
    }

    pub(in crate::ui) fn prices_response(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(edit) = &mut self.preferences.usage.prices else {
            return false;
        };
        let Some((_, value)) = edit
            .pending
            .take_if(|(s, _)| Some(*s) == serial || matches!(event, api::Event::Disconnected(_)))
        else {
            return false;
        };
        match event {
            api::Event::Ok => {
                self.state
                    .options
                    .preferences
                    .insert("usage.prices".into(), value);
                self.edit_prices(window, cx);
                self.preferences.usage.prices.as_mut().unwrap().status = Some(Ok(()));
            }
            api::Event::Error(e) | api::Event::Disconnected(e) => {
                edit.status = Some(Err(e.clone()))
            }
            _ => edit.status = Some(Err("The environment did not confirm this change.".into())),
        }
        cx.notify();
        serial.is_some()
    }
}
