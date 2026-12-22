//! The native Mac menu and the in-window desktop bar share the same commands.
use super::*;
use kit::base::input::{Copy, Cut, Delete, Paste, Redo, SelectAll, Undo};
use kit::{Menu as AppMenu, MenuItem as Item};

#[derive(Clone, Copy, Debug, PartialEq, kit::Action)]
#[action(namespace = g3, no_json)]
enum Command {
    About,
    Settings,
    Updates,
    Quit,
    #[cfg(target_os = "macos")]
    CloseWindow,
    PasteText,
    Scale(i8),
    #[cfg(not(target_os = "macos"))]
    FullScreen,
    Minimize,
    Zoom,
    #[cfg(target_os = "macos")]
    Hide,
    #[cfg(target_os = "macos")]
    HideOthers,
    #[cfg(target_os = "macos")]
    ShowAll,
}

pub(super) fn height() -> Pixels {
    if cfg!(target_os = "macos") {
        raw_px(0.)
    } else {
        px(30.)
    }
}

pub(super) fn init(cx: &mut App) {
    use Command::*;
    let updates = || Item::action("Check for Updates…", Updates);
    let settings = || Item::action("Settings…", Settings);

    // Configurable shortcuts (including settings and scale) stay with
    // Workspace::key so unassigning one doesn't leave a second binding.
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-shift-v", PasteText, Some("Input")),
    ]);
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([
        KeyBinding::new("f11", FullScreen, None),
        KeyBinding::new("ctrl-shift-v", PasteText, Some("Input")),
    ]);

    cx.set_menus([
        #[cfg(target_os = "macos")]
        AppMenu::new("G3 Code").items([
            Item::action("About G3 Code", About),
            updates(),
            Item::separator(),
            settings(),
            Item::separator(),
            Item::os_submenu("Services", SystemMenuType::Services),
            Item::separator(),
            Item::action("Hide G3 Code", Hide),
            Item::action("Hide Others", HideOthers),
            Item::action("Show All", ShowAll),
            Item::separator(),
            Item::action("Quit G3 Code", Quit),
        ]),
        #[cfg(target_os = "macos")]
        AppMenu::new("File").items([Item::action("Close Window", CloseWindow)]),
        #[cfg(not(target_os = "macos"))]
        AppMenu::new("File").items([settings(), Item::separator(), Item::action("Quit", Quit)]),
        AppMenu::new("Edit").items([
            Item::os_action("Undo", Undo, OsAction::Undo),
            Item::os_action("Redo", Redo, OsAction::Redo),
            Item::separator(),
            Item::os_action("Cut", Cut, OsAction::Cut),
            Item::os_action("Copy", Copy, OsAction::Copy),
            Item::os_action("Paste", Paste, OsAction::Paste),
            Item::action("Paste as Text", PasteText),
            Item::action("Delete", Delete),
            Item::separator(),
            Item::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        AppMenu::new("View").items([
            Item::action("Actual Size", Scale(0)),
            Item::action("Zoom In", Scale(1)),
            Item::action("Zoom Out", Scale(-1)),
            // AppKit adds Enter/Exit Full Screen to View automatically.
            #[cfg(not(target_os = "macos"))]
            Item::separator(),
            #[cfg(not(target_os = "macos"))]
            Item::action("Toggle Full Screen", FullScreen),
        ]),
        AppMenu::new("Window").items([
            Item::action("Minimize", Minimize),
            Item::action(
                if cfg!(target_os = "macos") {
                    "Zoom"
                } else {
                    "Maximize / Restore"
                },
                Zoom,
            ),
        ]),
        AppMenu::new("Help").items([
            updates(),
            #[cfg(not(target_os = "macos"))]
            Item::action("About G3 Code", About),
        ]),
    ]);

    #[cfg(not(target_os = "macos"))]
    {
        let menus = cx.get_menus().unwrap_or_default();
        kit::component::GlobalState::global_mut(cx).set_app_menus(menus);
    }
}

pub(super) fn focused(window: &Window) -> bool {
    !cfg!(target_os = "macos")
        && window
            .context_stack()
            .iter()
            .any(|c| c.contains("AppMenuBar"))
}

// The native menu remains accessible even with the only window minimized.
// Resolve the current environment at dispatch time, after GPUI releases the window.
pub(super) fn bind_window(handle: AnyWindowHandle, cx: &mut App) {
    cx.on_action(move |&command: &Command, cx| {
        cx.defer(move |cx| {
            let (handle, view) = cx
                .active_window()
                .and_then(|active| {
                    settings::Desktop::thread_window(active, cx).map(|view| (active, view))
                })
                .unwrap_or_else(|| (handle, settings::Desktop::foreground(cx)));
            let _ = handle.update(cx, |_, window, cx| {
                if !window.is_window_active()
                    && matches!(
                        command,
                        Command::Settings | Command::About | Command::Updates | Command::Quit
                    )
                {
                    window.activate_window();
                }
                view.update(cx, |view, cx| {
                    view.app_menu_command(command, window, cx);
                });
            });
        });
    });
}

impl Workspace {
    fn app_menu_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        use Command::*;
        match command {
            Settings | About | Updates if self.client.chooser => {
                drop(window.prompt(
                    PromptLevel::Info,
                    "Connect to an environment to open Settings.",
                    None,
                    &["OK"],
                    cx,
                ));
            }
            Settings => self.act(Act::Settings("General"), window, cx),
            About | Updates => {
                self.act(Act::Settings("About"), window, cx);
                if command == Updates {
                    self.check_updates(cx);
                }
            }
            Quit => self.act(Act::Quit, window, cx),
            #[cfg(target_os = "macos")]
            CloseWindow => {
                if self.can_close(window, cx) {
                    window.remove_window();
                }
            }
            Scale(delta) => self.adjust_ui_scale(delta, window, cx),
            #[cfg(not(target_os = "macos"))]
            FullScreen => window.toggle_fullscreen(),
            Minimize => window.minimize_window(),
            Zoom => window.zoom_window(),
            #[cfg(target_os = "macos")]
            Hide => cx.hide(),
            #[cfg(target_os = "macos")]
            HideOthers => cx.hide_other_apps(),
            #[cfg(target_os = "macos")]
            ShowAll => cx.unhide_other_apps(),
            PasteText => {
                // Bypass the composers' attachment and rich-link paste handlers.
                let input = match self.panel {
                    Some(Panel::Side(id)) if self.side_input_focused(window, cx) => {
                        self.reply_context(id).map(|(_, _, input)| input)
                    }
                    _ => Some(self.queue_input()),
                };
                if let Some(input) =
                    input.filter(|i| i.read(cx).focus_handle(cx).is_focused(window))
                {
                    if input.read(cx).is_editable()
                        && let Some(text) = cx
                            .read_from_clipboard()
                            .and_then(|i| i.text())
                            .filter(|s| !s.is_empty())
                    {
                        let text = composer::thread::unbound(&text);
                        input.update(cx, |state, cx| state.replace(text.as_ref(), window, cx));
                    }
                } else {
                    window.dispatch_action(Box::new(Paste), cx);
                }
            }
        }
    }
}
