use super::*;
use kit::component::tooltip::Tooltip;

#[path = "about/licenses.rs"]
mod licenses;

const VERSION: &str = env!("CARGO_PKG_VERSION");

impl Workspace {
    fn about_action(&self, cx: &App) -> FocusHandle {
        self.preferences
            .discovery
            .control(&"about-action".into(), cx)
    }

    // A popover has one action after its trigger. The deferred content lives
    // outside the normal Tab order, so return through the trigger on exit.
    pub(in crate::ui::settings) fn about_popup_key(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(picker) = &self.preferences.picker else {
            return false;
        };
        if picker.key != "build-info" {
            return false;
        }
        let trigger = self.preferences.discovery.control(&picker.key.into(), cx);
        let action = self.about_action(cx);
        match key {
            "escape" => {
                self.preferences.picker = None;
                trigger.focus(window, cx);
            }
            "tab" if shift && action.is_focused(window) => trigger.focus(window, cx),
            "tab" if !shift && trigger.is_focused(window) => action.focus(window, cx),
            "tab" => {
                self.preferences.picker = None;
                trigger.focus(window, cx);
                if shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn about_action_button(&self, button: Stateful<Div>, cx: &App) -> Stateful<Div> {
        let action = self.about_action(cx);
        button
            .track_focus(&action)
            .tab_stop(false)
            .when(self.preferences.nav_focus.as_ref() == Some(&action), |s| {
                s.shadow(self.inset_focus_ring(2.))
            })
            .when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.)))
    }

    fn about_popover(
        &self,
        key: &'static str,
        button: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
        content: impl FnOnce() -> Div,
        cx: &Context<Self>,
    ) -> Div {
        let open = self
            .preferences
            .picker
            .as_ref()
            .is_some_and(|picker| picker.key == key);
        let height = px(if self.preferences.phone { 32. } else { 28. });
        let trigger = self
            .settings_button(key, cx, move |this, window, cx| {
                this.preferences.picker = (!open).then_some(Picker {
                    key,
                    options: Vec::new(),
                    index: 0,
                    typing: None,
                });
                if !open {
                    this.about_action(cx).focus(window, cx);
                }
            })
            .tab_index(0)
            .h(height)
            .when(self.preferences.phone, |s| s.text_size(px(16.)));
        let mut control = div().relative().flex_none().child(button(trigger));
        if open {
            let popup = col()
                .id(format!("about-popup-{key}"))
                .min_w(px(204.))
                .items_center()
                .gap(px(12.))
                .p(px(16.))
                .bg(self.settings_menu_glass(self.surface()))
                .text_color(self.fg())
                .border_1()
                .border_color(self.scheme_color(
                    "edge",
                    rgb(if self.state.options.light {
                        0xe4e4e7
                    } else {
                        0x292929
                    }),
                ))
                .rounded(px(8.))
                .shadow_lg()
                .occlude()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.preferences.picker = None;
                    cx.notify();
                }))
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(content());
            control = control.child(
                deferred(
                    div().absolute().right_0().top_0().child(
                        anchored()
                            // Attach to the full trigger height. A short window
                            // should put the sheet above the button, never over it.
                            .position_mode(AnchoredPositionMode::Local)
                            .attach(
                                Bounds::new(Point::default(), size(px(0.), height)),
                                Anchor::BottomRight,
                            )
                            .anchor(Anchor::TopRight)
                            .offset(point(px(0.), px(4.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(popup),
                    ),
                )
                .priority(4),
            );
        }
        control
    }

    pub(super) fn about_preferences(&self, cx: &Context<Self>) -> Vec<Div> {
        let version = self
            .settings_click("copy-version", cx, |this, w, cx| {
                this.act(Act::Copy(VERSION.into()), w, cx)
            })
            .tab_index(0)
            .focus_visible(|s| s.border_1().border_color(self.settings_accent()))
            .h(px(18.))
            .px(px(2.))
            .font_family("monospace")
            .font_weight(FontWeight::NORMAL)
            .text_size(px(11.))
            .text_color(self.dim())
            .tooltip(|w, cx| Tooltip::new("Copy version").build(w, cx))
            .child(VERSION);
        let build = self.about_popover(
            "build-info",
            |button| button.min_w(px(90.)).child("Build info"),
            || {
                let detail = format!(
                    "G3 Code {VERSION}\n{} · {}",
                    std::env::consts::OS,
                    std::env::consts::ARCH
                );
                col()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .font_weight(weight())
                            .child(format!("G3 Code {VERSION}")),
                    )
                    .child(small().text_color(self.dim()).child(format!(
                        "{} · {}",
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    )))
                    .child(
                        self.settings_button("copy-build", cx, move |this, w, cx| {
                            this.act(Act::Copy(detail.clone()), w, cx)
                        })
                        .map(|s| self.about_action_button(s, cx))
                        .child("Copy build info"),
                    )
            },
            cx,
        );
        use crate::updater::State;
        let updates = cx.global::<Updates>();
        let action = match &updates.state {
            State::Available(_) | State::DownloadFailed { .. }
                if crate::updater::install_path().is_none() =>
            {
                "Open download"
            }
            State::Available(_) | State::DownloadFailed { .. } => "Download",
            State::Ready(_) | State::InstallFailed { .. } => "Install",
            State::Checking => "Checking…",
            State::Downloading { .. } => "Downloading…",
            State::Verifying(_) => "Verifying…",
            State::UpToDate => "Up to date",
            State::Idle | State::Error(_) => "Check for updates",
        };
        let disabled = matches!(
            updates.state,
            State::Checking | State::Downloading { .. } | State::Verifying(_)
        ) || updates.show_check_icon(cx.reduce_motion());
        let tooltip = updates.settings_tooltip();
        let button = self
            .settings_button("update-action", cx, |this, w, cx| {
                this.apply_app_update(w, cx)
            })
            .tab_index(0)
            .when(disabled, |s| s.opacity(0.55).cursor_default())
            .tooltip(move |w, cx| Tooltip::new(tooltip.clone()).build(w, cx))
            .child(action);
        let app = vec![
            self.settings_row_with_reset(
                "Version",
                "Current version of the application.",
                build,
                Some(version),
            ),
            self.settings_row("Updates", updates.state.status(), button),
            self.cli_command_row(cx),
            self.settings_row(
                "Welcome page",
                "See your agents and import projects.",
                self.settings_button("welcome", cx, |this, w, cx| this.act(Act::Welcome, w, cx))
                    .tab_index(0)
                    .when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.)))
                    .child("Open"),
            ),
        ];
        let legal = vec![
            self.settings_row(
                "Open source licenses",
                "Notices for direct dependencies and bundled assets used by G3 Code.",
                self.settings_button("licenses", cx, |this, w, cx| {
                    this.act(Act::Settings("Open source licenses"), w, cx);
                    this.preferences.discovery.control(&"close-settings".into(), cx).focus(w, cx);
                })
                .tab_index(0)
                .when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.)))
                .child("View licenses"),
            ),
        ];
        vec![self.section("App", app), self.section("Legal", legal)]
    }
}
