use super::*;
use kit::component::tooltip::Tooltip;
use std::sync::{Arc, LazyLock};

const OFFER: &str = "source.offer-github";
const DETAILS: &str = "hosting.github";

// Static copies of GitIcon and JujutsuIcon from the upstream Icons.tsx.
static MARKS: LazyLock<[Arc<Image>; 2]> = LazyLock::new(|| {
    let svg = |data: &[u8]| Arc::new(Image::from_bytes(ImageFormat::Svg, data.to_vec()));
    [
        svg(include_bytes!("hosting/git.svg")),
        svg(include_bytes!("hosting/jujutsu.svg")),
    ]
});

#[derive(Default)]
pub(super) struct Discovery {
    pending: Option<u64>,
    checked: bool,
    error: Option<String>,
    git_version: Option<String>,
    github_version: Option<String>,
    login: Option<String>,
    revealed: bool,
}

impl Discovery {
    fn legacy_github(&self) -> bool {
        self.github_version
            .as_deref()
            .is_some_and(legacy_github_version)
    }

    pub(super) fn receive(&mut self, serial: u64, event: &api::Event) -> bool {
        if self.pending != Some(serial) {
            return false;
        }
        self.pending = None;
        self.checked = true;
        self.revealed = false;
        match event {
            api::Event::SourceTools {
                git_version,
                github_version,
                github,
            } => {
                self.git_version = git_version.clone();
                self.github_version = github_version.clone();
                self.login = github.clone();
            }
            api::Event::Error(message) => self.error = Some(message.clone()),
            _ => self.error = Some("Could not scan the server environment.".into()),
        }
        true
    }
}

impl Workspace {
    pub(in crate::ui) fn offer_github(&self) -> bool {
        self.pref_on(OFFER, true)
    }

    fn discover_sources(&mut self) {
        let tools = &mut self.preferences.hosting;
        if tools.pending.is_some() {
            return;
        }
        tools.error = None;
        match self.client.send(Request::SourceTools) {
            Ok(serial) => tools.pending = Some(serial),
            Err(error) => {
                tools.checked = true;
                tools.error = Some(error.to_string());
            }
        }
    }

    fn tool_row(
        &self,
        label: &'static str,
        detail: impl IntoElement,
        control: impl IntoElement,
    ) -> Div {
        let state = &self.preferences.hosting;
        let checked = state.checked;
        let (version, mark, status) = match label {
            "Git" => (
                &state.git_version,
                img(MARKS[0].clone()).size(px(18.)).into_any_element(),
                if state.git_version.is_some() {
                    rgb(0x16b69e)
                } else if !checked {
                    self.dim()
                } else {
                    rgb(0xe8ae46)
                },
            ),
            "Jujutsu" => (
                &None,
                img(MARKS[1].clone()).size(px(18.)).into_any_element(),
                self.dim().opacity(0.35),
            ),
            _ => (
                &state.github_version,
                icon("github").size(px(18.)).into_any_element(),
                if state.login.is_some() {
                    rgb(0x16b69e)
                } else {
                    self.dim().opacity(0.35)
                },
            ),
        };
        let title = row()
            .min_h(px(20.))
            .min_w_0()
            .gap(px(8.))
            .flex_wrap()
            .font_weight(weight())
            .child(
                row()
                    .relative()
                    .size(px(20.))
                    .justify_center()
                    .child(mark)
                    .child(
                        div()
                            .absolute()
                            .top(px(-4.))
                            .left(px(-4.))
                            .size(px(12.))
                            .rounded_full()
                            .border_2()
                            .border_color(self.bg())
                            .bg(status),
                    ),
            )
            .child(label)
            .when_some(version.clone(), |r, version| {
                r.child(
                    small()
                        .text_color(self.dim())
                        .font_family(self.code_font().to_owned())
                        .font_weight(FontWeight::NORMAL)
                        .child(version),
                )
            })
            .when(label == "Jujutsu", |r| {
                r.child(
                    small()
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .px(px(4.))
                        .rounded(px(4.))
                        .bg(rgba(0xd99d152c))
                        .text_color(rgb(0xe8ae46))
                        .child("Coming Soon"),
                )
            })
            .when(
                label == "GitHub" && checked && state.login.is_none() && !state.legacy_github(),
                |r| {
                    r.child(
                        small()
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .px(px(4.))
                            .rounded(px(4.))
                            .bg(self.over())
                            .text_color(self.dim())
                            .child("Not configured"),
                    )
                },
            );
        let body = row()
            .flex_none()
            .w_full()
            .px(px(16.))
            .py(px(12.))
            .gap(px(12.))
            .when(label == "Jujutsu", |r| r.opacity(0.8))
            .child(
                col().min_w_0().flex_1().gap(px(4.)).child(title).child(
                    small()
                        .line_height(px(18.))
                        .text_color(self.dim().opacity(0.8))
                        .child(detail),
                ),
            )
            .child(control);
        self.settings_destination(body, label)
    }

    fn version_control(&self, cx: &Context<Self>) -> Div {
        let state = &self.preferences.hosting;
        let pending = state.pending.is_some();
        let refresh = self
            .settings_click("refresh-hosting", cx, |this, _, _| this.discover_sources())
            .aria_label("Rescan server environment")
            .size(px(24.))
            .text_color(self.dim())
            .when(pending, |r| r.opacity(0.5))
            .child(icon("refresh-cw").size(px(14.)))
            .tooltip(|w, cx| Tooltip::new("Rescan Git and hosting integrations").build(w, cx));
        let available = state.git_version.is_some();
        let detail = if !state.checked {
            "Checking…"
        } else if available {
            "Available"
        } else {
            "Git is unavailable on this server."
        };
        let mut rows = Vec::new();
        if let Some(error) = &state.error {
            rows.push(self.settings_row(
                "Could not scan the server environment",
                error.clone(),
                div(),
            ));
        } else {
            rows.push(self.tool_row("Git", detail, self.toggle_track(available).opacity(0.64)));
            rows.push(self.tool_row("Jujutsu", "Support for Jujutsu is coming soon.", div()));
        }
        col()
            .flex_none()
            .w_full()
            .gap(px(10.))
            .child(
                self.settings_heading("Version Control")
                    .child(spacer())
                    .child(refresh),
            )
            .child(self.group(rows))
    }

    // Generic Git remotes use the server's Git configuration. These hosts
    // have no native account driver here, so never prompt for a token.
    fn git_remote(&self, label: &'static str, cx: &Context<Self>) -> Div {
        use g3_server::transport::pairing::Scope;

        let can_clone = self.preferences.hosting.git_version.is_some()
            && !self.disconnected
            && self.state.client_scopes.as_ref().is_none_or(|scopes| {
                [Scope::Read, Scope::Operate, Scope::Write, Scope::Git]
                    .iter()
                    .all(|scope| scopes.contains(scope))
            });
        let control = div().when(can_clone, |s| {
            s.child(
                self.settings_click(label, cx, |this, window, cx| {
                    this.dismiss_settings(window, cx);
                    this.show_menu(Menu::Field(Field::Clone(false)), window, cx);
                })
                .tab_index(0)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                .px(px(10.))
                .border_1()
                .border_color(self.edge())
                .child("Clone via URL"),
            )
        });
        self.settings_row(
            label,
            "Git uses the server’s SSH or HTTPS credentials. G3 Code can’t save a token for this host.",
            control,
        )
    }

    fn hosting_providers(&self, cx: &Context<Self>) -> Div {
        let state = &self.preferences.hosting;
        let offered = self.offer_github();
        let can_update = !self.disconnected
            && self.state.client_scopes.as_ref().is_none_or(|scopes| {
                scopes.contains(&g3_server::transport::pairing::Scope::Settings)
            });
        let expanded = self.preferences.expanded.contains(DETAILS);
        let detail = if let Some(login) = &state.login {
            let revealed = state.revealed;
            let toggle = self
                .settings_control("github-login", cx, move |this, _, _| {
                    this.preferences.hosting.revealed = !revealed
                })
                .aria_label("Toggle source control account visibility")
                .h(px(18.))
                .child(if revealed {
                    login.clone()
                } else {
                    "••••••••".to_owned()
                })
                .tooltip(move |w, cx| {
                    Tooltip::new(if revealed {
                        "Click to hide account"
                    } else {
                        "Click to reveal account"
                    })
                    .build(w, cx)
                });
            row()
                .gap(px(4.))
                .child("Configured as")
                .child(toggle)
                .into_any_element()
        } else {
            let text = if !state.checked {
                "Checking…"
            } else if state.github_version.is_none() {
                "Install the GitHub CLI on the server to use GitHub."
            } else if state.legacy_github() {
                "Could not verify GitHub. GitHub CLI is too old to report sign-in status. Update gh to 2.81.0 or newer and rescan."
            } else {
                "Sign in with the gh tool on the server host to enable change request features."
            };
            div().child(text).into_any_element()
        };
        let more = self
            .settings_click(DETAILS, cx, move |this, _, _| {
                if !this.preferences.expanded.remove(DETAILS) {
                    this.preferences.expanded.insert(DETAILS);
                }
            })
            .size(px(24.))
            .aria_label("Toggle GitHub details")
            .text_color(self.dim())
            .child(
                icon(if expanded {
                    "chevron-up"
                } else {
                    "chevron-down"
                })
                .size(px(14.)),
            );
        let toggle = self
            .settings_control(OFFER, cx, move |this, w, cx| {
                if can_update {
                    this.apply_setting(OFFER, if offered { "false" } else { "true" }, w, cx)
                }
            })
            .h(px(18.))
            .when(!can_update, |r| r.cursor_not_allowed().opacity(0.5))
            .aria_label("Offer GitHub when adding or publishing a project")
            .child(self.toggle_track(offered))
            .tooltip(|w, cx| {
                Tooltip::new("Offer when adding or publishing a project").build(w, cx)
            });
        let provider = self.tool_row(
            "GitHub",
            detail,
            row().gap(px(8.)).child(more).child(toggle),
        );
        let github = col().child(provider).when(expanded, |s| {
            s.child(
                row()
                    .px(px(16.))
                    .pt(px(4.))
                    .pb(px(16.))
                    .gap(px(12.))
                    .child(self.settings_label(
                        "GitHub CLI",
                        "Use gh auth status on the server to verify your credentials.",
                    ))
                    .child(
                        self.border_button("gh-status", Act::Copy("gh auth status".into()), cx)
                            .child("Copy command"),
                    ),
            )
        });
        self.section(
            "Source control providers",
            vec![
                github,
                self.git_remote("GitCafe credentials", cx),
                self.git_remote("Bitbucket credentials", cx),
            ],
        )
    }

    fn auto_pull_setting(&self, cx: &Context<Self>) -> Div {
        let project = self.preferences.scope;
        let owner = self.state.client_scopes.is_none() && !self.disconnected;
        let key = self.thread_setting_key("auto-pull");
        let enabled = self.thread_preference("auto-pull", "false") == "true";
        let reset = (owner && self.state.options.preferences.contains_key(&key)).then(|| {
            self.settings_click("reset-auto-pull", cx, move |this, _, _| {
                this.request(Request::SetAutoPull(project, None))
            })
            .size(px(18.))
            .aria_label("Reset default automatic pull to default")
            .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
            .tooltip(move |w, cx| {
                Tooltip::new(if project.is_some() {
                    "Use the default automatic pull setting"
                } else {
                    "Reset automatic pull to off"
                })
                .build(w, cx)
            })
        });
        let control = self
            .settings_control("auto-pull", cx, move |this, _, _| {
                if owner {
                    this.request(Request::SetAutoPull(project, Some(!enabled)));
                }
            })
            .h(px(18.))
            .aria_label("Default automatic pull")
            .when(!owner, |r| r.cursor_not_allowed().opacity(0.5))
            .child(self.toggle_track(enabled));
        let info = if !owner {
            "Only the environment owner can change automatic pull."
        } else if project.is_some() {
            "Keeps this project's default branch current when the checkout has no local changes or commits."
        } else {
            "Keeps the default branch current when the checkout has no local changes or commits. Projects can override it."
        };
        let label = "Automatically pull";
        self.settings_destination(
            row()
                .flex_none()
                .w_full()
                .py(px(12.))
                .px(px(16.))
                .justify_between()
                .gap(px(24.))
                .child(
                    self.label_with_reset(label.into(), info, reset)
                        .max_w(px(580.)),
                )
                .child(control),
            label,
        )
    }

    pub(super) fn source_preferences(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        if !self.preferences.hosting.checked {
            self.discover_sources();
        }
        vec![self.scope_row(false,cx),
            self.section("Repositories",vec![
                self.auto_pull_setting(cx),
                self.settings_row("Remove agent credits when merging","Remove recognized agent credit lines from merge and squash messages on hosts that support it, keeping human co-authors. Includes auto-merge. Excludes merge queues, stack merges, and existing commits.", self.toggle_track(false).opacity(0.5).id("remove-credits").cursor_not_allowed().aria_label("Remove agent credits when merging (unavailable)").tooltip(|w,cx|Tooltip::new("Pull request merging is unavailable in this build.").build(w,cx))),
                self.settings_row("Default merge method","Pull requests start with this method. Last selected reuses whatever you chose most recently on this device.",
                    row().w(px(160.)).h(px(28.)).justify_between().px(px(10.)).rounded(px(7.)).border_1().border_color(self.edge()).text_color(self.dim()).child("Unavailable").child(icon("chevron-down").size(px(14.))))
            ]),
            self.version_control(cx),
            self.hosting_providers(cx),
            self.source_writing(window,cx)]
    }
}
