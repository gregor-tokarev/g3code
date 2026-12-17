//! Manage only a user-selected alias for this desktop's CLI. The original
//! desktop and any existing command links can stay installed alongside it.
use super::*;
use anyhow::{Context as _, Result, bail, ensure};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct CommandState {
    busy: bool,
    status: Option<Status>,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Refresh,
    Install,
    Remove,
    AddToPath,
    WelcomeSetup,
}

struct Status {
    installed: Option<PathBuf>,
    conflict: Option<PathBuf>,
    on_path: bool,
    startup: Option<Startup>,
}

struct Startup {
    file: PathBuf,
    line: String,
    added: bool,
}

impl Startup {
    fn display_file(&self) -> PathBuf {
        env::home_dir()
            .and_then(|home| self.file.strip_prefix(home).ok())
            .map(|suffix| Path::new("~").join(suffix))
            .unwrap_or_else(|| self.file.clone())
    }

    fn for_link(home: &Path, link: &Path) -> Option<Self> {
        // Only fixed, home-relative directory names enter shell source.
        let directory = if link == home.join(".local/bin/g3") {
            "$HOME/.local/bin"
        } else if link == home.join("bin/g3") {
            "$HOME/bin"
        } else {
            return None;
        };
        let config = |var, fallback| {
            let root = env::var_os(var)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or(fallback);
            root.is_absolute().then_some(root)
        };
        let shell = PathBuf::from(env::var_os("SHELL")?);
        let file = match shell.file_name()?.to_str()? {
            "zsh" => config("ZDOTDIR", home.to_owned())?.join(".zshrc"),
            "bash" if !cfg!(target_os = "macos") => home.join(".bashrc"),
            "fish" => config("XDG_CONFIG_HOME", home.join(".config"))?.join("fish/config.fish"),
            _ => return None,
        };
        let line = if file.ends_with("config.fish") {
            format!("fish_add_path --append --path {directory}")
        } else {
            format!(r#"export PATH="$PATH:{directory}""#)
        };
        let mut setup = Self {
            file,
            line,
            added: false,
        };
        match setup.open(false) {
            Ok(mut file) => setup.added = setup.present(&mut file).ok()?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return None,
        }
        Some(setup)
    }

    fn open(&self, write: bool) -> std::io::Result<File> {
        OpenOptions::new()
            .read(true)
            .append(write)
            .create(write)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.file)
    }

    fn present(&self, file: &mut File) -> Result<bool> {
        ensure!(
            file.metadata()?.is_file(),
            "Expected a shell configuration file"
        );
        let mut content = String::new();
        file.take(4 * 1024 * 1024 + 1)
            .read_to_string(&mut content)?;
        ensure!(
            content.len() <= 4 * 1024 * 1024,
            "Shell configuration is too large"
        );
        Ok(content.lines().any(|line| line.trim() == self.line))
    }

    fn append(&self) -> Result<()> {
        fs::create_dir_all(self.file.parent().context("Missing configuration folder")?)?;
        let mut file = self.open(true)?;
        file.try_lock()?;
        if !self.present(&mut file)? {
            file.write_all(format!("\n# Added by G3 Code\n{}\n", self.line).as_bytes())?;
        }
        Ok(())
    }
}

fn manage(action: Action, welcome: bool) -> Result<Status> {
    let home = env::home_dir()
        .filter(|p| p.is_absolute())
        .context("Home directory unavailable")?;
    let executable = env::current_exe()?;
    let mut locations = [home.join(".local/bin"), home.join("bin")];
    let path = env::var_os("PATH").unwrap_or_default();
    let dirs = env::split_paths(&path)
        .filter(|p| p.is_absolute())
        .collect::<Vec<_>>();
    locations.sort_by_key(|p| dirs.iter().position(|dir| dir == p).unwrap_or(usize::MAX));
    let ours = |p: &Path| fs::read_link(p).is_ok_and(|target| target == executable);
    let installed = locations.iter().map(|p| p.join("g3")).find(|p| ours(p));
    let first = dirs.iter().map(|p| p.join("g3")).find(|p| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    });
    let conflict = first.filter(|p| !ours(p));
    let on_path = installed
        .as_ref()
        .is_some_and(|p| dirs.iter().any(|d| p.parent() == Some(d)));
    // Preview the same destination the welcome button can create. Do not
    // create a link, a directory or a startup file while rendering setup.
    let candidate = installed.clone().or_else(|| {
        if !welcome {
            return None;
        }
        locations.iter().map(|dir| dir.join("g3")).find(|link| {
            fs::symlink_metadata(link)
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        })
    });
    let startup = candidate
        .as_deref()
        .filter(|link| conflict.is_none() && !dirs.iter().any(|dir| link.parent() == Some(dir)))
        .and_then(|link| Startup::for_link(&home, link));
    match action {
        Action::Refresh => {
            return Ok(Status {
                installed,
                conflict,
                on_path,
                startup,
            });
        }
        Action::Install => {
            ensure!(
                conflict.is_none(),
                "A different g3 command is already on PATH."
            );
            if installed.is_none() {
                // symlink fails without replacing an existing file, even a broken link.
                if !locations.iter().any(|dir| {
                    fs::create_dir_all(dir)
                        .and_then(|_| symlink(&executable, dir.join("g3")))
                        .is_ok()
                }) {
                    bail!(
                        "Cannot install g3 in ~/.local/bin or ~/bin. Check for existing files and folder permissions."
                    );
                }
            }
        }
        Action::Remove => {
            if let Some(link) = installed.filter(|p| ours(p)) {
                fs::remove_file(link)?;
            }
        }
        Action::AddToPath | Action::WelcomeSetup => {
            let setup = startup.context("Check the installed command and your shell settings.")?;
            if installed.is_some() {
                setup.append()?;
            } else {
                ensure!(
                    action == Action::WelcomeSetup,
                    "Install the command before adding it to PATH."
                );
                let link = candidate.context("No free location for the g3 command.")?;
                fs::create_dir_all(link.parent().context("Missing command folder")?)?;
                symlink(&executable, &link).context("Cannot install g3 without replacing an existing file. Check the folder permissions.")?;
                if let Err(error) = setup.append() {
                    // Keep an existing command intact if the shell edit fails.
                    if ours(&link) {
                        fs::remove_file(link)?;
                    }
                    return Err(error.context(
                        "Could not add g3 to PATH. Check shell configuration permissions.",
                    ));
                }
            }
        }
    }
    manage(Action::Refresh, welcome)
}

impl Workspace {
    pub(in crate::ui) fn refresh_cli_command(&mut self, cx: &mut Context<Self>) {
        self.manage_cli_command(Action::Refresh, cx);
    }

    fn manage_cli_command(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.preferences.cli_command.busy {
            return;
        }
        self.preferences.cli_command.busy = true;
        let welcome = self.welcome && self.settings.is_none();
        cx.spawn(async move |weak, cx| {
            let (status, error) = cx
                .background_executor()
                .spawn(async move {
                    match manage(action, welcome) {
                        Ok(status) => (Some(status), None),
                        Err(error) => (
                            manage(Action::Refresh, welcome).ok(),
                            Some(error.to_string()),
                        ),
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.preferences.cli_command = CommandState {
                    busy: false,
                    status,
                    error,
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn welcome_cli_row(&self, narrow: bool, cx: &Context<Self>) -> Option<Div> {
        let command = &self.preferences.cli_command;
        let status = command.status.as_ref();
        let setup = status.and_then(|s| s.startup.as_ref());
        // Remove in About intentionally leaves the user's PATH entry intact.
        if setup.is_some_and(|s| s.added) && status.is_some_and(|s| s.installed.is_none()) {
            return None;
        }
        let description = if let Some(error) = &command.error {
            error.clone()
        } else {
            let setup = setup?;
            let file = setup.display_file();
            if setup.added {
                format!(
                    "Added to {}. Open a new terminal to use g3.",
                    file.display()
                )
            } else {
                format!(
                    "Use g3 from any terminal. Adds one line to {}.",
                    file.display()
                )
            }
        };
        // Wrap at word boundaries so a short shell path stays together.
        let detail = row()
            .id("welcome-cli-detail")
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .gap_x(px(4.))
            .line_height(px(20.))
            .children(description.split(' ').map(|word| {
                div()
                    .max_w_full()
                    .flex_none()
                    .when(matches!(word, "g3" | "g3."), |s| {
                        s.font_family(typography::MONO)
                    })
                    .child(word.to_owned())
            }))
            .aria_label(description);
        let busy = command.busy;
        Some(
            row()
                .flex_none()
                .min_h(px(40.))
                .gap(px(12.))
                .text_color(self.dim())
                .child(
                    row()
                        .size(px(20.))
                        .justify_center()
                        .flex_none()
                        .child(icon("terminal").text_color(self.dim())),
                )
                .child(detail)
                .when(setup.is_some_and(|s| !s.added), |s| {
                    s.child(
                        self.first_use_button(
                            "setup-cli",
                            "Add to PATH",
                            false,
                            cx,
                            move |this, window, cx| {
                                if busy {
                                    return;
                                }
                                if window.last_input_was_keyboard() {
                                    this.focus_welcome_setup(window, cx);
                                }
                                this.manage_cli_command(Action::WelcomeSetup, cx);
                            },
                        )
                        .aria_label("Add the G3 Code g3 command to PATH")
                        .text_color(self.fg())
                        .when(narrow, |s| s.h(px(28.)).text_size(px(14.)))
                        .when(busy, |s| s.opacity(0.6).cursor_default()),
                    )
                }),
        )
    }

    pub(super) fn cli_command_row(&self, cx: &Context<Self>) -> Div {
        let command = &self.preferences.cli_command;
        let status = command.status.as_ref();
        let installed = status.and_then(|s| s.installed.as_deref());
        let conflict = status.and_then(|s| s.conflict.as_deref());
        let setup = status.and_then(|s| s.startup.as_ref());
        let description = if let Some(error) = &command.error {
            error.clone()
        } else if let Some(other) = conflict {
            format!(
                "Another g3 at {} runs first in a new terminal. This build leaves it in place.",
                other.display()
            )
        } else if let Some(link) = installed {
            let template = if status.is_some_and(|s| s.on_path) {
                "Installed at {path}. Open a new terminal to use it."
            } else if setup.is_some_and(|s| s.added) {
                "Installed at {path} and added to PATH in {file}. Open a new terminal to use it."
            } else if setup.is_some() {
                "Installed at {path}, which is not on your PATH yet."
            } else {
                "Installed at {path}, which is not on your PATH yet. Add its folder to your PATH to run `g3`."
            };
            let mut text = self
                .localized(template)
                .replace("{path}", &link.to_string_lossy());
            if let Some(s) = setup {
                text = text.replace("{file}", &s.display_file().to_string_lossy());
            }
            text
        } else {
            "Run this app’s CLI as `g3` from any terminal.".into()
        };
        let button = |name: &'static str, action, disabled: bool| {
            let hover = self.over();
            // Install and Remove are one tab stop. Keep it mounted across the
            // asynchronous operation so the next Tab reaches the mobile apps.
            let id = if disabled {
                "cli-disabled"
            } else if action == Action::AddToPath {
                "cli-Add to PATH"
            } else {
                "cli-command"
            };
            let disabled = disabled || command.busy;
            self.flat_settings_button(id, cx, move |this, window, cx| {
                if !disabled {
                    if action == Action::AddToPath && window.last_input_was_keyboard() {
                        this.preferences
                            .discovery
                            .control(&"cli-command".into(), cx)
                            .focus(window, cx);
                    }
                    this.manage_cli_command(action, cx);
                }
            })
            .when(!disabled, |s| {
                s.hover(move |s| s.bg(hover))
                    .tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            })
            .when(disabled, |s| s.opacity(0.6).cursor_default())
            .when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.)))
            .child(self.tr(name))
        };
        let buttons = row()
            .gap(px(8.))
            .flex_none()
            .when(
                installed.is_some() && setup.is_some_and(|s| !s.added),
                |s| s.child(button("Add to PATH", Action::AddToPath, false)),
            )
            .child(if installed.is_some() {
                button("Remove", Action::Remove, false)
            } else {
                button(
                    "Install",
                    Action::Install,
                    conflict.is_some() || status.is_none(),
                )
            });
        self.settings_row("g3 command", description, buttons)
    }
}
