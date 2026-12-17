use super::*;

/// Layout coordinates are relative to the centre of the fitted graph, before pan and zoom.
/// Hit testing, arrow navigation and the highlight overlay use the same node rectangles.
pub(super) struct Spot {
    pub node: Node,
    pub center: Point<f32>,
    pub half: Point<f32>,
}
#[derive(Clone, Copy)]
pub(super) enum Drag {
    Pan,
    Box,
    Link,
}
pub(super) struct Gesture {
    mode: Drag,
    start: Point<f32>,
    end: Point<f32>,
    moved: bool,
}
impl Map {
    pub(super) fn layout(
        &mut self,
        width: f32,
        g: Geometry,
        machines: &[Machine],
        links: &[api::EnvironmentLink],
    ) {
        self.fit = g.fit;
        self.viewport = point(width * 0.5, g.height * 0.5);
        let mut spots = vec![Spot {
            node: Node::Device,
            center: point((g.device - g.width) / 2., 14.),
            half: point(g.device / 2., 22.),
        }];
        for (i, m) in machines.iter().enumerate() {
            spots.push(Spot {
                node: Node::Machine(m.endpoint.clone()),
                center: point(
                    (g.width - g.card) / 2. - g.extra,
                    14. + STEP * (i as f32 - (machines.len() - 1) as f32 / 2.),
                ),
                half: point(g.card / 2., 28.),
            });
        }
        for (i, l) in links.iter().enumerate() {
            spots.push(Spot {
                node: Node::Peer(l.id, false),
                center: point(
                    (g.width - g.target) / 2.,
                    14. + PEER_STEP * (i as f32 - (links.len() - 1) as f32 / 2.),
                ),
                half: point(g.target / 2., 22.),
            });
        }
        if !self
            .spots
            .iter()
            .map(|s| &s.node)
            .eq(spots.iter().map(|s| &s.node))
        {
            self.leave_nodes();
            self.roving = 0;
            self.hovered = None;
            self.drag = None;
            self.offset = Point::default();
            self.scale = None;
            self.ticked
                .retain(|node| spots.iter().any(|s| &s.node == node));
            self.selected = self.selected.take().filter(|node| match node {
                Node::Peer(id, _) => links.iter().any(|l| l.id == *id),
                _ => spots.iter().any(|s| &s.node == node),
            });
        }
        self.spots = spots;
    }

    pub(super) fn tick(&mut self, node: Node) {
        if let Some(i) = self.ticked.iter().position(|n| n == &node) {
            self.ticked.remove(i);
        } else if node != Node::Device {
            self.ticked.push(node);
        }
    }

    pub(super) fn press(&mut self, node: Node, mods: Modifiers) {
        self.keyboard = None;
        self.handle_focused = false;
        self.clicked = self.spots.iter().position(|s| s.node == node);
        if let Some(index) = self.clicked {
            self.roving = index;
        }
        if node != Node::Device
            && !matches!(node, Node::Peer(_, true))
            && (mods.control || mods.platform || mods.shift)
        {
            self.tick(node);
        } else {
            self.choose(node);
        }
    }

    fn frame(&self, spot: &Spot) -> (Point<f32>, Point<f32>) {
        let scale = self.scale.unwrap_or(self.fit);
        (spot.center * scale + self.offset, spot.half * scale)
    }

    pub(super) fn focus_node(&mut self, index: usize, search: bool) {
        let Some(spot) = self.spots.get(index) else {
            return;
        };
        if search {
            self.scale = Some(self.scale.unwrap_or(self.fit).max(0.85));
            self.selected = Some(spot.node.clone());
        }
        self.handle_focused = false;
        self.clicked = None;
        self.keyboard = Some(index);
        self.roving = index;
        let (at, half) = self.frame(spot);
        if search || at.x.abs() + half.x > self.viewport.x || at.y.abs() + half.y > self.viewport.y
        {
            self.offset = spot.center * -self.scale.unwrap_or(self.fit);
        }
    }

    pub(super) fn move_focus(&mut self, key: &str) {
        let current = self
            .keyboard
            .or(self.clicked)
            .or_else(|| {
                self.spots
                    .iter()
                    .position(|s| self.selected.as_ref() == Some(&s.node))
            })
            .unwrap_or(0);
        let Some(origin) = self.spots.get(current) else {
            return;
        };
        let best = self
            .spots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let delta = s.center - origin.center;
                let (along, across) = match key {
                    "left" => (-delta.x, delta.y),
                    "right" => (delta.x, delta.y),
                    "up" => (-delta.y, delta.x),
                    _ => (delta.y, delta.x),
                };
                (along >= 1.).then_some((i, along + across.abs() * 2.))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        self.focus_node(best.map_or(current, |x| x.0), false);
    }

    fn relative(&self, position: Point<Pixels>) -> Point<f32> {
        let delta = position - self.center.get();
        point(unscale_px(delta.x), unscale_px(delta.y))
    }
    pub(super) fn begin(&mut self, mode: Drag, pos: Point<Pixels>) {
        let start = self.relative(pos);
        self.help = false;
        self.leave_nodes();
        self.drag = Some(Gesture {
            mode,
            start,
            end: start,
            moved: false,
        });
    }
    pub(super) fn motion(&mut self, pos: Point<Pixels>) {
        let end = self.relative(pos);
        if let Some(drag) = &mut self.drag {
            let delta = end - drag.end;
            if drag.moved || delta.x.abs() + delta.y.abs() >= 3. {
                if matches!(drag.mode, Drag::Pan) {
                    self.offset += delta;
                }
                drag.end = end;
                drag.moved = true;
            }
        }
    }
    pub(super) fn finish(&mut self, pos: Point<Pixels>) -> Option<Vec<Node>> {
        self.motion(pos);
        let drag = self.drag.take()?;
        if !drag.moved {
            if matches!(drag.mode, Drag::Link) {
                return Some(vec![]);
            }
            self.selected = None;
            return None;
        }
        match drag.mode {
            Drag::Pan => (),
            Drag::Box => {
                let center = (drag.start + drag.end) * 0.5;
                let size = (drag.end - drag.start) * 0.5;
                for spot in self.spots.iter().skip(1) {
                    let (at, half) = self.frame(spot);
                    if (at.x - center.x).abs() < half.x + size.x.abs()
                        && (at.y - center.y).abs() < half.y + size.y.abs()
                        && !self.ticked.contains(&spot.node)
                    {
                        self.ticked.push(spot.node.clone());
                    }
                }
            }
            Drag::Link => {
                for spot in self.spots.iter().skip(1) {
                    let (at, half) = self.frame(spot);
                    if (at.x - drag.end.x).abs() <= half.x && (at.y - drag.end.y).abs() <= half.y {
                        return Some(if self.ticked.contains(&spot.node) {
                            self.ticked.clone()
                        } else {
                            vec![spot.node.clone()]
                        });
                    }
                }
            }
        }
        None
    }

    pub(super) fn overlay(&self, accent: Rgba) -> Div {
        let mut layer = div().absolute().inset_0();
        let scale = self.scale.unwrap_or(self.fit);
        for spot in &self.spots {
            if !self.ticked.contains(&spot.node) {
                continue;
            }
            let (at, half) = self.frame(spot);
            let at = at + self.viewport;
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(at.x - half.x - 3. * scale))
                    .top(px(at.y - half.y - 3. * scale))
                    .w(px(half.x * 2. + 6. * scale))
                    .h(px(half.y * 2. + 6. * scale))
                    .rounded(px(12. * scale))
                    .bg(accent.opacity(0.06))
                    .border(px(2. * scale))
                    .border_color(accent)
                    .child(
                        row()
                            .absolute()
                            .left(px(-8. * scale))
                            .top(px(-8. * scale))
                            .size(px(16. * scale))
                            .rounded_full()
                            .justify_center()
                            .bg(accent)
                            .child(
                                icon("check")
                                    .size(px(10. * scale))
                                    .text_color(rgb(0xffffff)),
                            ),
                    ),
            );
        }
        if let Some(g) = &self.drag
            && g.moved
        {
            let a = g.start + self.viewport;
            let b = g.end + self.viewport;
            match g.mode {
                Drag::Box => {
                    layer = layer.child(
                        div()
                            .absolute()
                            .left(px(a.x.min(b.x)))
                            .top(px(a.y.min(b.y)))
                            .w(px((a.x - b.x).abs()))
                            .h(px((a.y - b.y).abs()))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(accent)
                            .bg(accent.opacity(0.1)),
                    )
                }
                Drag::Link => {
                    layer = layer.child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, w, _| {
                                let mut stroke = PathBuilder::stroke(px(2.));
                                stroke.move_to(bounds.origin + point(px(a.x), px(a.y)));
                                stroke.line_to(bounds.origin + point(px(b.x), px(b.y)));
                                if let Ok(line) = stroke.build() {
                                    w.paint_path(line, accent);
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                }
                Drag::Pan => (),
            }
        }
        layer
    }
}
