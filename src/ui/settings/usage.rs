use super::*;
mod limits;

pub(super) const PERIODS: [(&str, usize); 4] = [
    ("Past 24h", 1),
    ("7 days", 7),
    ("30 days", 30),
    ("90 days", 90),
];

// Usage filters describe the kinds of records, independent of installed drivers.
const USAGE_PROVIDERS: [&str; 8] = [
    "Codex",
    "Claude",
    "Grok Build (legacy ACP)",
    "Grok Build",
    "OpenCode",
    "Antigravity",
    "Pi",
    "Muse Code",
];

fn provider_label(name: &str) -> &str {
    if name == "Claude" {
        "Claude Code"
    } else {
        name
    }
}

#[derive(Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Metric {
    Cost,
    Tokens,
    #[default]
    Limits,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Filter {
    Environment,
    Provider,
    Prices,
    Metric,
    Period,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsagePreferences {
    metric: Metric,
    window_days: usize,
    #[serde(default)]
    hidden_providers: HashSet<String>,
}

#[derive(Default)]
pub(super) struct UsageView {
    pub metric: Metric,
    pub period: Option<usize>,
    pub by_date: bool,
    pub hidden: HashSet<String>,
    pub prices: Option<usage_prices::Editor>,
    pub scroll: ScrollHandle,
    pub model: Option<String>,
    menu: Option<Filter>,
    limit_detail: Option<limits::Detail>,
    limits_now: i64,
    triggers: HashMap<Filter, FocusHandle>,
    scope: Option<(FocusHandle, FocusHandle)>,
    close: Option<FocusHandle>,
    segments: HashMap<&'static str, FocusHandle>,
    segment_cursor: HashMap<&'static str, usize>,
    phone: bool,
    cursor: Option<usize>,
    nav: menus::MenuNavigation,
    menu_scroll: ScrollHandle,
    pub hide_environment: bool,
    access: Option<HashSet<String>>,
}

impl UsageView {
    pub fn days(&self) -> usize {
        self.period.unwrap_or(30)
    }
    fn choose(&mut self, label: &str) {
        match label {
            "Cost" => self.metric = Metric::Cost,
            "Tokens" => self.metric = Metric::Tokens,
            "Limits" => self.metric = Metric::Limits,
            "Day" | "Hour" => self.by_date = true,
            "Model" => self.by_date = false,
            _ => {
                if let Some((_, d)) = PERIODS.iter().find(|(k, _)| *k == label) {
                    self.period = Some(*d);
                }
            }
        }
        self.menu = None;
        self.limit_detail = None;
        self.model = None;
        self.scroll.set_offset(Point::default());
    }
}

impl Workspace {
    pub(super) fn usage_hint(
        &self,
        button: Stateful<Div>,
        id: String,
        label: impl Into<SharedString>,
        focused: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let above = !matches!(id.as_str(), "close-usage" | "close-settings");
        let label = label.into();
        if !focused {
            return self.with_hint(button, id, label.to_string(), above, cx);
        }
        let hint = small()
            .max_w(px(320.))
            .whitespace_normal()
            .line_height(px(17.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .font_weight(FontWeight::NORMAL)
            .border_1()
            .border_color(self.fg().opacity(0.12))
            .bg(self.surface())
            .text_color(self.fg())
            .child(label);
        button.relative().child(
            deferred(
                div()
                    .absolute()
                    .left(relative(0.5))
                    .when(above, |s| s.top(px(-4.)))
                    .when(!above, |s| s.bottom(px(-4.)))
                    .child(
                        anchored()
                            .anchor(if above {
                                Anchor::BottomCenter
                            } else {
                                Anchor::TopCenter
                            })
                            .snap_to_window_with_margin(px(5.))
                            .child(hint),
                    ),
            )
            .priority(6),
        )
    }

    fn usage_path(&self) -> PathBuf {
        let dir = &self.client.recovery_dir;
        dir.parent()
            .unwrap_or(dir)
            .join("usage-page-preferences.json")
    }

    pub(in crate::ui) fn open_usage(&mut self) {
        let mut view = UsageView::default();
        if let Ok(bytes) = std::fs::read(self.usage_path())
            && let Ok(saved) = serde_json::from_slice::<UsagePreferences>(&bytes)
            && PERIODS.iter().any(|(_, days)| *days == saved.window_days)
        {
            view.metric = saved.metric;
            view.period = Some(saved.window_days);
            view.hidden = saved.hidden_providers;
        }
        self.preferences.usage = view;
        self.keep_usage_prompt();
    }

    fn save_usage_preferences(&self) {
        // View options are local. Never store access decisions in this file.
        let save = || -> anyhow::Result<()> {
            let view = &self.preferences.usage;
            let path = self.usage_path();
            let dir = path.parent().unwrap();
            std::fs::create_dir_all(dir)?;
            let tmp = tempfile::NamedTempFile::new_in(dir)?;
            serde_json::to_writer(
                tmp.as_file(),
                &UsagePreferences {
                    metric: view.metric,
                    window_days: view.days(),
                    hidden_providers: view.hidden.clone(),
                },
            )?;
            tmp.persist(path)?;
            Ok(())
        };
        if let Err(e) = save() {
            eprintln!("Could not save Usage preferences. {e}");
        }
    }

    fn pick_usage_filter(
        &mut self,
        filter: Filter,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match filter {
            Filter::Metric | Filter::Period => {
                let label = if filter == Filter::Period {
                    PERIODS[index].0
                } else {
                    ["Cost", "Tokens", "Limits"][index]
                };
                self.preferences.usage.choose(label);
                self.save_usage_preferences();
                self.keep_usage_prompt();
                self.return_usage_focus(filter, window, cx);
            }
            Filter::Prices => {
                if let Some(edit) = &mut self.preferences.usage.prices {
                    edit.hide_environment = !edit.hide_environment;
                    edit.status = None;
                }
            }
            Filter::Environment if index == 2 => {
                self.preferences.usage.menu = None;
                // Let the dismissed menu disappear from the presented frame
                // before the nested dialog samples the window for its blur.
                cx.on_next_frame(window, |_, win, cx| {
                    cx.notify();
                    cx.on_next_frame(win, |this, win, cx| {
                        if this.settings == Some("Usage") && this.preferences.usage.menu.is_none() {
                            this.edit_prices(win, cx);
                            cx.notify();
                        }
                    });
                });
            }
            Filter::Environment => {
                let view = &mut self.preferences.usage;
                view.hide_environment = !view.hide_environment;
            }
            Filter::Provider => {
                let providers = self.usage_providers();
                let hidden = &mut self.preferences.usage.hidden;
                if index == 0 {
                    if providers.iter().any(|p| hidden.contains(p)) {
                        hidden.clear();
                    } else {
                        *hidden = providers.into_iter().collect();
                    }
                } else if let Some(name) = providers.get(index - 1)
                    && !hidden.remove(name)
                {
                    hidden.insert(name.clone());
                }
                self.save_usage_preferences();
            }
        }
    }

    fn usage_filter_key(
        &mut self,
        filter: Filter,
        press: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let providers = self.usage_providers();
        let machine = self.machine().to_owned();
        let labels = match filter {
            Filter::Metric => vec!["Cost", "Tokens", "Limits"],
            Filter::Period => PERIODS.iter().map(|p| p.0).collect(),
            Filter::Environment => vec!["All environments", machine.as_str(), "Model prices"],
            Filter::Prices => vec!["All environments", machine.as_str()],
            Filter::Provider => std::iter::once("All providers")
                .chain(providers.iter().map(|p| provider_label(p)))
                .collect(),
        };
        let view = &mut self.preferences.usage;
        if let Some(i) = view
            .nav
            .next(press, view.cursor.unwrap_or(usize::MAX), &labels)
        {
            view.cursor = (i < labels.len()).then_some(i);
            if view.cursor.is_some() {
                view.menu_scroll.scroll_to_item(i);
            }
        } else if matches!(press.key.as_str(), "escape" | "tab") {
            view.menu = None;
            self.return_usage_focus(filter, window, cx);
        } else if matches!(press.key.as_str(), "enter" | "space") {
            if let Some(index) = view.cursor {
                self.pick_usage_filter(filter, index, window, cx);
            }
        } else {
            return false;
        }
        cx.notify();
        true
    }

    fn keep_usage_prompt(&mut self) {
        if self.preferences.usage.metric == Metric::Limits {
            let time = now();
            let view = &mut self.preferences.usage;
            if time - view.limits_now > 60
                && self
                    .state
                    .quota_sources
                    .iter()
                    .any(|s| s.enabled && s.checked_at > 0 && time - s.checked_at > 60)
            {
                self.request(Request::RefreshQuotas);
            }
            self.preferences.usage.limits_now = time;
        }
        if self.preferences.usage.metric != Metric::Limits
            && self.preferences.usage.access.is_none()
            && !self.pref_on("usage.reviewed", false)
        {
            self.choose_usage_access();
        }
    }

    pub(super) fn usage_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let press = Keystroke {
            key: key.to_owned(),
            modifiers: window.modifiers(),
            ..Default::default()
        };
        if let Some(filter) = self.preferences.usage.menu {
            return self.usage_filter_key(filter, &press, window, cx);
        }
        if self.preferences.usage.prices.is_some() {
            return self.price_key(key, window, cx);
        }
        if key == "tab"
            && !window.modifiers().platform
            && !window.modifiers().control
            && let Some((scope, end)) = &self.preferences.usage.scope
        {
            let first = &self.preferences.usage.triggers[&Filter::Environment];
            if window.modifiers().shift {
                if !scope.contains_focused(window, cx) || first.is_focused(window) {
                    end.focus(window, cx);
                }
                window.focus_prev(cx);
            } else if scope.contains_focused(window, cx) {
                window.focus_next(cx);
            }
            if !scope.contains_focused(window, cx) {
                first.focus(window, cx);
            }
            cx.notify();
            return true;
        }
        if matches!(key, "left" | "right" | "home" | "end") {
            let view = &mut self.preferences.usage;
            let interval = if view.days() == 1 { "Hour" } else { "Day" };
            for labels in [
                &["Past 24h", "7 days", "30 days", "90 days"][..],
                &["Cost", "Tokens", "Limits"],
                &["Model", interval],
            ] {
                let Some(current) = labels.iter().position(|label| {
                    view.segments
                        .get(label)
                        .is_some_and(|f| f.is_focused(window))
                }) else {
                    continue;
                };
                let count = labels.len();
                let index = match key {
                    "home" => 0,
                    "end" => count - 1,
                    "left" => (current + count - 1) % count,
                    _ => (current + 1) % count,
                };
                view.segment_cursor.insert(labels[0], index);
                view.segments[labels[index]].focus(window, cx);
                cx.notify();
                return true;
            }
        }
        if matches!(key, "up" | "down" | "enter" | "space")
            && let Some((&filter, _)) = self
                .preferences
                .usage
                .triggers
                .iter()
                .find(|(_, f)| f.is_focused(window))
        {
            self.open_usage_filter(filter, Some(key == "up"));
            cx.notify();
            return true;
        }
        let command = self.bound_command(&shortcuts::chord(&press), window, cx);
        if command.is_some_and(|name| name.starts_with("thread.jump."))
            && let Some(action @ Act::Open(_)) = self.shortcut(&press, window, cx)
        {
            self.dismiss_settings(window, cx);
            self.act(action, window, cx);
            cx.notify();
            return true;
        }
        let view = &mut self.preferences.usage;
        if key == "escape" {
            if view.limit_detail.take().is_some() || self.preferences.picker.take().is_some() {
                cx.notify();
                return true;
            }
            if view.model.take().is_none() {
                self.dismiss_settings(window, cx);
            }
        } else if view.model.is_some() {
            return false;
        } else {
            let value = match command {
                Some("usage.cost") => "Cost",
                Some("usage.tokens") => "Tokens",
                Some("usage.limits") => "Limits",
                Some("usage.period.day") => PERIODS[0].0,
                Some("usage.period.week") => PERIODS[1].0,
                Some("usage.period.month") => PERIODS[2].0,
                Some("usage.period.quarter") => PERIODS[3].0,
                Some("usage.open") => {
                    self.dismiss_settings(window, cx);
                    cx.notify();
                    return true;
                }
                _ => return false,
            };
            view.choose(value);
            self.save_usage_preferences();
            self.keep_usage_prompt();
        }
        cx.notify();
        true
    }

    pub(super) fn usage_segments(
        &self,
        choices: &[(&'static str, f32)],
        current: &str,
        cx: &Context<Self>,
    ) -> Div {
        let group = choices[0].0;
        let usage = &self.preferences.usage;
        let focused = usage.segment_cursor.get(group).copied().unwrap_or(0);
        row()
            .flex_none()
            .p(px(2.))
            .rounded(px(8.))
            .bg(self.scheme_color(
                "outline-fill",
                if self.state.options.light {
                    self.over()
                } else {
                    rgb(0x0b0b0b)
                },
            ))
            .children(choices.iter().enumerate().map(|(index, &(label, width))| {
                self.settings_click(format!("usage-{label}"), cx, move |this, w, cx| {
                    let view = &mut this.preferences.usage;
                    view.segment_cursor.insert(group, index);
                    view.segments[label].focus(w, cx);
                    this.preferences.usage.choose(label);
                    this.save_usage_preferences();
                    this.keep_usage_prompt();
                })
                .track_focus(&usage.segments[label].clone().tab_stop(focused == index))
                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                .text_color(if current == label {
                    self.fg()
                } else {
                    self.dim()
                })
                .h(px(24.))
                .w(px(width))
                .rounded(px(6.))
                .when(current == label, |s| {
                    s.bg(self.scheme_color(
                        "edge",
                        if self.state.options.light {
                            rgb(0xffffff)
                        } else {
                            rgb(0x1f1f1f)
                        },
                    ))
                })
                .child(label)
            }))
    }

    fn usage_history_providers(&self) -> impl Iterator<Item = &str> {
        self.state
            .threads
            .iter()
            .flat_map(|thread| {
                thread.usage_by_provider.keys().map(String::as_str).chain(
                    thread
                        .usage_samples
                        .iter()
                        .map(|sample| sample.provider.as_str()),
                )
            })
            .filter(|name| !name.is_empty())
    }

    fn usage_providers(&self) -> Vec<String> {
        let mut extra = self
            .usage_history_providers()
            .filter(|name| !USAGE_PROVIDERS.contains(name))
            .collect::<Vec<_>>();
        extra.sort_unstable();
        extra.dedup();
        USAGE_PROVIDERS
            .into_iter()
            .chain(extra)
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn prices_filter(&self, cx: &Context<Self>) -> Div {
        self.usage_filter(Filter::Prices, cx)
    }

    pub(super) fn open_price_filter(&mut self, last: bool) {
        self.open_usage_filter(Filter::Prices, Some(last));
    }

    pub(super) fn return_from_prices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preferences.usage.menu = None;
        self.return_usage_focus(Filter::Environment, window, cx);
    }

    fn return_usage_focus(&self, filter: Filter, window: &mut Window, cx: &mut App) {
        let view = &self.preferences.usage;
        let target = if filter == Filter::Prices {
            view.prices.as_ref().map(|e| &e.apply)
        } else {
            view.triggers.get(&filter)
        };
        if let Some(target) = target {
            target.focus(window, cx);
        }
    }

    fn open_usage_filter(&mut self, filter: Filter, last: Option<bool>) {
        let count = match filter {
            Filter::Environment | Filter::Metric => 3,
            Filter::Period => 4,
            Filter::Prices => 2,
            Filter::Provider => 1 + self.usage_providers().len(),
        };
        let view = &mut self.preferences.usage;
        view.limit_detail = None;
        view.menu = Some(filter);
        view.cursor = match filter {
            Filter::Period => PERIODS.iter().position(|p| p.1 == view.days()),
            Filter::Metric => Some(match view.metric {
                Metric::Cost => 0,
                Metric::Tokens => 1,
                Metric::Limits => 2,
            }),
            _ => last.map(|last| if last { count - 1 } else { 0 }),
        };
        view.nav = Default::default();
        view.menu_scroll.set_offset(Point::default());
        if let Some(i) = view.cursor {
            view.menu_scroll.scroll_to_item(i);
        }
    }

    fn usage_filter(&self, filter: Filter, cx: &Context<Self>) -> Div {
        let u = &self.preferences.usage;
        let price = filter == Filter::Prices;
        let env = filter != Filter::Provider;
        let hidden = if price {
            u.prices.as_ref().is_some_and(|edit| edit.hide_environment)
        } else {
            u.hide_environment
        };
        let providers = if env {
            Vec::new()
        } else {
            self.usage_providers()
        };
        let selected = providers
            .iter()
            .filter(|p| !u.hidden.contains(*p))
            .collect::<Vec<_>>();
        let opened = u.menu == Some(filter);
        let all = if env {
            "All environments"
        } else {
            "All providers"
        };
        let text = if env {
            if hidden {
                "0 environments".to_owned()
            } else {
                all.to_owned()
            }
        } else if selected.len() == providers.len() {
            all.to_owned()
        } else if selected.is_empty() {
            "No providers".to_owned()
        } else if selected.len() == 1 {
            provider_label(selected[0]).to_owned()
        } else {
            format!("{} providers", selected.len())
        };
        let phone = u.phone;
        let locked = price
            && u.prices
                .as_ref()
                .is_some_and(|edit| edit.destination_locked(cx));
        let target = if price {
            u.prices.as_ref().map(|e| &e.apply)
        } else {
            u.triggers.get(&filter)
        };
        let mut anchor = div()
            .relative()
            .min_w_0()
            .when(!price, |s| s.min_w(px(40.)))
            .child(
                self.settings_control(
                    format!("usage-filter-{env}-{price}"),
                    cx,
                    move |this, w, cx| {
                        if locked {
                            return;
                        }
                        this.return_usage_focus(filter, w, cx);
                        if opened {
                            this.preferences.usage.menu = None;
                        } else {
                            this.open_usage_filter(
                                filter,
                                w.last_input_was_keyboard().then_some(false),
                            );
                        }
                    },
                )
                .min_w_0()
                .when_some(target, |s, f| s.track_focus(f))
                .when(!price, |s| {
                    s.h(px(20.))
                        .rounded_none()
                        .font_weight(FontWeight::NORMAL)
                        .hover(|s| s.underline())
                        .when(!opened, |s| {
                            s.focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                        })
                })
                .when(price, |s| {
                    s.px(px(9.))
                        .h(px(if phone { 32. } else { 28. }))
                        .border_1()
                        .border_color(self.fg().opacity(0.14))
                        .rounded(px(8.))
                        .bg(self.outline_fill())
                        .when(opened, |s| s.bg(self.surface()))
                        .when(locked, |s| s.opacity(0.64).cursor_default())
                        .when(!locked, |s| {
                            s.when(!opened, |s| {
                                s.focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                            })
                            .hover(|s| s.bg(self.over()))
                        })
                })
                .gap(px(4.))
                .child(div().min_w_0().max_w(px(168.)).truncate().child(text))
                .child(icon("chevron-down").size(px(12.)).text_color(self.dim())),
            );
        if !opened {
            return anchor;
        }
        let item = |id: String, checked: bool, index: usize| {
            self.settings_control(id, cx, move |this, window, cx| {
                this.pick_usage_filter(filter, index, window, cx);
            })
            .when(u.cursor == Some(index), |s| s.bg(self.over()))
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.preferences.usage.cursor != Some(index) {
                    this.preferences.usage.cursor = Some(index);
                    cx.notify();
                }
            }))
            .rounded(px(4.))
            .w_full()
            .h(px(if phone { 32. } else { 28. }))
            .px(px(8.))
            .justify_start()
            .gap(px(8.))
            .font_weight(FontWeight::NORMAL)
            .child(
                icon("check")
                    .size(px(if phone { 16. } else { 14. }))
                    .text_color(self.fg())
                    .when(!checked, |s| s.invisible()),
            )
        };
        let rule = || {
            div()
                .mx(px(8.))
                .my(px(4.))
                .h(px(1.))
                .flex_none()
                .bg(self.edge())
        };
        let mut pop = col()
            .id("usage-filter-menu")
            .track_scroll(&u.menu_scroll)
            .overflow_y_scroll()
            .p(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(self.edge())
            .text_size(px(if phone { 16. } else { 14. }))
            .w(px(if env && !price && u.metric != Metric::Limits {
                if phone { 196. } else { 185. }
            } else if env {
                if phone { 184. } else { 168. }
            } else if phone {
                261.
            } else {
                238.
            }))
            .border_color(self.fg().opacity(0.12))
            .max_h(px(350.))
            .bg(self.surface())
            .occlude()
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.preferences.usage.menu = None;
                cx.notify();
            }))
            .child(
                item(
                    "all".into(),
                    if env {
                        !hidden
                    } else {
                        selected.len() == providers.len()
                    },
                    0,
                )
                .child(all),
            )
            .child(rule());
        if env {
            pop = pop
                .child(
                    item("this-host".into(), !hidden, 1)
                        .h(px(if price && !phone {
                            28.
                        } else if phone && !price {
                            36.
                        } else {
                            32.
                        }))
                        .child(div().min_w_0().truncate().child(self.machine().to_owned()))
                        .when(!price && u.metric != Metric::Limits, |s| {
                            s.child(small().text_color(self.dim()).child(if self.disconnected {
                                "Disconnected"
                            } else {
                                "Ready"
                            }))
                        }),
                )
                .when(!price, |s| {
                    s.child(rule()).child(
                        self.settings_control("usage-model-prices", cx, |this, win, cx| {
                            this.pick_usage_filter(Filter::Environment, 2, win, cx);
                        })
                        .when(u.cursor == Some(2), |s| s.bg(self.over()))
                        .on_mouse_move(cx.listener(|this, _, _, cx| {
                            if this.preferences.usage.cursor != Some(2) {
                                this.preferences.usage.cursor = Some(2);
                                cx.notify();
                            }
                        }))
                        .font_weight(FontWeight::NORMAL)
                        .h(px(if phone { 32. } else { 28. }))
                        .gap(px(8.))
                        .px(px(8.))
                        .justify_start()
                        .child(icon("sliders-horizontal").size(px(14.)))
                        .child("Model prices"),
                    )
                });
        } else {
            for (idx, p) in providers.iter().enumerate() {
                pop = pop.child(
                    item(format!("usage-p-{p}"), !u.hidden.contains(p), idx + 1)
                        .child(if p == "Grok Build (legacy ACP)" {
                            row()
                                .justify_center()
                                .w(px(14.))
                                .text_size(px(10.))
                                .font_weight(FontWeight::BOLD)
                                .child("GB")
                        } else {
                            self.logo(p, 14.).w(px(14.))
                        })
                        .child(div().truncate().child(provider_label(p).to_owned())),
                );
            }
        }
        anchor = anchor.child(
            deferred(
                div()
                    .absolute()
                    .top(px(if price {
                        if phone { 36. } else { 32. }
                    } else {
                        if phone { 25. } else { 26. }
                    }))
                    .left(px(if price {
                        0.
                    } else if env {
                        1.
                    } else {
                        -3.
                    }))
                    .child(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .snap_to_window_with_margin(px(5.))
                            .child(pop),
                    ),
            )
            .priority(4),
        );
        anchor
    }

    fn usage_select(&self, filter: Filter, current: &'static str, cx: &Context<Self>) -> Div {
        let view = &self.preferences.usage;
        let open = view.menu == Some(filter);
        let phone = view.phone;
        let period = filter == Filter::Period;
        let width = match (current, phone) {
            ("Past 24h", true) => 84.,
            ("Past 24h", false) => 89.,
            ("7 days", true) => 68.,
            ("7 days", false) => 75.,
            (_, true) if period => 80.,
            (_, false) if period => 83.,
            ("Tokens", true) => 71.,
            ("Tokens", false) => 77.,
            ("Limits", true) => 67.,
            ("Limits", false) => 69.,
            (_, true) => 60.,
            _ => 63.,
        };
        let target = &view.triggers[&filter];
        let trigger = self
            .settings_click(format!("usage-select-{period}"), cx, move |this, w, cx| {
                this.return_usage_focus(filter, w, cx);
                if open {
                    this.preferences.usage.menu = None;
                } else {
                    this.open_usage_filter(filter, w.last_input_was_keyboard().then_some(false));
                }
            })
            .track_focus(target)
            .when(!open, |s| {
                s.focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
            })
            .w(px(width))
            .h(px(28.))
            .text_size(px(if phone { 12. } else { 14. }))
            .gap(px(4.))
            .when(phone, |s| s.pl(px(8.)))
            .text_color(if open { self.fg() } else { self.dim() })
            .font_weight(FontWeight::NORMAL)
            .when(open, |s| s.bg(self.surface()))
            .child(current)
            .child(icon("chevron-down").size(px(12.)).text_color(self.dim()));
        let anchor = div().relative().flex_none().child(trigger);
        if !open {
            return anchor;
        }
        let labels = if period {
            PERIODS.iter().map(|p| p.0).collect::<Vec<_>>()
        } else {
            vec!["Cost", "Tokens", "Limits"]
        };
        let pop = col()
            .id("usage-select-menu")
            .occlude()
            .w(px(if period {
                if phone { 93. } else { 87. }
            } else if phone {
                80.
            } else {
                74.
            }))
            .p(px(4.))
            .border_1()
            .border_color(self.fg().opacity(0.1))
            .rounded(px(8.))
            .bg(self.surface())
            .shadow_lg()
            .text_size(px(if phone { 16. } else { 14. }))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.preferences.usage.menu = None;
                cx.notify();
            }))
            .children(labels.into_iter().enumerate().map(|(index, label)| {
                self.settings_click(format!("usage-select-{label}"), cx, move |this, w, cx| {
                    this.pick_usage_filter(filter, index, w, cx)
                })
                .h(px(if phone { 32. } else { 28. }))
                .w_full()
                .justify_start()
                .px(px(8.))
                .rounded(px(4.))
                .font_weight(FontWeight::NORMAL)
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.preferences.usage.cursor != Some(index) {
                        this.preferences.usage.cursor = Some(index);
                        cx.notify();
                    }
                }))
                .when(label == current, |s| {
                    s.bg(self.scheme_color(
                        "over",
                        if self.state.options.light {
                            self.over()
                        } else {
                            rgb(0x1f1f1f)
                        },
                    ))
                })
                .when(label != current && view.cursor == Some(index), |s| {
                    s.bg(self.over())
                })
                .child(label)
            }));
        anchor.child(
            deferred(
                div().absolute().top(px(32.)).right_0().child(
                    anchored()
                        .anchor(Anchor::TopRight)
                        .snap_to_window_with_margin(px(8.))
                        .child(pop),
                ),
            )
            .priority(4),
        )
    }

    fn usage_header(&self, width: f32, window: &Window, cx: &Context<Self>) -> Div {
        let metric = self.preferences.usage.metric;
        let current = match metric {
            Metric::Cost => "Cost",
            Metric::Tokens => "Tokens",
            Metric::Limits => "Limits",
        };
        let period = PERIODS
            .iter()
            .find(|(_, d)| *d == self.preferences.usage.days())
            .unwrap()
            .0;
        let phone = self.preferences.usage.phone;
        let compact = width < 926.;
        let left = row()
            .min_w_0()
            .flex_1()
            .gap(px(if phone { 7.5 } else { 11.5 }))
            .child(div().flex_none().text_color(self.dim()).child("Usage"))
            .child(div().text_color(self.dim()).child("/"))
            .child(self.usage_filter(Filter::Environment, cx))
            .child(div().text_color(self.dim()).child("/"))
            .child(self.usage_filter(Filter::Provider, cx));
        let close = self.preferences.usage.close.as_ref().unwrap();
        let controls = row()
            .flex_none()
            .gap(px(if phone { 4. } else { 8. }))
            .child(
                self.settings_click("usage-refresh", cx, |this, _, _| {
                    let view = &mut this.preferences.usage;
                    view.limit_detail = None;
                    view.limits_now = now();
                    if view.metric == Metric::Limits
                        && this
                            .state
                            .quota_sources
                            .iter()
                            .any(|s| s.enabled && s.checked_at > 0)
                    {
                        this.request(Request::RefreshQuotas);
                    } else {
                        this.request(Request::RefreshProviders);
                        this.request(Request::Snapshot);
                    }
                })
                .tab_index(0)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                .size(px(if phone { 32. } else { 24. }))
                .child(icon("refresh-cw").size(px(14.))),
            )
            .child(
                self.settings_click("close-usage", cx, |this, w, cx| {
                    this.dismiss_settings(w, cx)
                })
                .track_focus(close)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                .size(px(if phone { 32. } else { 24. }))
                .child(icon("x"))
                .map(|button| {
                    self.usage_hint(
                        button,
                        "close-usage".into(),
                        "Close (Esc)",
                        close.is_focused(window) && window.last_input_was_keyboard(),
                        cx,
                    )
                }),
            );
        let metrics = row()
            .gap(px(8.))
            .flex_none()
            .when(metric != Metric::Limits, |s| {
                s.child(self.usage_segments(
                    &[
                        ("Past 24h", 81.),
                        ("7 days", 70.),
                        ("30 days", 76.),
                        ("90 days", 77.),
                    ],
                    period,
                    cx,
                ))
            })
            .child(self.usage_segments(
                &[("Cost", 55.), ("Tokens", 70.), ("Limits", 64.)],
                current,
                cx,
            ));
        let selectors = if compact {
            row()
                .gap(px(4.))
                .flex_none()
                .when(metric != Metric::Limits, |s| {
                    s.child(self.usage_select(Filter::Period, period, cx))
                })
                .child(self.usage_select(Filter::Metric, current, cx))
        } else {
            metrics
        };
        row()
            .h(px(if phone { 49. } else { 48. }))
            .flex_none()
            .gap(px(4.))
            .pl(px(20.))
            .pr(px(if phone { 8. } else { 10. }))
            .child(left.when(!compact, |s| s.mr(px(8.))))
            .child(selectors)
            .child(
                div()
                    .flex_none()
                    .when(!compact, |s| s.ml(px(6.)))
                    .child(controls),
            )
            .border_b_1()
            .border_color(self.settings_line())
    }

    pub(super) fn usage_access_names(&self) -> Vec<String> {
        let mut names = ["Claude", "Codex"]
            .into_iter()
            .chain(self.usage_history_providers())
            .collect::<Vec<_>>();
        names.sort_unstable();
        names.dedup();
        names.into_iter().map(str::to_owned).collect()
    }

    pub(super) fn choose_usage_access(&mut self) {
        let choices = self
            .usage_access_names()
            .into_iter()
            .filter(|p| self.pref_on(&format!("usage.show.{p}"), true))
            .collect();
        self.preferences.usage.access = Some(choices);
    }

    fn usage_access_panel(&self, cx: &Context<Self>) -> Div {
        let items = self.usage_access_names();
        let phone = self.preferences.usage.phone;
        let none = self
            .preferences
            .usage
            .access
            .as_ref()
            .is_some_and(HashSet::is_empty);
        let mut rows = Vec::new();
        for p in items {
            let on = self
                .preferences
                .usage
                .access
                .as_ref()
                .is_none_or(|a| a.contains(&p));
            let name = p.clone();
            rows.push(
                row()
                    .h(px(if rows.is_empty() { 62. } else { 63. }))
                    .gap(px(12.))
                    .px(px(14.))
                    .child(
                        self.logo(&p, 20.)
                            .when(p == "Codex", |s| s.text_color(self.fg())),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(div().font_weight(weight()).child(p.clone()))
                            .child(small().text_color(self.dim()).child("Session history")),
                    )
                    .child(
                        self.settings_click(format!("usage-toggle-{p}"), cx, move |this, _, _| {
                            if this.preferences.usage.access.is_none() {
                                this.choose_usage_access();
                            }
                            if let Some(set) = this.preferences.usage.access.as_mut()
                                && !set.remove(&name)
                            {
                                set.insert(name.clone());
                            }
                        })
                        .aria_label(p)
                        .h(px(if phone { 22. } else { 18. }))
                        .rounded_full()
                        .tab_index(0)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                        .child(self.toggle_track_size(on, phone)),
                    ),
            );
        }
        let answer = |allow: bool| {
            move |this: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                if allow && none {
                    return;
                }
                let choices = this.preferences.usage.access.take();
                for p in this.usage_access_names() {
                    let on = allow && choices.as_ref().is_none_or(|names| names.contains(&p));
                    this.state
                        .options
                        .preferences
                        .insert(format!("usage.show.{p}"), on.to_string());
                }
                this.state
                    .options
                    .preferences
                    .insert("usage.reviewed".into(), "true".into());
                this.save_settings();
            }
        };
        let description =
            "Show usage recorded for native threads on this server. Pick which agents to allow.";
        let intro = col()
            .gap(px(4.))
            .child(
                title("Show agent usage?")
                    .text_size(px(20.))
                    .line_height(px(28.)),
            )
            .child(
                div()
                    .line_height(px(20.))
                    .text_color(self.dim())
                    .child(description),
            );
        let height = px(if phone { 36. } else { 32. });
        let deny = self
            .settings_button("usage-deny", cx, answer(false))
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            .bg(self.outline_fill())
            .px(px(11.))
            .h(height)
            .child("Don't allow");
        let allow = self
            .settings_control("usage-allow", cx, answer(true))
            .when(none, |s| s.opacity(0.64).cursor_default())
            .when(!none, |s| {
                s.tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                    .hover(|s| s.bg(self.settings_accent().opacity(0.9)))
            })
            .px(px(12.))
            .h(height)
            .bg(self.settings_accent())
            .text_color(rgb(0xffffff))
            .child("Allow");
        col()
            .flex_none()
            .w(px(384.))
            .max_w_full()
            .gap(px(20.))
            .min_h_0()
            .child(intro)
            .child(self.group(rows))
            .child(
                row()
                    .gap(px(8.))
                    .justify_end()
                    .when(phone, |s| s.text_size(px(16.)))
                    .child(deny)
                    .child(allow),
            )
    }

    fn usage_limits(&self, width: f32, window: &Window, cx: &Context<Self>) -> Div {
        let (mut list, mut warnings) = self.limit_sections(width, window, cx);
        for p in &self.state.providers {
            if self.preferences.usage.hide_environment
                || !p.installed
                || p.ready
                || !self.provider_enabled(&p.name)
                || self.preferences.usage.hidden.contains(&p.name)
            {
                continue;
            }
            let detail = match p.driver_name() {
                "Codex" | "Claude" if p.health.auth_unknown || p.health.checked_at == 0 => {
                    "Could not confirm CLI sign-in. Check provider settings and try again."
                }
                "Codex" => {
                    "Codex CLI is not signed in. Sign in from Codex's provider settings, or run `codex login`."
                }
                "Claude" => {
                    "Claude Code is not signed in. Sign in to Claude Code in this provider's settings, or run `claude auth login`, then try again."
                }
                _ => continue,
            };
            warnings = true;
            let name = p.name.clone();
            let label = self
                .preference(&format!("provider-label.{name}"), &name)
                .to_owned();
            list = list.child(
                row()
                    .min_h(px(46.))
                    .py(px(8.))
                    .px(px(14.))
                    .gap(px(8.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(0x604300))
                    .bg(if self.state.options.light {
                        rgb(0xffefcc)
                    } else {
                        rgb(0x281900)
                    })
                    .text_color(if self.state.options.light {
                        rgb(0x784700)
                    } else {
                        rgb(0xffbe00)
                    })
                    .child(
                        icon("triangle-alert")
                            .size(px(16.))
                            .text_color(rgb(0xffbe00)),
                    )
                    .child(
                        self.settings_click(
                            format!("usage-signin-{name}"),
                            cx,
                            move |this, w, cx| {
                                this.preferences.provider = Some(name.clone());
                                this.act(Act::Settings("Providers"), w, cx);
                            },
                        )
                        .font_weight(FontWeight::NORMAL)
                        .child(format!("{label}: {detail}")),
                    ),
            );
        }
        list.when(!warnings, |s| {
            s.child(
                div()
                    .text_color(self.dim())
                    .child("No provider on the selected environments reports subscription limits."),
            )
        })
    }

    pub(super) fn usage_overlay(
        &mut self,
        width: f32,
        height: f32,
        top: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.preferences.usage.phone = window.viewport_size().width < px(640.);
        self.preferences
            .usage
            .close
            .get_or_insert_with(|| cx.focus_handle().tab_stop(true));
        self.preferences
            .usage
            .scope
            .get_or_insert_with(|| (cx.focus_handle(), cx.focus_handle()));
        for label in PERIODS
            .iter()
            .map(|p| p.0)
            .chain(["Cost", "Tokens", "Limits", "Model", "Day", "Hour"])
        {
            self.preferences
                .usage
                .segments
                .entry(label)
                .or_insert_with(|| cx.focus_handle());
        }
        for filter in [
            Filter::Environment,
            Filter::Provider,
            Filter::Period,
            Filter::Metric,
        ] {
            self.preferences
                .usage
                .triggers
                .entry(filter)
                .or_insert_with(|| cx.focus_handle().tab_stop(true));
        }
        let u = &self.preferences.usage;
        let (scope, end) = u.scope.as_ref().unwrap();
        let ask = u.access.is_some()
            || (!self.pref_on("usage.reviewed", false)
                && (u.metric != Metric::Limits
                    || self.state.providers.iter().any(|p| {
                        p.installed
                            && p.ready
                            && self.provider_enabled(&p.name)
                            && matches!(p.name.as_str(), "Claude" | "Codex")
                    })));
        let content = if ask {
            col()
                .items_center()
                .justify_center()
                .min_h((window.viewport_size().height * 0.7).min(px(544.)))
                .child(self.usage_access_panel(cx))
        } else if u.hide_environment {
            col()
                .text_color(self.dim())
                .child(if u.metric == Metric::Limits {
                    "Select an environment to see limits."
                } else {
                    "Select an environment to see usage."
                })
        } else if u.metric == Metric::Limits {
            self.usage_limits(width, window, cx)
        } else {
            self.usage_report(width, cx)
        };
        col()
            .id("usage-overlay")
            .absolute()
            .inset_0()
            .pt(px(top))
            .items_center()
            .justify_center()
            .bg(self.dialog_tint(false, 0x000000ba))
            .occlude()
            .on_click(cx.listener(|this, _, w, cx| this.dismiss_settings(w, cx)))
            .child(
                col()
                    .id("usage-modal")
                    .track_focus(scope)
                    .tab_group()
                    .tab_stop(false)
                    .w(px(width))
                    .h(px(height))
                    .when(!u.phone, |s| {
                        s.rounded(px(16.))
                            .border_1()
                            .border_color(self.settings_line())
                    })
                    .overflow_hidden()
                    .bg(self.bg())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(self.usage_header(width, window, cx))
                    .child(
                        col()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(
                                col()
                                    .id("usage-content")
                                    .h_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&u.scroll)
                                    .px(px(if u.phone { 20. } else { 24. }))
                                    .items_center()
                                    .pt(px(24.))
                                    .pb(px(48.))
                                    .child(content.flex_none().w_full().max_w(px(976.))),
                            )
                            .child(navigation::settings_scrollbar(&u.scroll)),
                    )
                    .child(
                        div()
                            .id("usage-end")
                            .track_focus(end)
                            .tab_index(0)
                            .tab_stop(false)
                            .size_0(),
                    ),
            )
            .children(self.backdrop.layer(true))
            .when_some(u.prices.as_ref(), |s, edit| {
                s.child(self.price_dialog(edit, window, cx))
            })
    }
}
