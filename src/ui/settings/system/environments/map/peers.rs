use super::*;

fn date(timestamp: i64) -> String {
    chrono::DateTime::from_timestamp(timestamp, 0)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%b %-d, %Y, %-I:%M %p")
                .to_string()
        })
        .unwrap_or_else(|| "—".to_string())
}

fn access(link: &api::EnvironmentLink) -> usize {
    menus::MODES
        .iter()
        .position(|(p, _, _)| Some(p) == link.permission.as_ref())
        .map_or(0, |n| n + 1)
}

fn meter(link: &api::EnvironmentLink, fg: Rgba, scale: f32) -> Div {
    row()
        .flex_none()
        .items_end()
        .gap(px(scale))
        .children((0..5).map(|i| {
            div()
                .w(px(3. * scale))
                .rounded(px(0.75 * scale))
                .h(px((4. + i as f32 * 2.) * scale))
                .bg(fg.opacity(if i <= access(link) { 1. } else { 0.22 }))
        }))
}

impl Workspace {
    fn peer_action(&self, id: Id, edge: bool, cx: &Context<Self>) -> Stateful<Div> {
        self.settings_control(format!("link-node-{id}-{edge}"), cx, move |this, w, cx| {
            let map = &mut this.preferences.environment.map;
            map.press(Node::Peer(id, edge), w.modifiers());
            this.preferences.environment.controls(cx).nodes.focus(w, cx);
        })
        .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
            this.preferences
                .environment
                .map
                .hover(&Node::Peer(id, edge), *inside, cx);
        }))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    // For a peer that is also a desktop destination, draw the link between
    // the existing cards, with its permission in the gap beside the target.
    pub(super) fn route_link(
        &self,
        source: Point<f32>,
        target_y: f32,
        scale: f32,
        link: &api::EnvironmentLink,
        m: &Machine,
        cx: &Context<Self>,
    ) -> Div {
        let map = &self.preferences.environment.map;
        let selected = map.selected == Some(Node::Peer(link.id, true));
        let highlighted = match map.highlight() {
            Some(Node::Peer(id, _)) => *id == link.id,
            Some(Node::Machine(endpoint)) => {
                *endpoint == m.endpoint
                    || self
                        .map_owner(cx)
                        .is_some_and(|o| *endpoint == o.client.endpoint)
            }
            _ => false,
        };
        let fg = if selected {
            self.settings_accent()
        } else if matches!(
            link.status.as_str(),
            "Reachable" | "Status check unavailable"
        ) {
            self.fg()
        } else {
            rgb(0xff4848)
        };
        let alpha = if highlighted {
            1.
        } else if map.highlight().is_some() {
            0.25
        } else {
            0.68
        };
        let color = fg.opacity(alpha);
        let height = [1.25, 1.75, 2.25, 2.75, 3.5][access(link)] * scale;
        let turn = source.x - 12. * scale;
        let y = target_y + (source.y - target_y).signum() * STEP * scale / 2.;
        div()
            .absolute()
            .inset_0()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        let at = |x, y| bounds.origin + point(px(x), px(y));
                        let mut line = PathBuilder::stroke(px(height.max(1.)));
                        line.move_to(at(source.x, source.y));
                        line.line_to(at(turn, source.y));
                        line.line_to(at(turn, target_y));
                        line.line_to(at(source.x - 5. * scale, target_y));
                        if let Ok(path) = line.build() {
                            w.paint_path(path, color);
                        }
                        let mut arrow = PathBuilder::fill();
                        arrow.move_to(at(source.x - 7. * scale, target_y - 4. * scale));
                        arrow.line_to(at(source.x, target_y));
                        arrow.line_to(at(source.x - 7. * scale, target_y + 4. * scale));
                        arrow.close();
                        if let Ok(path) = arrow.build() {
                            w.paint_path(path, color);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                self.peer_action(link.id, true, cx)
                    .absolute()
                    .left(px(turn - 5. * scale))
                    .top(px(y - 9. * scale))
                    .h(px(18. * scale))
                    .px(px(6. * scale))
                    .rounded_full()
                    .border_1()
                    .border_color(color.opacity(0.45))
                    .bg(self.surface())
                    .text_color(color)
                    .gap(px(5. * scale))
                    .text_size(px(11. * scale))
                    .whitespace_nowrap()
                    .child(meter(link, color, scale * 0.8))
                    .child(links::option(access(link)).0),
            )
    }

    pub(super) fn peer_graph(
        &self,
        origin: Point<f32>,
        center: f32,
        g: Geometry,
        query: &str,
        links: &[api::EnvironmentLink],
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.preferences.environment.map.scale.unwrap_or(g.fit);
        let selected = &self.preferences.environment.map.selected;
        let left = origin.x + (g.extra - g.target) * scale;
        let first = center - (links.len().saturating_sub(1) as f32) * PEER_STEP * scale / 2.;
        let mut graph = div().absolute().inset_0().child(
            div()
                .absolute()
                .top(px(first - 56. * scale))
                .left(px(left))
                .text_size(px(11. * scale))
                .line_height(px(18. * scale))
                .font_weight(weight())
                .whitespace_nowrap()
                .text_color(self.dim())
                .child("Linked machines"),
        );
        for (i, link) in links.iter().enumerate() {
            let mid = first + i as f32 * PEER_STEP * scale;
            let map = &self.preferences.environment.map;
            let focus = map
                .keyboard
                .and_then(|i| map.spots.get(i))
                .is_some_and(|s| s.node == Node::Peer(link.id, false));
            let active = selected == &Some(Node::Peer(link.id, false)) || focus;
            let edge = selected == &Some(Node::Peer(link.id, true));
            let lit = edge
                || match map.highlight() {
                    Some(Node::Machine(m)) => {
                        self.map_owner(cx).is_some_and(|o| m == &o.client.endpoint)
                    }
                    Some(Node::Peer(id, _)) => *id == link.id,
                    _ => false,
                };
            let outside = map.highlight().is_some() && !lit;
            let wire = if edge {
                self.settings_accent()
            } else if !matches!(
                link.status.as_str(),
                "Reachable" | "Status check unavailable"
            ) {
                rgb(0xff4848)
            } else {
                self.fg()
            };
            let wire = if lit {
                wire
            } else if outside {
                wire.opacity(0.25)
            } else {
                wire.opacity([0.4, 0.5, 0.62, 0.76, 0.9][access(link)])
            };
            let stroke =
                ([1.25, 1.75, 2.25, 2.75, 3.5][access(link)] + if edge { 1. } else { 0. }) * scale;
            let turn = origin.x + ((left - origin.x) * 0.35).min(24. * scale);
            let arrow = canvas(
                |_, _, _| (),
                move |b, _, win, _| {
                    let mut triangle = PathBuilder::fill();
                    triangle.move_to(point(b.left(), b.top()));
                    triangle.line_to(point(b.right(), b.center().y));
                    triangle.line_to(point(b.left(), b.bottom()));
                    triangle.close();
                    if let Ok(path) = triangle.build() {
                        win.paint_path(path, wire);
                    }
                },
            )
            .w(px(7. * scale))
            .h(px(8. * scale));
            graph = graph
                .child(
                    div()
                        .absolute()
                        .top(px(origin.y - stroke / 2.))
                        .left(px(origin.x))
                        .w(px(turn - origin.x + 1.))
                        .h(px(stroke.max(1.)))
                        .bg(wire),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(turn))
                        .top(px(origin.y.min(mid)))
                        .w(px(stroke.max(1.)))
                        .h(px((origin.y - mid).abs()))
                        .bg(wire),
                )
                .child(
                    self.peer_action(link.id, true, cx)
                        .absolute()
                        .left(px(turn))
                        .top(px(mid - 9.))
                        .h(px(18.))
                        .w(px(left - turn))
                        .gap_0()
                        .child(div().flex_1().h(px(stroke.max(1.))).bg(wire))
                        .child(arrow),
                )
                .child(
                    self.peer_action(link.id, false, cx)
                        .absolute()
                        .when(focus, |s| {
                            self.reveal_environment_control(
                                s,
                                &self.preferences.environment.controls(cx).nodes,
                            )
                        })
                        .left(px(left))
                        .top(px(mid - 22. * scale))
                        .w(px(g.target * scale))
                        .h(px(44. * scale))
                        .px(px(11. * scale))
                        .gap(px(9. * scale))
                        .rounded(px(8. * scale))
                        .border_1()
                        .border_color(if active {
                            self.settings_accent()
                        } else {
                            self.edge()
                        })
                        .when(active, |s| {
                            s.shadow(vec![BoxShadow {
                                color: self.settings_accent().opacity(0.65).into(),
                                offset: Point::default(),
                                blur_radius: px(0.),
                                spread_radius: px(1.),
                                inset: false,
                            }])
                        })
                        .bg(self.scheme_color(
                            "surface",
                            if self.state.options.light {
                                rgb(0xffffff)
                            } else {
                                rgb(0x111111)
                            },
                        ))
                        .when(outside || !link.name.to_lowercase().contains(query), |s| {
                            s.opacity(0.4)
                        })
                        .child(self.peer_dot(link))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(12. * scale))
                                        .line_height(px(16. * scale))
                                        .truncate()
                                        .child(broadcast::label(link.name.clone(), cx)),
                                )
                                .child(
                                    div()
                                        .text_size(px(11. * scale))
                                        .line_height(px(16. * scale))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(self.dim())
                                        .truncate()
                                        .child(if link.status == "Status check unavailable" {
                                            "Status unknown"
                                        } else if link.status == "Reachable" {
                                            links::option(access(link)).0
                                        } else {
                                            "Not answering"
                                        }),
                                ),
                        )
                        .child(meter(link, self.fg().opacity(0.7), scale)),
                );
        }
        graph
    }

    pub(super) fn link_summary(
        &self,
        link: &api::EnvironmentLink,
        name: &str,
        cx: &Context<Self>,
    ) -> Div {
        let id = link.id;
        div().child(
            self.settings_click(format!("link-summary-{id}"), cx, move |this, _, _| {
                this.preferences
                    .environment
                    .map
                    .choose(Node::Peer(id, true))
            })
            .w_full()
            .h(px(44.))
            .gap(px(10.))
            .text_size(px(12.))
            .child(meter(link, self.fg().opacity(0.8), 1.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(broadcast::label(name.to_owned(), cx)),
            )
            .child(div().flex_1().child(links::option(access(link)).0))
            .child(
                div()
                    .text_size(px(10.))
                    .w(px(110.))
                    .text_color(self.dim())
                    .truncate()
                    .child(broadcast::label(link.address.clone(), cx)),
            )
            .child(self.peer_dot(link))
            .child(
                div()
                    .text_color(self.dim())
                    .font_weight(FontWeight::NORMAL)
                    .child(if link.status == "Status check unavailable" {
                        "Status unknown".to_string()
                    } else if link.status == "Reachable" {
                        format!("Expires {}", date(link.reached + 30 * 86400))
                    } else {
                        "Not answering".into()
                    }),
            ),
        )
    }

    pub(super) fn peer_info(
        &self,
        link: &api::EnvironmentLink,
        edge: bool,
        cx: &Context<Self>,
    ) -> Div {
        let (level, _, detail) = links::option(access(link));
        let field = |name| {
            small()
                .line_height(px(16.))
                .text_color(self.dim())
                .w(px(90.))
                .flex_none()
                .child(name)
        };
        let entry = |name, text: String| {
            row()
                .text_size(px(12.))
                .line_height(px(16.))
                .child(field(name))
                .child(text)
        };
        let destination = self
            .machines(cx)
            .into_iter()
            .find(|m| m.environment == Some(link.id));
        let label = broadcast::label(
            destination
                .as_ref()
                .map_or_else(|| link.name.clone(), |m| m.name.clone()),
            cx,
        );
        let from = self.map_owner(cx).unwrap_or(self);
        let source = Node::Machine(from.client.endpoint.clone());
        let target = destination.map_or(Node::Peer(link.id, false), |m| Node::Machine(m.endpoint));
        let url = link.address.clone();
        let mut info = col()
            .flex_none()
            .pt(px(12.))
            .pb(px(20.))
            .px(px(16.))
            .gap(px(6.));
        if !edge {
            info = info.child(
                row()
                    .gap(px(8.))
                    .font_weight(weight())
                    .child(label.clone())
                    .child(
                        small()
                            .text_color(self.dim())
                            .font_weight(FontWeight::NORMAL)
                            .child("Known only through a link"),
                    )
                    .child(spacer())
                    .child(
                        self.settings_button("peer-add", cx, move |this, w, cx| {
                            this.add_environment(Some(&Endpoint::Direct(url.clone())), w, cx)
                        })
                        .gap(px(4.))
                        .h(px(24.))
                        .text_size(px(12.))
                        .child(icon("plus").size(px(12.)))
                        .child("Add environment"),
                    ),
            );
        }
        info.child(
            row()
                .gap(px(8.))
                .font_weight(weight())
                .child(
                    self.settings_click("show-link-source", cx, move |this, _, _| {
                        this.preferences.environment.map.choose(source.clone())
                    })
                    .child(broadcast::label(from.desktop_host_name(cx), cx)),
                )
                .child(icon("arrow-right").size(px(14.)))
                .child(
                    self.settings_click("show-link-target", cx, move |this, _, _| {
                        this.preferences.environment.map.choose(target.clone())
                    })
                    .child(label),
                )
                .child(spacer())
                .child(self.peer_forget(link.id, cx)),
        )
        .child(
            row().items_start().child(field("Access")).child(
                col()
                    .child(
                        row()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .child(meter(link, self.fg().opacity(0.8), 1.))
                            .child(level),
                    )
                    .child(small().text_color(self.dim()).child(detail)),
            ),
        )
        .child(
            row().items_start().child(field("Status")).child(
                row()
                    .gap(px(6.))
                    .child(self.peer_dot(link))
                    .child(small().child(broadcast::label(link.status.clone(), cx))),
            ),
        )
        .child(entry("Expires", date(link.reached + 30 * 86400)))
        .child(
            row().child(field("Addresses")).child(
                small()
                    .text_size(px(11.))
                    .font_family(if cfg!(target_os = "macos") {
                        "Menlo"
                    } else {
                        "Liberation Mono"
                    })
                    .truncate()
                    .child(broadcast::label(link.address.clone(), cx)),
            ),
        )
        .child(entry("Linked", date(link.linked)))
        .child(entry("Last reached", date(link.reached)))
    }
}
