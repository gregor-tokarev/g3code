use super::*;
mod interaction;
mod peers;
use interaction::{Drag, Gesture, Spot};

#[derive(Default)]
pub(super) struct Map {
    selected: Option<Node>,
    keyboard: Option<usize>,
    clicked: Option<usize>,
    roving: usize,
    hovered: Option<Node>,
    handle_focused: bool,
    pub(super) help: bool,
    drag: Option<Gesture>,
    spots: Vec<Spot>,
    ticked: Vec<Node>,
    viewport: Point<f32>,
    scale: Option<f32>,
    offset: Point<f32>,
    fit: f32,
    center: std::rc::Rc<std::cell::Cell<Point<Pixels>>>,
}

#[derive(Clone, PartialEq)]
enum Node {
    Peer(Id, bool),
    Device,
    Machine(Option<Endpoint>),
}

// One destination may have a desktop route and an incoming link. Only
// machines with no matching environment ID need a separate peer card.
struct Graph {
    owner: Option<EntityId>,
    links: Vec<api::EnvironmentLink>,
    peers: Vec<api::EnvironmentLink>,
}

impl Graph {
    fn source(&self, m: &Machine) -> bool {
        self.owner.is_some() && self.owner == m.view
    }
    fn incoming(&self, m: &Machine) -> Option<&api::EnvironmentLink> {
        self.links.iter().find(|l| Some(l.id) == m.environment)
    }
    fn matches(&self, m: &Machine, query: &str) -> bool {
        m.name.to_lowercase().contains(query)
            || self
                .incoming(m)
                .is_some_and(|link| link.name.to_lowercase().contains(query))
    }
}

impl Map {
    fn leave_nodes(&mut self) {
        self.keyboard = None;
        self.clicked = None;
        self.handle_focused = false;
    }

    fn highlight(&self) -> Option<&Node> {
        if self.drag.is_some() {
            return None;
        }
        self.hovered
            .as_ref()
            .or_else(|| {
                self.keyboard
                    .and_then(|i| self.spots.get(i))
                    .map(|s| &s.node)
            })
            .or(self.selected.as_ref())
    }

    fn hover(&mut self, node: &Node, inside: bool, cx: &mut Context<Workspace>) {
        if inside {
            self.hovered = Some(node.clone());
        } else if self.hovered.as_ref() == Some(node) {
            self.hovered = None;
        } else {
            return;
        }
        cx.notify();
    }
    fn can_fit(&self) -> bool {
        self.scale.is_some() || self.offset != Point::default()
    }

    fn zoom(&mut self, factor: f32, anchor: Point<f32>) {
        let old = self.scale.unwrap_or(self.fit);
        if factor == 0. {
            self.scale = None;
            self.offset = Point::default();
        } else {
            let next = (old * factor).clamp(0.3f32.min(self.fit), 2.);
            self.offset = anchor - (anchor - self.offset) * (next / old);
            self.scale = Some(next);
        }
    }

    fn choose(&mut self, key: Node) {
        self.help = false;
        self.selected = if self.selected.as_ref() == Some(&key) {
            None
        } else {
            Some(key)
        };
    }
}

const STEP: f32 = 84.;
const PEER_STEP: f32 = 56.;
const GREEN: u32 = 0x00bc90;

#[derive(Clone, Copy)]
struct Geometry {
    device: f32,
    extra: f32,
    target: f32,
    badge: f32,
    gap: f32,
    card: f32,
    width: f32,
    height: f32,
    fit: f32,
}
impl Geometry {
    fn new(width: f32, n: usize, peers: usize) -> Self {
        let padding = if width < 720. { 16. } else { 28. };
        let room = width - 2. * padding;
        // T3 measures the columns in 16px steps, then scales to the actual viewport.
        // At narrow widths shorten the wires before shrinking any labels.
        let linked = peers > 0;
        let columns = (width / 16.).floor() * 16. - 2. * padding;
        let normal = if linked { 754. } else { 474. };
        let ratio = if columns < normal {
            ((columns - normal) / (if linked { 186. } else { 88. })).max(-1.)
        } else {
            ((columns / 1.15 - normal) / (if linked { 152. } else { 80. })).clamp(0., 1.)
        };
        let measure = |min: f32, base: f32, max: f32| {
            (base + ratio * if ratio < 0. { base - min } else { max - base }).floor()
        };
        let device = measure(124., 136., 148.);
        let badge = measure(72., 82., 88.);
        let gap = measure(14., 20., 26.);
        let card = measure(148., 164., 180.);
        let target = measure(146., 188., 220.);
        let extra = if linked {
            target + measure(36., 92., 132.)
        } else {
            0.
        };
        let width = device + measure(28., 72., 112.) + badge + gap + card + extra;
        let fit = (room / width).clamp(0.01, 1.15);
        let total = (STEP * n.max(1) as f32).max(16. + PEER_STEP * peers as f32);
        let height = (fit * total + padding * 2.).ceil().clamp(180., 840.);
        Self {
            device,
            target,
            extra,
            badge,
            gap,
            card,
            width,
            height,
            fit: fit.min((height - 2. * padding) / total),
        }
    }
}

impl Workspace {
    // Clear and Fit remove themselves from the tab order after activation.
    // Return to the dialog's initial control when the trigger disappears.
    fn leave_map_action(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.client.chooser {
            self.focus.focus(w, cx);
        } else {
            self.preferences
                .discovery
                .control(&"close-settings".into(), cx)
                .focus(w, cx);
        }
    }

    // The graph is one tab stop. Arrow keys move within it and Tab returns
    // to the same machine after using the toolbar or zoom controls.
    fn tab_environment(
        &mut self,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = &self.preferences.environment;
        let controls = state.controls(cx);
        let map = &state.map;
        let wide = window.viewport_size().width >= px(768.);
        if !wide && self.preferences.compact_search {
            return false;
        }
        let navigation = &self.preferences.discovery;
        let mut stops = vec![controls.local.clone()];
        if !self.client.chooser {
            stops.insert(0, navigation.control(&"close-settings".into(), cx));
        }
        let view = stops.len();
        if wide {
            stops.push(controls.view[state.view_focus].clone());
        }
        stops.push(self.area_focus.add_environment.clone());
        if wide
            && !state.list
            && let Some(input) = self.preferences.inputs.get("machine-search")
        {
            stops.push(input.read(cx).focus_handle(cx));
            if !map.ticked.is_empty() {
                stops.push(controls.clear.clone());
            }
            if self.map_owner(cx).is_some() {
                stops.push(controls.batch.clone());
            }
            stops.extend([controls.help.clone(), controls.nodes.clone()]);
            stops.extend(controls.zoom[..2].iter().cloned());
            if map.can_fit() {
                stops.push(controls.zoom[2].clone());
            }
        }
        if controls.retry.is_rendered(window) {
            stops.push(controls.retry.clone());
        }
        if !self.client.chooser {
            self.load_setting_stops(&mut stops, cx);
        }
        if !self.client.chooser {
            stops.push(if wide {
                self.settings_search.read(cx).focus_handle(cx)
            } else {
                navigation.control(&"find-settings".into(), cx)
            });
        }
        let current = stops.iter().position(|h| h.is_focused(window)).or_else(|| {
            controls
                .view
                .iter()
                .any(|h| h.is_focused(window))
                .then_some(view)
        });
        let n = stops.len();
        // The general settings tab cycle handles the sidebar between Search
        // and Close. The environment controls occupy the rest of the cycle.
        if !self.client.chooser
            && (current.is_none() || current == Some(if shift { 0 } else { n - 1 }))
        {
            return false;
        }
        let index = if shift {
            (current.unwrap_or(0) + n - 1) % n
        } else {
            current.map_or(0, |i| (i + 1) % n)
        };
        let target = &stops[index];
        if !self.client.chooser && index == n - 1 {
            self.preferences.tabs.set_offset(Point::default());
        }
        let link = self.map_owner(cx).is_some_and(|owner| {
            map.spots
                .get(map.roving)
                .is_some_and(|s| s.node == Node::Machine(owner.client.endpoint.clone()))
        });
        if controls.nodes.is_focused(window) && link && shift == map.handle_focused {
            self.preferences.environment.map.handle_focused = !shift;
            return true;
        }
        let nodes = target == &controls.nodes;
        let search = self
            .preferences
            .inputs
            .get("machine-search")
            .filter(|f| f.read(cx).focus_handle(cx) == *target);
        let map = &mut self.preferences.environment.map;
        map.help = false;
        map.leave_nodes();
        if nodes {
            map.focus_node(map.roving, false);
            map.handle_focused = link && shift;
        }
        target.focus(window, cx);
        if let Some(field) = search {
            field.update(cx, |s, cx| s.select_all(window, cx));
        }
        true
    }

    fn drop_environment_link(&mut self, nodes: Vec<Node>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.map_owner(cx) else {
            return;
        };
        if nodes.is_empty() {
            self.link_form(false, w, cx);
            return;
        }
        let destinations = nodes
            .into_iter()
            .filter(|n| n != &Node::Machine(owner.client.endpoint.clone()))
            .collect::<Vec<_>>();
        if destinations.len() > 1 {
            self.link_form(true, w, cx);
            return;
        }
        let address = match destinations.first() {
            Some(Node::Peer(id, _)) => owner
                .state
                .links
                .iter()
                .find(|link| link.id == *id)
                .map(|l| l.address.clone()),
            Some(Node::Machine(Some(Endpoint::Direct(url)))) => Some(url.clone()),
            _ => None,
        };
        if let Some(address) = address {
            self.open_link_form(false, Some(address), w, cx);
        }
    }
    pub(super) fn batch_selected(&self, endpoint: &Endpoint) -> bool {
        self.preferences
            .environment
            .map
            .ticked
            .contains(&Node::Machine(Some(endpoint.clone())))
    }

    pub(in crate::ui) fn environment_key(
        &mut self,
        key: &str,
        primary: bool,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.preferences.dialog == Some(Dialog::Environment) {
            return self.environment_form_key(key, primary, shift, window, cx);
        }
        if primary || self.preferences.dialog.is_some() || !cx.has_global::<Routes>() {
            return false;
        }
        if key == "tab" {
            return self.tab_environment(shift, window, cx);
        }
        let focus = self.preferences.environment.controls(cx);
        if let Some(tab) = focus.view.iter().position(|h| h.is_focused(window)) {
            let next = match key {
                "left" | "right" => 1 - tab,
                "home" => 0,
                "end" => 1,
                _ => return false,
            };
            focus.view[next].focus(window, cx);
            self.preferences.environment.view_focus = next;
            return true;
        }
        if matches!(key, "enter" | "space") && self.area_focus.add_environment.is_focused(window) {
            self.add_environment(None, window, cx);
            return true;
        }
        if self.preferences.environment.list || window.viewport_size().width < px(768.) {
            return false;
        }
        let Some(input) = self.preferences.inputs.get("machine-search").cloned() else {
            return false;
        };
        let nodes = focus.nodes.clone();
        let map = &mut self.preferences.environment.map;
        if key == "escape" && map.help {
            map.help = false;
            return true;
        }
        if input.read(cx).focus_handle(cx).is_focused(window) {
            let q = input.read(cx).value().trim().to_lowercase();
            match key {
                "escape" if !input.read(cx).value().is_empty() => {
                    input.update(cx, |f, cx| f.set_value("", window, cx))
                }
                "enter" => {
                    if !q.is_empty() {
                        let matched = self
                            .machines(cx)
                            .iter()
                            .position(|m| m.name.to_lowercase().contains(&q))
                            .map(|i| i + 1)
                            .or_else(|| {
                                self.map_links(cx)
                                    .iter()
                                    .find(|p| p.name.to_lowercase().contains(&q))
                                    .and_then(|p| {
                                        let machines = self.machines(cx);
                                        let node = machines
                                            .iter()
                                            .find(|m| m.environment == Some(p.id))
                                            .map_or(Node::Peer(p.id, false), |m| {
                                                Node::Machine(m.endpoint.clone())
                                            });
                                        self.preferences
                                            .environment
                                            .map
                                            .spots
                                            .iter()
                                            .position(|s| s.node == node)
                                    })
                            });
                        if let Some(i) = matched {
                            self.preferences.environment.map.focus_node(i, true);
                            nodes.focus(window, cx);
                        }
                    }
                }
                _ => return false,
            }
            return true;
        }
        if !nodes.is_focused(window) {
            return false;
        }
        match key {
            "escape" if map.selected.is_some() => {
                map.selected = None;
            }
            "+" | "=" => map.zoom(1.25, Point::default()),
            "-" => map.zoom(0.8, Point::default()),
            "0" => map.zoom(0., Point::default()),
            "enter" | "space" if map.handle_focused => {
                map.handle_focused = false;
                self.link_form(false, window, cx);
            }
            "up" | "down" | "left" | "right" => map.move_focus(key),
            "enter" | "space" if map.keyboard.or(map.clicked).is_some() => {
                if let Some(spot) = map.keyboard.or(map.clicked).and_then(|i| map.spots.get(i)) {
                    if key == "space" && spot.node != Node::Device {
                        map.tick(spot.node.clone());
                    } else {
                        map.choose(spot.node.clone());
                    }
                }
            }
            _ => return false,
        }
        true
    }

    fn environment_toolbar(
        &self,
        field: &Entity<InputState>,
        found: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let search_focus = field.read(cx).focus_handle(cx);
        let focused = search_focus.is_focused(window);
        let count = match found {
            0 => "No machine by that name".to_string(),
            1 => "1 match".to_string(),
            n => format!("{n} matches"),
        };
        let search = field.clone();
        row()
            .px(px(12.))
            .pt(px(6.))
            .pb(px(7.))
            .flex_wrap()
            .bg(self.bg().opacity(0.5))
            .gap_x(px(12.))
            .gap_y(px(6.))
            .flex_none()
            .child(
                row()
                    .relative()
                    .h(px(28.))
                    .w(px(192.))
                    .flex_none()
                    .border_1()
                    .border_color(if focused {
                        self.settings_accent()
                    } else {
                        self.field_border()
                    })
                    .rounded(px(8.))
                    .map(|s| self.reveal_environment_control(s, &search_focus))
                    .when(focused, |s| s.shadow(self.environment_input_ring()))
                    .when(!focused && self.state.options.light, |s| {
                        s.shadow(self.settings_shadow())
                    })
                    .bg(if self.state.options.light {
                        self.bg()
                    } else {
                        rgb(0x0b0b0b)
                    })
                    .pl(px(8.))
                    .child(
                        row()
                            .id("machine-search-icon")
                            .cursor_text()
                            .on_click(cx.listener(move |_, _, w, cx| {
                                search.update(cx, |field, cx| field.focus(w, cx));
                            }))
                            .mr(px(-4.))
                            .child(
                                icon("search")
                                    .size(px(16.))
                                    .text_color(self.fg().opacity(0.8)),
                            ),
                    )
                    .child(
                        self.editable_input(field, cx)
                            .aria_label("Find a machine on the map")
                            .appearance(false)
                            .bordered(false)
                            .flex_1(),
                    ),
            )
            .when(!field.read(cx).value().trim().is_empty(), |s| {
                s.child(
                    small()
                        .text_size(px(11.))
                        .text_color(self.dim())
                        .flex_none()
                        .whitespace_nowrap()
                        .child(count),
                )
            })
            .child(self.environment_map_actions(cx))
    }

    fn environment_map_actions(&self, cx: &Context<Self>) -> Div {
        let help = self.preferences.environment.map.help;
        let selected = self.preferences.environment.map.ticked.len();
        let controls = self.preferences.environment.controls(cx);
        let hover = self.environment_hover();
        row()
            .relative()
            .flex_none()
            .ml_auto()
            .gap(px(8.))
            .when(selected > 0, |s| {
                s.child(
                    small()
                        .text_size(px(11.))
                        .child(format!("{selected} selected")),
                )
                .child(
                    self.settings_control("clear-machines", cx, |this, w, cx| {
                        let map = &mut this.preferences.environment.map;
                        map.leave_nodes();
                        map.ticked.clear();
                        this.leave_map_action(w, cx);
                    })
                    .map(|s| self.environment_control_focus(s, &controls.clear, 2.))
                    .h(px(24.))
                    .ml(px(-4.))
                    .px(px(8.))
                    .hover(|s| s.bg(hover).text_color(self.fg()))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .child("Clear"),
                )
            })
            .when(self.map_owner(cx).is_some(), |s| {
                s.child(
                    self.settings_button("batch-link", cx, |this, w, cx| {
                        this.link_form(true, w, cx)
                    })
                    .map(|s| self.environment_control_focus(s, &controls.batch, 0.))
                    .h(px(24.))
                    .px(px(6.))
                    .text_size(px(12.))
                    .child("Link several…"),
                )
            })
            .child(
                self.settings_control("environment-help", cx, move |this, w, cx| {
                    let map = &mut this.preferences.environment.map;
                    map.leave_nodes();
                    map.help = !help;
                    this.preferences.environment.controls(cx).help.focus(w, cx);
                })
                .when_else(
                    help,
                    |s| s.track_focus(&controls.help),
                    |s| self.environment_control_focus(s, &controls.help, 2.),
                )
                .aria_label("How to use the map")
                .size(px(24.))
                .when(help, |s| s.bg(hover))
                .hover(|s| s.bg(hover))
                .child(
                    icon("circle-question-mark")
                        .size(px(14.))
                        .text_color(self.dim()),
                ),
            )
            .when(help, |s| {
                s.child(
                    deferred(
                        div().absolute().top(px(28.)).right_0().child(
                            anchored()
                                .anchor(Anchor::TopRight)
                                .snap_to_window_with_margin(px(6.))
                                .child(self.environment_map_help(cx)),
                        ),
                    )
                    .priority(4),
                )
            })
    }

    fn environment_map_help(&self, cx: &Context<Self>) -> Stateful<Div> {
        col()
            .id("environment-help-popover")
            .w(px(256.))
            .rounded(px(8.))
            .shadow(self.environment_popup_shadow())
            .bg(self.surface())
            .border_1()
            .border_color(self.field_border())
            .text_color(self.dim())
            .py(px(8.))
            .px(px(12.))
            .gap(px(4.))
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.preferences.environment.map.help = false;
                cx.notify();
            }))
            .children(
                [
                    Some("Select a machine to manage it."),
                    self.map_owner(cx)
                        .is_some()
                        .then_some("Drag a plus onto a machine to link them."),
                    self.map_owner(cx)
                        .is_some()
                        .then_some("Shift-click or Shift-drag to select several"),
                    Some("A link reaches one machine and stops there."),
                ]
                .into_iter()
                .flatten()
                .map(|text| {
                    row()
                        .items_start()
                        .gap(px(10.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .child("•")
                        .child(div().min_w_0().flex_1().whitespace_normal().child(text))
                }),
            )
    }

    fn environment_legend(&self, cx: &Context<Self>) -> Div {
        let mut key = row()
            .h(px(40.))
            .border_b_1()
            .border_color(self.settings_line())
            .bg(self.bg().opacity(0.5))
            .px(px(12.))
            .gap(px(12.))
            .text_color(self.dim())
            .text_size(px(11.))
            .line_height(px(16.));
        let gray = self.dim().opacity(0.42);
        for label in ["In use", "Standby", "Offline", "Link"] {
            let marker = match label {
                "Offline" => row()
                    .gap(px(3.))
                    .children((0..3).map(|_| div().w(px(4.)).h(px(2.)).bg(gray))),
                "Link" => {
                    let color = self.fg().opacity(0.7);
                    div().w(px(22.)).h(px(6.)).child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, win, _| {
                                let mut wedge = PathBuilder::fill();
                                wedge.move_to(point(b.left(), b.center().y));
                                wedge.line_to(point(b.right(), b.top() + px(0.5)));
                                wedge.line_to(point(b.right(), b.bottom() - px(0.5)));
                                wedge.close();
                                if let Ok(path) = wedge.build() {
                                    win.paint_path(path, color);
                                }
                            },
                        )
                        .size_full(),
                    )
                }
                _ => {
                    div()
                        .w(px(18.))
                        .h(px(2.))
                        .bg(if label == "In use" { rgb(GREEN) } else { gray })
                }
            };
            key = key.child(row().gap(px(6.)).child(marker).child(label));
        }
        let mut buttons = row()
            .p(px(2.))
            .gap(px(4.))
            .rounded(px(8.))
            .bg(self.surface().opacity(0.9))
            .shadow(self.settings_shadow())
            .border_1()
            .border_color(self.edge().opacity(0.6));
        for (i, (name, label, factor)) in [
            ("minus", "Zoom out", 0.8),
            ("plus", "Zoom in", 1.25),
            ("maximize", "Fit the map to view", 0.),
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("environment-{name}");
            let disabled = factor == 0. && !self.preferences.environment.map.can_fit();
            let control = if disabled {
                row().id(id).justify_center().opacity(0.64)
            } else {
                self.settings_control(id, cx, move |this, w, cx| {
                    let map = &mut this.preferences.environment.map;
                    map.leave_nodes();
                    map.help = false;
                    map.zoom(factor, Point::default());
                    if factor == 0. {
                        this.leave_map_action(w, cx);
                    } else {
                        this.preferences.environment.controls(cx).zoom[i].focus(w, cx);
                    }
                })
                .hover(|s| s.bg(self.environment_hover()))
            };
            buttons = buttons.child(
                control
                    .map(|s| {
                        self.environment_control_focus(
                            s,
                            &self.preferences.environment.controls(cx).zoom[i],
                            2.,
                        )
                    })
                    .aria_label(label)
                    .size(px(24.))
                    .child(icon(name).size(px(14.)).text_color(self.dim())),
            );
        }
        key.child(spacer()).child(buttons)
    }

    fn map_details(&self, machines: &[Machine], graph: &Graph, cx: &Context<Self>) -> Div {
        let selection = &self.preferences.environment.map.selected;
        let links = &graph.links;
        if let Some(Node::Peer(id, edge)) = selection
            && let Some(link) = links.iter().find(|l| l.id == *id)
        {
            return self.peer_info(link, *edge, cx);
        }
        let count = machines.len();
        let connected = machines.iter().filter(|m| m.connected).count();
        let bottom = col().flex_none();
        if selection == &Some(Node::Device) {
            return bottom
                .px(px(16.))
                .py(px(12.))
                .gap(px(8.))
                .child(
                    row()
                        .gap(px(8.))
                        .font_weight(weight())
                        .child("This device")
                        .child(
                            small()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(self.dim())
                                .child(format!("{connected} of {count} connected")),
                        ),
                )
                .child(
                    small()
                        .line_height(px(16.))
                        .text_color(self.dim())
                        .child("Each line from here is a saved route to an environment."),
                );
        }
        let Some(machine) = machines
            .iter()
            .find(|m| selection == &Some(Node::Machine(m.endpoint.clone())))
        else {
            return bottom
                .px(px(16.))
                .pt(px(12.))
                .pb(px(20.))
                .font_weight(weight())
                .child(if links.is_empty() {
                    format!(
                        "{count} machine{}, no links",
                        if count == 1 { "" } else { "s" }
                    )
                } else {
                    format!(
                        "{} machines, {} link{}",
                        count + graph.peers.len(),
                        links.len(),
                        if links.len() == 1 { "" } else { "s" }
                    )
                });
        };
        let mut info = format!("{} · {}", machine.label(), machine.status());
        if !machine.version.is_empty() {
            info.push_str(" · ");
            info.push_str(&machine.version);
        }
        let linked = graph.source(machine);
        let incoming = graph.incoming(machine);
        let access = machine.view.and_then(|id| {
            let owner = if id == self.host_id {
                self
            } else {
                self.other_hosts(cx)
                    .into_iter()
                    .find(|(key, _)| *key == id)?
                    .1
            };
            let scopes = owner.state.client_scopes.as_ref()?;
            Some((owner.state.environment_id, scopes.clone()))
        });
        let count = links.len();
        let summary = match count {
            0 => "Links to no one".into(),
            1 => "Links to 1 machine".into(),
            n => format!("Links to {n} machines"),
        };
        bottom
            .child(
                row()
                    .h(px(56.))
                    .px(px(16.))
                    .gap(px(12.))
                    .child(icon(machine.glyph).size(px(16.)))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(weight())
                                    .child(broadcast::label(machine.name.clone(),cx)),
                            )
                            .child(row().gap(px(6.)).text_size(px(12.)).text_color(self.dim())
                                .when_some(access,|s,(id,scopes)|s
                                    .child(if scopes.contains(&Scope::Operate){"Permissions"}else{"Read-only"})
                                    .child(self.scope_summary(id,&scopes,cx)))
                                .child(small().truncate().child(broadcast::label(info,cx)))),
                    )
                    .child(self.route_actions(machine, cx)),
            )
            .child(
                col()
                    .border_t_1()
                    .border_color(self.settings_line())
                    .min_h(px(if linked { 89. } else { 117. }))
                    .pt(px(10.))
                    .px(px(16.))
                    .justify_between()
                    .pb(px(20.))
                    .when(linked, |s| {
                        s.child(
                            row()
                                .gap(px(12.))
                                .child(small().font_weight(weight()).child(summary))
                                .child(self.link_button(cx)),
                        )
                        .children(links.iter().map(|l| self.link_summary(l,&l.name,cx)))
                    })
                    .when(!linked, |s| {
                        let name=broadcast::label(machine.name.clone(),cx);
                        let reason=if !machine.connected {
                            format!("Connect to {name} to see its links.")
                        } else if machine.endpoint.is_some(){
                            format!("This app may not read the links {name} holds.")
                        } else {
                            format!("To link from {name}, turn on Linked environments in its Labs settings.")
                        };
                        s.child(small().text_color(self.dim()).child(reason))
                    })
                    .when_some(incoming,|s,link|{
                        let from=self.map_owner(cx).map(|o|o.desktop_host_name(cx)).unwrap_or_default();
                        s.child(small().font_weight(weight()).child("Linked from 1 machine"))
                            .child(self.link_summary(link,&from,cx))
                    })
                    .when(incoming.is_none() && (!linked || count == 0), |s| {
                        s.child(
                            small()
                                .font_weight(weight())
                                .child("No known machine links here"),
                        )
                    }),
            )
    }

    fn machine_node(
        &self,
        index: usize,
        machine: Option<&Machine>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let node = machine.map_or(Node::Device, |m| Node::Machine(m.endpoint.clone()));
        let map = &self.preferences.environment.map;
        let active = map.selected.as_ref() == Some(&node);
        let hovered = node.clone();
        let focus = map.keyboard == Some(index);
        let device = machine.is_none();
        let border = self.fg().opacity(if device { 0.25 } else { 0.20 });
        let hover = self.fg().opacity(if device { 0.50 } else { 0.45 });
        let mut button = self
            .settings_control(format!("machine-{index}"), cx, move |this, w, cx| {
                let map = &mut this.preferences.environment.map;
                map.press(node.clone(), w.modifiers());
                this.preferences.environment.controls(cx).nodes.focus(w, cx);
            })
            .absolute()
            .justify_start()
            .gap(px(8. * scale))
            .bg(if self.state.options.light {
                self.surface()
            } else {
                rgb(0x111111)
            })
            .border(px(scale))
            .border_color(border)
            .when(!device, |s| {
                let mut shadow = self.settings_shadow();
                shadow.push(BoxShadow {
                    color: rgba(0x0000000d).into(),
                    offset: point(px(0.), px(scale)),
                    blur_radius: px(3. * scale),
                    spread_radius: px(0.),
                    inset: false,
                });
                s.shadow(shadow)
            })
            .when(focus, |s| {
                self.reveal_environment_control(s, &self.preferences.environment.controls(cx).nodes)
            })
            .when(active || focus, |s| {
                s.child(
                    div()
                        .absolute()
                        .inset_0()
                        .when(device, |s| s.rounded_full())
                        .when(!device, |s| s.rounded(px(7. * scale)))
                        .border(px(2. * scale))
                        .border_color(self.settings_accent()),
                )
            })
            .hover(move |s| s.border_color(hover))
            .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                this.preferences
                    .environment
                    .map
                    .hover(&hovered, *inside, cx);
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .text_size(px(12. * scale))
            .line_height(px(17. * scale))
            .overflow_hidden();
        if let Some(m) = machine {
            button = button
                .h(px(56. * scale))
                .rounded(px(8. * scale))
                .px(px(10. * scale))
                .child(
                    row()
                        .relative()
                        .size(px(24. * scale))
                        .flex_none()
                        .justify_center()
                        .rounded(px(6. * scale))
                        .bg(if self.state.options.light {
                            self.scheme_color("surface", rgb(0xfafafa))
                        } else {
                            self.over()
                        })
                        .child(
                            icon(m.glyph)
                                .size(px(14. * scale))
                                .text_color(self.fg().opacity(0.8)),
                        )
                        .child(
                            div()
                                .absolute()
                                .bottom(px(-2. * scale))
                                .right(px(-2. * scale))
                                .rounded_full()
                                .size(px(6. * scale))
                                .bg(if m.connected {
                                    rgb(0x00bc7d)
                                } else {
                                    self.dim()
                                }),
                        ),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(broadcast::label(m.name.clone(), cx)),
                        )
                        .child(
                            div()
                                .max_w(px(122. * scale))
                                .text_size(px(11. * scale))
                                .line_height(px(16. * scale))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(self.dim())
                                .truncate()
                                .child(if !m.connected {
                                    m.status().to_string()
                                } else if let Some(owner) =
                                    self.map_owner(cx).filter(|o| Some(o.host_id) == m.view)
                                {
                                    match owner.state.links.len() {
                                        0 => "No links out".into(),
                                        1 => "1 link out".into(),
                                        n => format!("{n} links out"),
                                    }
                                } else if m.endpoint.is_some() {
                                    "Links not readable from here".to_string()
                                } else {
                                    "Linked environments is off".to_string()
                                }),
                        ),
                );
        } else {
            button = button
                .h(px(44. * scale))
                .rounded_full()
                .px(px(14. * scale))
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    icon("app-window")
                        .size(px(16. * scale))
                        .text_color(self.dim()),
                )
                .child("This device");
        }
        button
    }

    fn environment_scene(
        &self,
        width: f32,
        g: Geometry,
        machines: &[Machine],
        graph: &Graph,
        query: &str,
        cx: &Context<Self>,
    ) -> Div {
        let map = &self.preferences.environment.map;
        let scale = map.scale.unwrap_or(g.fit);
        let left = (width - g.width * scale) / 2. + map.offset.x;
        let top = (g.height - STEP * machines.len() as f32 * scale) / 2. + map.offset.y;
        let center_y = g.height / 2. + map.offset.y + 14. * scale;
        let machine_x = left + (g.width - g.card - g.extra) * scale;
        let pill_left = machine_x - (g.gap + g.badge) * scale;
        let wire_start = left + g.device * scale;
        let grid = 24. * scale;
        let dots = self.edge();
        let origin = map.center.clone();
        let mut scene = div()
            .id("environment-map")
            .track_focus(&self.preferences.environment.controls(cx).nodes)
            .aria_label("Map of your machines")
            .relative()
            .h(px(g.height))
            .flex_none()
            .w_full()
            .overflow_hidden()
            .bg(self.bg().opacity(0.5))
            .cursor(if map.drag.is_some() {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, w, cx| {
                    let map = &mut this.preferences.environment.map;
                    map.begin(
                        if event.modifiers.shift {
                            Drag::Box
                        } else {
                            Drag::Pan
                        },
                        event.position,
                    );
                    this.focus.focus(w, cx);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                let map = &mut this.preferences.environment.map;
                if map.drag.is_some() {
                    map.motion(e.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, w, cx| {
                    if let Some(nodes) = this.preferences.environment.map.finish(event.position) {
                        this.drop_environment_link(nodes, w, cx);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.preferences.environment.map.drag = None;
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                if e.modifiers.control || e.modifiers.platform {
                    let map = &mut this.preferences.environment.map;
                    let anchor = e.position - map.center.get();
                    // X11 sends three lines per notch, matching Chromium's
                    // 120-pixel wheel delta. Preserve continuous trackpad deltas.
                    let delta = unscale_px(e.delta.pixel_delta(px(40.)).y);
                    map.zoom(
                        (delta * 0.01).exp(),
                        point(unscale_px(anchor.x), unscale_px(anchor.y)),
                    );
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    move |b, _, _| origin.set(b.center()),
                    move |b, _, window, _| {
                        let mut x = (left + grid / 2.).rem_euclid(grid);
                        while x < unscale_px(b.size.width) {
                            let mut y = (top + grid / 2.).rem_euclid(grid);
                            while y < unscale_px(b.size.height) {
                                window.paint_quad(
                                    fill(
                                        Bounds::new(
                                            b.origin + point(px(x - 1.2), px(y - 1.2)),
                                            size(px(2.4), px(2.4)),
                                        ),
                                        dots,
                                    )
                                    .corner_radii(px(1.2)),
                                );
                                y += grid;
                            }
                            x += grid;
                        }
                    },
                )
                .absolute()
                .inset_0(),
            );
        for (x, text) in [(left, "This app"), (machine_x, "Environments")] {
            scene = scene.child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(top))
                    .text_color(self.dim())
                    .font_weight(weight())
                    .text_size(px(11. * scale))
                    .line_height(px(18. * scale))
                    .whitespace_nowrap()
                    .child(text),
            );
        }
        if let Some(index) = machines.iter().position(|m| graph.source(m)) {
            let mid = top + (56. + STEP * index as f32) * scale;
            if g.extra > 0. {
                let origin = point(machine_x + g.card * scale, mid);
                scene = scene.child(self.peer_graph(origin, center_y, g, query, &graph.peers, cx));
            }
            for (i, m) in machines.iter().enumerate() {
                if let Some(link) = graph.incoming(m)
                    && i != index
                {
                    scene = scene.child(self.route_link(
                        point(machine_x, mid),
                        top + (56. + STEP * i as f32) * scale,
                        scale,
                        link,
                        m,
                        cx,
                    ));
                }
            }
        }
        for (i, m) in machines.iter().enumerate() {
            let mid = top + (56. + STEP * i as f32) * scale;
            let outside = match map.highlight() {
                Some(Node::Peer(id, _)) => !graph.source(m) && m.environment != Some(*id),
                Some(Node::Machine(endpoint)) => endpoint != &m.endpoint,
                _ => false,
            };
            let wire = if m.connected {
                rgb(GREEN)
            } else {
                self.dim().opacity(0.55)
            };
            let wire = if outside { wire.opacity(0.25) } else { wire };
            let turn = (wire_start + pill_left) / 2.;
            let h = (scale * 1.5).max(1.);
            let unmatched = outside || !graph.matches(m, query);
            let route = m
                .endpoint
                .as_ref()
                .map_or("This device", Endpoint::route_label);
            let connected = m.connected;
            scene = scene
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, w, _| {
                            let at = |x, y| bounds.origin + point(px(x), px(y));
                            let mut line = PathBuilder::stroke(px(h));
                            if !connected {
                                line = line.dash_array(&[px(4. * scale), px(4. * scale)]);
                            }
                            line.move_to(at(wire_start - 1., center_y));
                            line.cubic_bezier_to(
                                at(pill_left, mid),
                                at(turn, center_y),
                                at(turn, mid),
                            );
                            line.line_to(at(machine_x + 1., mid));
                            if let Ok(line) = line.build() {
                                w.paint_path(line, wire);
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    row()
                        .absolute()
                        .top(px(mid - 9. * scale))
                        .left(px(pill_left))
                        .h(px(18. * scale))
                        .w(px(g.badge * scale))
                        .px(px(6. * scale))
                        .rounded_full()
                        .border(px(scale))
                        .border_color(wire)
                        .bg(self.bg())
                        .justify_center()
                        .font_weight(weight())
                        .text_size(px(11. * scale))
                        .line_height(px(14. * scale))
                        .whitespace_nowrap()
                        .when(outside, |s| {
                            s.font_weight(FontWeight::NORMAL)
                                .text_color(self.dim().opacity(0.45))
                        })
                        .child(div().min_w_0().truncate().child(route)),
                )
                .child(
                    self.machine_node(i + 1, Some(m), scale, cx)
                        .left(px(machine_x))
                        .top(px(mid - 28. * scale))
                        .w(px(g.card * scale))
                        .when(unmatched, |s| s.opacity(0.40)),
                );
            if graph.source(m) {
                scene = scene.child(
                    row()
                        .id("machine-link-plus")
                        .cursor_pointer()
                        .justify_center()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, e: &MouseDownEvent, w, cx| {
                                this.preferences
                                    .environment
                                    .map
                                    .begin(Drag::Link, e.position);
                                this.focus.focus(w, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .aria_label("Link another machine")
                        .when(map.handle_focused, |s| s.border_2().border_color(self.fg()))
                        .size(px(18. * scale))
                        .rounded_full()
                        .bg(self.settings_accent())
                        .absolute()
                        .left(px(machine_x + (g.card - 9.) * scale))
                        .top(px(mid - 9. * scale))
                        .child(icon("plus").size(px(12. * scale)).text_color(rgb(0xffffff))),
                );
            }
        }
        scene = scene.child(
            self.machine_node(0, None, scale, cx)
                .left(px(left))
                .top(px(center_y - 22. * scale))
                .w(px(g.device * scale))
                .when(!query.is_empty(), |s| s.opacity(0.40)),
        );
        div().h(px(g.height)).child(
            scene
                .h(px(g.height - 1.))
                .child(map.overlay(self.settings_accent())),
        )
    }

    pub(super) fn environment_map(
        &mut self,
        width: f32,
        machines: &[Machine],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let field = self.settings_input("machine-search", "Find a machine", window, cx);
        if !self
            .preferences
            .environment
            .controls(cx)
            .nodes
            .is_focused(window)
        {
            self.preferences.environment.map.leave_nodes();
        }
        let query = field.read(cx).value().trim().to_lowercase();
        let owner = self.map_owner(cx);
        let links = self.map_links(cx);
        let graph = Graph {
            owner: owner.map(|o| o.host_id),
            links: links.to_vec(),
            peers: links
                .iter()
                .filter(|p| !machines.iter().any(|m| m.environment == Some(p.id)))
                .cloned()
                .collect(),
        };
        let found = machines.iter().filter(|m| graph.matches(m, &query)).count();
        let peers = &graph.peers;
        let found = found
            + peers
                .iter()
                .filter(|p| p.name.to_lowercase().contains(&query))
                .count();
        let geometry = Geometry::new(width, machines.len(), peers.len());
        self.preferences
            .environment
            .map
            .layout(width, geometry, machines, &graph);
        self.group(vec![
            self.environment_toolbar(&field, found, window, cx),
            self.environment_scene(width, geometry, machines, &graph, &query, cx),
            self.environment_legend(cx),
            col()
                .flex_none()
                .min_h(px(80.))
                .when(self.preferences.environment.offline(), |s| {
                    s.child(self.environment_retry(false, cx))
                })
                .child(self.map_details(machines, &graph, cx)),
        ])
    }
}
