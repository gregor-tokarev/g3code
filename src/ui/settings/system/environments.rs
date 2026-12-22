use super::*;
use crate::client::Endpoint;
use g3_server::transport::credentials::Receipt;
use g3_server::transport::pairing::Scope;
mod saved;
use std::{
    path::Path,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};
mod desktop;
pub(in crate::ui) use desktop::Desktop;
mod balancing;
mod dialog;
mod links;
mod local;
mod map;
mod routing;

#[derive(Default)]
pub(in crate::ui::settings) struct EnvironmentState {
    list: bool,
    // Arrow keys move the group's tab stop without changing the active view.
    view_focus: usize,
    focus: std::cell::OnceCell<EnvironmentFocus>,
    last_control: std::cell::RefCell<Option<FocusHandle>>,
    refreshed: bool,
    forwarded_links: HashMap<u64, WeakEntity<Workspace>>,
    map: map::Map,
    dialog: Option<dialog::Form>,
    error: Option<String>,
    notice: Option<dialog::notice::Notice>,
    add_hint_delay: Option<Task<()>>,
    add_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    add_hovered: bool,
    add_hint_dismissed: bool,
    pub(super) sharing_viewport: Option<Size<Pixels>>,
    pub(super) sharing_anchor: std::rc::Rc<std::cell::Cell<Option<super::sharing::RowAnchor>>>,
    connectivity: std::cell::Cell<Option<(Instant, bool)>>,
    pub(in crate::ui::settings) retry_feedback: Option<Task<()>>,
}

struct EnvironmentFocus {
    local: FocusHandle,
    view: [FocusHandle; 2],
    clear: FocusHandle,
    batch: FocusHandle,
    help: FocusHandle,
    nodes: FocusHandle,
    zoom: [FocusHandle; 3],
    retry: FocusHandle,
}

impl EnvironmentState {
    // Share one local interface check across the sidebar, sharing page and
    // environment map. Avoid enumerating addresses on every pointer move.
    pub(in crate::ui::settings) fn offline(&self) -> bool {
        if let Some((checked, offline)) = self.connectivity.get()
            && checked.elapsed() < Duration::from_secs(3)
        {
            return offline;
        }
        let offline = g3_server::transport::pairing::DesktopAccess::looks_offline();
        self.connectivity.set(Some((Instant::now(), offline)));
        offline
    }

    fn controls(&self, cx: &App) -> &EnvironmentFocus {
        self.focus.get_or_init(|| EnvironmentFocus {
            local: cx.focus_handle(),
            view: std::array::from_fn(|_| cx.focus_handle()),
            clear: cx.focus_handle(),
            batch: cx.focus_handle(),
            help: cx.focus_handle(),
            nodes: cx.focus_handle(),
            zoom: std::array::from_fn(|_| cx.focus_handle()),
            retry: cx.focus_handle(),
        })
    }

    pub(in crate::ui::settings) fn close_form(&mut self) {
        self.connectivity.take();
        self.retry_feedback = None;
        self.dialog = None;
        self.error = None;
        self.map.help = false;
        self.refreshed = false;
    }

    pub(in crate::ui::settings) fn reset_view(&mut self) {
        self.add_hint_delay = None;
        self.last_control.take();
        self.add_hovered = false;
        self.add_hint_dismissed = false;
        self.sharing_viewport = None;
        self.sharing_anchor.take();
        self.list = false;
        self.view_focus = 0;
        self.map = map::Map::default();
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct SavedRoute {
    endpoint: Endpoint,
    name: String,
    // Old clients stored a copy of the hardware hostname or a user alias.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    custom_name: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    environment: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    receipt: Option<Receipt>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    revoked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    disabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pinned: Option<bool>,
}

enum RouteName {
    Reported(String, Id),
    Custom(String),
}

struct Machine {
    environment: Option<Id>,
    endpoint: Option<Endpoint>,
    name: String,
    connected: bool,
    version: String,
    current: bool,
    pinned: bool,
    glyph: &'static str,
    view: Option<EntityId>,
    connecting: bool,
    disabled: bool,
}

impl Machine {
    fn label(&self) -> String {
        self.endpoint
            .as_ref()
            .map_or_else(|| "This machine".into(), Endpoint::label)
    }
    fn status(&self) -> &'static str {
        if self.disabled {
            "Off"
        } else if self.connecting {
            "Connecting…"
        } else if self.connected {
            "Connected"
        } else {
            "Offline"
        }
    }
}

struct OpenRoute {
    endpoint: Option<Endpoint>,
    workspace: Entity<Workspace>,
}

// Connections belong to this desktop, never to a remote server's preferences.
// A saved direct route can reference a grant in the system credential store.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum PendingSwitchRequest {
    Draft {
        project: Option<Id>,
        text: Option<String>,
        attachments: bool,
    },
    Open,
}

pub(super) struct PendingHostSwitch {
    pub source: EntityId,
    pub target: EntityId,
    pub thread: Id,
    pub request: PendingSwitchRequest,
    pub attachments_notice: bool,
}

struct Routes {
    path: PathBuf,
    saved: Vec<SavedRoute>,
    // A source can permit reconnection within this app session without
    // the desktop opting into persistent storage.
    sessions: HashMap<Endpoint, (Receipt, String)>,
    open: Vec<OpenRoute>,
    foreground: Entity<Workspace>,
    pending_switch: Option<PendingHostSwitch>,
    connecting: Vec<Endpoint>,
    failed: Vec<(Endpoint, String)>,
    load_error: Option<String>,
}
impl Global for Routes {}

impl Routes {
    fn load(base_dir: &Path, foreground: Entity<Workspace>) -> Self {
        let path = base_dir.join("environments.json");
        let loaded: anyhow::Result<Vec<SavedRoute>> = (|| match std::fs::read(&path) {
            Ok(data) => Ok(serde_json::from_slice(&data)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        })();
        let load_error = loaded
            .as_ref()
            .err()
            .map(|e| format!("Could not load saved environments. {e}"));
        Self {
            path,
            saved: loaded.unwrap_or_default(),
            sessions: Default::default(),
            open: Vec::new(),
            foreground,
            pending_switch: None,
            connecting: vec![],
            failed: vec![],
            load_error,
        }
    }

    fn save(&mut self, endpoint: &Endpoint, name: Option<RouteName>) -> anyhow::Result<()> {
        if let Some(e) = self.load_error.as_ref() {
            anyhow::bail!("{e}")
        }
        let mut routes = self.saved.clone();
        if let Some(name) = name {
            let (name, custom_name, environment) = match name {
                RouteName::Reported(s, id) => (s, Some(false), (!id.is_nil()).then_some(id)),
                RouteName::Custom(s) => (s, Some(true), None),
            };
            if let Some(old) = routes.iter_mut().find(|r| &r.endpoint == endpoint) {
                if custom_name == Some(true) || old.custom_name == Some(false) {
                    old.name = name;
                    old.custom_name = custom_name;
                }
                if custom_name == Some(false) {
                    old.environment = environment;
                }
            } else {
                routes.push(SavedRoute {
                    endpoint: endpoint.clone(),
                    name,
                    custom_name,
                    environment,
                    receipt: None,
                    revoked: false,
                    disabled: false,
                    pinned: None,
                });
            }
        } else {
            routes.retain(|r| &r.endpoint != endpoint);
        }
        self.persist(routes)
    }

    fn persist(&mut self, routes: Vec<SavedRoute>) -> anyhow::Result<()> {
        if let Some(error) = &self.load_error {
            anyhow::bail!("{error}");
        }
        if let Some(parent) = self.path.parent() {
            let mut dir = std::fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
            dir.recursive(true).create(parent)?;
        }
        let tmp = self
            .path
            .with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut out = options.open(&tmp)?;
        let result = (|| -> anyhow::Result<()> {
            serde_json::to_writer_pretty(&mut out, &routes)?;
            out.sync_all()?;
            std::fs::rename(&tmp, &self.path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result?;
        self.saved = routes;
        Ok(())
    }
}

pub(in crate::ui) struct DraftHost {
    pub name: String,
    pub glyph: &'static str,
    pub current: bool,
    pub action: Act,
    pinned: bool,
}

impl Workspace {
    pub(in crate::ui::settings) fn check_environment_connection(&mut self, cx: &mut Context<Self>) {
        // A local recheck does not sign in, pair, or contact a remote machine.
        let state = &mut self.preferences.environment;
        state.connectivity.take();
        state.retry_feedback = state.offline().then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.preferences.environment.retry_feedback = None;
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    fn environment_retry(&self, list: bool, cx: &Context<Self>) -> Div {
        let state = &self.preferences.environment;
        let focus = &state.controls(cx).retry;
        let reason = self.tr(if state.retry_feedback.is_some() {
            "Still offline. Check your network connection."
        } else {
            "You appear to be offline."
        });
        let message = self.tr("Could not load G3 Connect environments");
        let error = self.scheme_color("destructive", rgb(0xfb2c36));
        let retry = self
            .settings_button("retry-environments", cx, |this, w, cx| {
                this.preferences.environment.controls(cx).retry.focus(w, cx);
                this.check_environment_connection(cx);
            })
            .aria_label("Check this device’s network connection again")
            .map(|s| self.environment_control_focus(s, focus, 2.))
            .when(!list, |s| s.h(px(24.)).px(px(6.)).text_size(px(12.)))
            .when(list && self.preferences.phone, |s| {
                s.h(px(32.)).text_size(px(16.))
            })
            .child(self.tr("Try again"));
        let retry = div().flex_none().child(retry);
        if list {
            return col()
                .items_start()
                .py(px(12.))
                .px(self.settings_inset())
                .child(
                    div()
                        .text_color(error)
                        .font_weight(weight())
                        .child(self.settings_literal(message)),
                )
                .child(
                    small()
                        .line_height(px(16.))
                        .mt(px(4.))
                        .mb(px(12.))
                        .text_color(self.dim())
                        .child(self.settings_literal(reason)),
                )
                .child(retry);
        }
        let mut text = self.settings_literal(format!("{message} {reason}"));
        if self.preferences.selected_labels.is_none() {
            text = text.with_highlights([(
                0..message.len(),
                HighlightStyle {
                    color: Some(error.into()),
                    font_weight: Some(weight()),
                    ..Default::default()
                },
            )]);
        }
        row()
            .flex_none()
            .py(px(8.))
            .px(px(16.))
            .gap(px(12.))
            .border_b_1()
            .border_color(self.settings_line())
            .child(
                small()
                    .line_height(px(16.))
                    .flex_1()
                    .min_w_0()
                    .text_color(self.dim())
                    .child(text),
            )
            .child(retry)
    }

    pub(in crate::ui::settings) fn saved_usage_environments(&self, cx: &App) -> Vec<(Id, String)> {
        cx.global::<Routes>()
            .saved
            .iter()
            .filter(|r| !r.disabled)
            .filter_map(|r| r.environment.map(|id| (id, r.name.clone())))
            .collect()
    }

    fn machines(&self, cx: &App) -> Vec<Machine> {
        let routes = cx.global::<Routes>();
        let mut machines = Vec::new();
        let mut add = |endpoint: &Option<Endpoint>| {
            if machines.iter().any(|m: &Machine| &m.endpoint == endpoint) {
                return;
            }
            let current = !self.client.chooser && &self.client.endpoint == endpoint;
            let open = routes.open.iter().find(|r| &r.endpoint == endpoint);
            let live = if current {
                Some((
                    self.desktop_host_name(cx),
                    !self.disconnected,
                    self.state.server_version.clone(),
                    self.pref_on("environment.pinned", false),
                    self.machine_glyph(),
                ))
            } else {
                open.map(|r| {
                    let view = r.workspace.read(cx);
                    (
                        view.desktop_host_name(cx),
                        !view.disconnected,
                        view.state.server_version.clone(),
                        view.pref_on("environment.pinned", false),
                        view.machine_glyph(),
                    )
                })
            };
            let saved = routes
                .saved
                .iter()
                .find(|r| Some(&r.endpoint) == endpoint.as_ref());
            let Some(name) = live
                .as_ref()
                .map(|(name, ..)| name.clone())
                .or_else(|| saved.map(|r| r.name.clone()))
            else {
                return;
            };
            machines.push(Machine {
                environment: if current {
                    Some(self.state.environment_id)
                } else {
                    open.map(|r| r.workspace.read(cx).state.environment_id)
                }
                .filter(|id| !id.is_nil())
                .or_else(|| saved.and_then(|route| route.environment)),
                endpoint: endpoint.clone(),
                name,
                current,
                view: open.map(|r| r.workspace.entity_id()),
                connecting: endpoint
                    .as_ref()
                    .is_some_and(|e| routes.connecting.contains(e)),
                pinned: saved
                    .and_then(|s| s.pinned)
                    .unwrap_or_else(|| live.as_ref().is_some_and(|(_, _, _, pin, _)| *pin)),
                disabled: saved.is_some_and(|s| s.disabled),
                glyph: live.as_ref().map_or("server", |(_, _, _, _, glyph)| *glyph),
                connected: live.as_ref().is_some_and(|(_, on, ..)| *on),
                version: live.map(|(_, _, version, ..)| version).unwrap_or_default(),
            });
        };
        add(&None);
        add(&self.client.endpoint);
        for route in &routes.saved {
            add(&Some(route.endpoint.clone()));
        }
        for route in &routes.open {
            add(&route.endpoint);
        }
        machines.sort_by_key(|m| !m.pinned);
        machines
    }

    fn show_route(&mut self, endpoint: &Endpoint, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(route) = self
            .machines(cx)
            .into_iter()
            .find(|m| m.endpoint.as_ref() == Some(endpoint))
            && route.connected
        {
            if route.current {
                self.dismiss_settings(window, cx);
                return;
            }
            if let Some(id) = route.view {
                self.switch_host(id, None, window, cx);
                return;
            }
        }
        if cx.global::<Routes>().connecting.contains(endpoint) {
            return;
        }
        if self.try_resume_route(endpoint, window, cx) {
            return;
        }
        self.add_environment(Some(endpoint), window, cx);
        if matches!(endpoint, Endpoint::Ssh { .. }) {
            self.submit_environment(window, cx);
        }
    }

    fn route_actions(&self, machine: &Machine, cx: &Context<Self>) -> Div {
        let Some(endpoint) = machine.endpoint.clone() else {
            if !machine.current
                && let Some(id) = machine.view
            {
                return row().child(
                    self.settings_button("open-local", cx, move |this, w, cx| {
                        this.switch_host(id, None, w, cx);
                    })
                    .child("Open"),
                );
            }
            return row();
        };
        let mut controls = row().gap(px(6.));
        if cx
            .global::<Routes>()
            .saved
            .iter()
            .any(|r| r.endpoint == endpoint)
        {
            let rename = endpoint.clone();
            let forget = endpoint.clone();
            let name = machine.name.clone();
            controls = controls.child(self.saved_controls(machine, &endpoint, cx));
            controls = controls
                .child(
                    self.settings_click("rename-environment", cx, move |this, w, cx| {
                        this.edit_route(rename.clone(), &name, w, cx)
                    })
                    .px(px(8.))
                    .child("Rename"),
                )
                .child(
                    self.settings_click("forget-environment", cx, move |this, w, cx| {
                        this.forget_route(forget.clone(), w, cx)
                    })
                    .px(px(8.))
                    .child("Forget"),
                );
        }
        if machine.disabled {
            return controls;
        }
        controls.child(
            self.settings_button("open-environment", cx, move |this, w, cx| {
                this.show_route(&endpoint, w, cx)
            })
            .child(if machine.connecting {
                "Connecting…"
            } else if machine.connected {
                "Open"
            } else {
                "Connect"
            }),
        )
    }

    fn environment_list(
        &self,
        machines: &[Machine],
        width: f32,
        wide: bool,
        cx: &Context<Self>,
    ) -> Div {
        let rows: Vec<_> = machines
            .iter()
            .enumerate()
            .filter(|(_, m)| m.endpoint.is_some())
            .map(|(i, m)| {
                div().child(
                    self.settings_row(
                        m.name.clone(),
                        format!("{} · {}", m.label(), m.status()),
                        self.route_actions(m, cx),
                    )
                    .id(("environment-row", i)),
                )
            })
            .collect();
        if !rows.is_empty() {
            return self.group(rows);
        }
        if self.preferences.environment.offline() {
            return self.group(vec![self.environment_retry(true, cx)]);
        }
        static CARDS: LazyLock<[Arc<Image>; 2]> = LazyLock::new(|| {
            [("#111111","#262626"),("#ffffff","#e0e0e0")].map(|(fill,stroke)|{
                let svg=format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="112" height="80" viewBox="0 0 56 40">
                    <g fill="{fill}" stroke="{stroke}">
                        <rect x="6" y="5" width="33" height="30" rx="5" transform="rotate(-10 22 20)"/>
                        <rect x="17" y="5" width="33" height="30" rx="5" transform="rotate(10 34 20)"/>
                        <rect x="9.5" y="2.5" width="37" height="35" rx="8"/>
                    </g></svg>"#);
                Arc::new(Image::from_bytes(ImageFormat::Svg,svg.into_bytes()))
            })
        });
        let padding = if wide { 48. } else { 24. };
        let narrow = width - 2. * padding < 304.;
        self.settings_card()
            .min_h(px(210.))
            .p(px(padding))
            .items_center()
            .justify_center()
            .child(
                row()
                    .relative()
                    .justify_center()
                    .w(px(56.))
                    .h(px(36.))
                    .child(
                        img(CARDS[usize::from(self.state.options.light)].clone())
                            .absolute()
                            .top(px(-2.))
                            .left_0()
                            .w(px(56.))
                            .h(px(40.)),
                    )
                    .child(
                        icon("chevrons-left-right-ellipsis")
                            .size(px(18.))
                            .text_color(self.fg()),
                    ),
            )
            .child(
                title(if narrow {
                    "No saved\nremote environments"
                } else {
                    "No saved remote environments"
                })
                .text_size(px(20.))
                .line_height(px(28.))
                .text_center()
                .max_w_full()
                .when(narrow, |s| s.w(px(218.)))
                .mt(px(48.)),
            )
            .child(
                div()
                    .mt(px(4.))
                    .w(px(if narrow { 221. } else { 326. }))
                    .max_w_full()
                    .text_center()
                    .text_color(self.dim())
                    .child("Click “Add environment” to pair another environment."),
            )
    }

    // A wheel event clears the settings row's keyboard state, but leaves
    // the focus ring on its button. Holding Shift after scrolling must not
    // recenter that old button before Tab moves to the new one.
    pub(super) fn remember_environment_focus(&self) {
        let last = &self.preferences.environment.last_control;
        if *last.borrow() != self.preferences.nav_focus {
            last.replace(self.preferences.nav_focus.clone());
        }
    }

    // These controls have their own tab order, including a single tab stop
    // shared by all map nodes. Measure the focused button, not its icon or
    // the whole graph. A subsequent wheel scroll must not pull it back.
    pub(super) fn reveal_environment_control<T: ParentElement>(
        &self,
        control: T,
        focus: &FocusHandle,
    ) -> T {
        if self.preferences.reveal_row_control
            && self.preferences.row_focus.as_ref() == Some(focus)
            && self.preferences.environment.last_control.borrow().as_ref() != Some(focus)
            && self.preferences.dialog.is_none()
            && !self.client.chooser
        {
            control.child(self.reveal_settings_control(
                div().absolute().inset_0().child(div().size_full()),
                false,
            ))
        } else {
            control
        }
    }

    fn environment_control_focus(
        &self,
        control: Stateful<Div>,
        focus: &FocusHandle,
        inset: f32,
    ) -> Stateful<Div> {
        let control = self.reveal_environment_control(control, focus);
        self.environment_focus_ring(control, focus, || self.inset_focus_ring(inset))
    }

    fn environment_focus_ring(
        &self,
        control: Stateful<Div>,
        focus: &FocusHandle,
        ring: impl FnOnce() -> Vec<BoxShadow>,
    ) -> Stateful<Div> {
        let control = control.track_focus(focus);
        if self.client.chooser || self.settings.is_none() {
            control.focus_visible(|s| s.shadow(ring()))
        } else {
            control.when(self.preferences.nav_focus.as_ref() == Some(focus), |s| {
                s.shadow(ring())
            })
        }
    }

    pub(in crate::ui::settings) fn environments_preferences(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        if !self.preferences.environment.refreshed
            && let Some(owner) = self.map_owner(cx).filter(|o| !o.state.links.is_empty())
        {
            let source = owner.host_id;
            self.preferences.environment.refreshed = true;
            self.request_link(source, api::LinkRequest::Refresh, cx);
        }
        let machines = self.machines(cx);
        let local = machines.iter().any(|m| m.endpoint.is_none() && m.connected);
        let room = window.viewport_size().width >= px(768.);
        let list = !room || self.preferences.environment.list;
        if !room {
            // When the switch comes back, focus starts at the visible view.
            self.preferences.environment.view_focus =
                usize::from(self.preferences.environment.list);
        }
        // Hiding the map discards its search, selection and zoom. A narrow
        // window shows the list without changing the user's wide-screen tab.
        if list && self.preferences.inputs.remove("machine-search").is_some() {
            self.preferences.environment.map = map::Map::default();
        }
        let mut tabs =
            row()
                .rounded(px(8.))
                .p(px(2.))
                .gap(px(2.))
                .bg(if self.state.options.light {
                    self.over()
                } else {
                    rgb(0x0b0b0b)
                });
        for (label, chosen) in [("Map", false), ("List", true)] {
            let index = usize::from(chosen);
            let hover = if self.state.options.light {
                self.bg().opacity(0.55)
            } else {
                self.scheme_color("over", rgb(0x141414))
            };
            tabs = tabs.child(
                self.settings_control(label, cx, move |this, w, cx| {
                    this.preferences.environment.list = chosen;
                    this.preferences.environment.view_focus = index;
                    this.preferences.environment.controls(cx).view[index].focus(w, cx);
                })
                .map(|s| {
                    self.environment_control_focus(
                        s,
                        &self.preferences.environment.controls(cx).view[index],
                        2.,
                    )
                })
                .aria_selected(chosen == list)
                .px(px(11.))
                .h(px(24.))
                .rounded(px(6.))
                .when(chosen == list, |s| {
                    s.bg(if self.state.options.light {
                        self.bg()
                    } else {
                        rgb(0x1e1e1e)
                    })
                })
                .when(chosen != list, |s| {
                    s.text_color(self.dim())
                        .hover(|s| s.bg(hover).text_color(self.fg()))
                })
                .child(label),
            );
        }
        let add_focus =
            self.preferences.nav_focus.as_ref() == Some(&self.area_focus.add_environment);
        let add_bounds = &self.preferences.environment.add_bounds;
        let view = self.preferences.scroll.bounds();
        // The shared tooltip belongs to the window, not to the scrolling
        // pane. It flips below the button to avoid the caption strip, then
        // scrolls off the top with its trigger.
        let caption = px(52.);
        let clearance = px(5.);
        let hint_height = px(27.);
        let hint_gap = px(4.);
        // Reserve the tooltip shadow beneath the caption strip as well.
        let above = add_bounds.get().top() >= caption + clearance + hint_height + hint_gap + px(1.);
        let add_hover = self.preferences.dialog.is_none()
            && view.contains(&window.mouse_position())
            && add_bounds.get().contains(&window.mouse_position());
        // A keyboard hint survives pointer movement elsewhere. Entering the
        // trigger and then leaving it dismisses the hint until refocus.
        if !add_focus || add_hover {
            self.preferences.environment.add_hint_dismissed = false;
        } else if self.preferences.environment.add_hovered {
            self.preferences.environment.add_hint_dismissed = true;
        }
        self.preferences.environment.add_hovered = add_hover;
        let head = self
            .settings_heading("Environments")
            .gap(px(3.))
            .when(room, |s| s.child(tabs))
            .child(spacer())
            .child(
                self.settings_control("setup-machine", cx, |this, w, cx| {
                    this.add_environment(None, w, cx)
                })
                .map(|s| self.environment_control_focus(s, &self.area_focus.add_environment, 2.))
                .when(
                    !self.client.chooser
                        && !self.preferences.environment.add_hint_dismissed
                        && self.preferences.dialog.is_none()
                        && self.preferences.environment.add_hint_delay.is_none(),
                    |s| {
                        if !add_focus {
                            return self.with_hint(
                                s,
                                "setup-machine",
                                "Add environment".into(),
                                above,
                                cx,
                            );
                        }
                        if above {
                            return self.usage_hint(
                                s,
                                "setup-machine".into(),
                                "Add environment",
                                add_focus,
                                cx,
                            );
                        }
                        s.relative().child(
                            deferred(
                                col()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .top(relative(1.))
                                    .mt(hint_gap)
                                    .items_center()
                                    .child(chat::hint_card("Add environment".into(), cx)),
                            )
                            .priority(6),
                        )
                    },
                )
                .h(px(if self.preferences.phone { 28. } else { 24. }))
                .text_size(px(if self.preferences.phone { 14. } else { 12. }))
                .px(px(6.))
                .gap(px(6.))
                .group("setup-machine")
                .text_color(self.dim())
                .hover(|s| s.bg(self.environment_hover()).text_color(self.fg()))
                .when(add_hover, |s| {
                    s.bg(self.environment_hover()).text_color(self.fg())
                })
                .child(chat::picker_anchor(add_bounds, add_focus))
                .child(
                    icon("plus")
                        .size(px(12.))
                        .text_color(if add_hover { self.fg() } else { self.dim() })
                        .group_hover("setup-machine", |s| s.text_color(self.fg())),
                )
                .child("Add environment"),
            );
        let body = if list || machines.is_empty() {
            self.environment_list(&machines, width, room, cx)
        } else {
            self.environment_map(width - 4., &machines, window, cx)
        };
        let routes = cx.global::<Routes>();
        let error = routes
            .load_error
            .clone()
            .or_else(|| {
                self.preferences
                    .environment
                    .error
                    .clone()
                    .filter(|_| self.preferences.environment.dialog.is_none())
            })
            .or_else(|| {
                routes.failed.iter().find_map(|(target, reason)| {
                    let saved = routes.saved.iter().find(|r| &r.endpoint == target)?;
                    Some(format!("Could not reconnect to {}. {reason}", saved.name))
                })
            });
        let local_focus = &self.preferences.environment.controls(cx).local;
        let local_track = self.toggle_track(local).when(
            self.preferences.nav_focus.as_ref() == Some(local_focus),
            |s| s.shadow(self.inset_focus_ring(1.)),
        );
        let mut sections=vec![
            self.section("This app",vec![self.settings_row("Local environment",
                if local {"Run agents on this computer. Turn off to use G3 Code only with remote environments."} else {"Turned off. Agents only run in remote environments."},
                self.settings_control("local-environment",cx,|this,w,cx|this.local_environment(w,cx))
                    .map(|s| self.environment_control_focus(s, local_focus, 0.)).aria_label("Local environment")
                    .h(px(if self.preferences.phone {22.} else {18.})).rounded_full().child(local_track))]),
            col().flex_none().gap(px(10.)).child(head).when_some(error,|s,e|s.child(small().text_color(rgb(0xf85454)).child(e))).child(body)
        ];
        if list && self.map_owner(cx).is_some() {
            sections.push(self.link_list(cx));
        }
        if machines.len() >= 2 && !self.client.chooser {
            sections.push(self.load_settings(&machines, cx));
        }
        self.remember_environment_focus();
        sections
    }
}
