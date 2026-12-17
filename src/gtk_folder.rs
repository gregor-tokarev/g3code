//! Electron's Linux folder picker is a GTK3 select-folder dialog. Keep GTK in
//! a short-lived helper so GPUI never needs a second main loop or GTK runtime.
use anyhow::{Result, ensure};
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_ulong, c_void};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null_mut;

pub const ARG: &str = "--select-project-folder";

pub fn select(parent: u32, start: &Path) -> Result<Option<PathBuf>> {
    let dialog = |command: &mut Command| {
        command
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .env_remove("GH_TOKEN")
            .env_remove("GITHUB_TOKEN")
            .env("GDK_BACKEND", "x11")
            .env("GTK_USE_PORTAL", "0")
            .env("GDK_DEBUG", "no-portals")
            .output()
    };
    let output = std::env::current_exe().and_then(|exe| {
        dialog(
            Command::new(exe)
                .arg(ARG)
                .arg(parent.to_string())
                .arg(start),
        )
    });
    if let Ok(output) = output
        && output.status.success()
    {
        // An empty response is cancellation. Never open a second dialog for it.
        return Ok((!output.stdout.is_empty())
            .then(|| String::from_utf8(output.stdout).map(PathBuf::from))
            .transpose()?);
    }
    let mut fallback = Command::new("/usr/bin/zenity");
    fallback.args([
        "--file-selection",
        "--directory",
        "--title=Select Folder",
        "--ok-label=Open",
    ]);
    if start.is_dir() {
        fallback.arg(format!("--filename={}/", start.display()));
    }
    let result = dialog(&mut fallback)?;
    if result.status.code() == Some(1) {
        return Ok(None);
    }
    ensure!(result.status.success(), "Could not open the folder picker");
    let path = String::from_utf8(result.stdout)?;
    Ok(Some(PathBuf::from(path.trim_end_matches('\n'))))
}

pub fn run_dialog() -> Result<()> {
    type Object = *mut c_void;
    type Text = *const c_char;
    const SELECT_FOLDER: c_int = 2;
    const ACCEPT: c_int = -3;
    const CANCEL: c_int = -6;
    let mut args = std::env::args_os().skip(2);
    let parent = args
        .next()
        .unwrap_or_default()
        .to_string_lossy()
        .parse::<u32>()?;
    let start = CString::new(args.next().unwrap_or_default().as_bytes())?;

    // SAFETY: The signatures below match GTK 3's public C ABI. This function
    // runs on the helper's main thread, before any GPUI or Tokio initialization.
    // Objects and filenames are consumed while the shared library is resident.
    unsafe {
        // GTK installs process-wide handlers and may still have workers at shutdown.
        // Keep it loaded until this short-lived helper exits.
        let gtk = std::mem::ManuallyDrop::new(Library::new("libgtk-3.so.0")?);
        macro_rules! api {
            ($name:ident, $signature:ty) => {
                gtk.get::<$signature>(stringify!($name).as_bytes())?
            };
        }
        let init = api!(
            gtk_init_check,
            unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) -> c_int
        );
        ensure!(init(null_mut(), null_mut()) != 0, "GTK display unavailable");
        let display = api!(gdk_display_get_default, unsafe extern "C" fn() -> Object)();
        let x11 = api!(gdk_x11_display_get_type, unsafe extern "C" fn() -> usize)();
        ensure!(
            !display.is_null()
                && api!(
                    g_type_check_instance_is_a,
                    unsafe extern "C" fn(Object, usize) -> c_int
                )(display, x11)
                    != 0,
            "The folder dialog needs an X11 display."
        );
        let create = api!(
            gtk_file_chooser_dialog_new,
            unsafe extern "C" fn(Text, Object, c_int, Text, ...) -> Object
        );
        let window = create(
            c"Select Folder".as_ptr(),
            null_mut(),
            SELECT_FOLDER,
            c"_Cancel".as_ptr(),
            CANCEL,
            c"_Open".as_ptr(),
            ACCEPT,
            std::ptr::null::<c_char>(),
        );
        ensure!(!window.is_null(), "Failed to open GTK folder dialog");
        api!(
            gtk_dialog_set_default_response,
            unsafe extern "C" fn(Object, c_int)
        )(window, ACCEPT);
        api!(
            gtk_file_chooser_set_current_folder,
            unsafe extern "C" fn(Object, Text) -> c_int
        )(window, start.as_ptr());
        let filter = api!(gtk_file_filter_new, unsafe extern "C" fn() -> Object)();
        api!(gtk_file_filter_set_name, unsafe extern "C" fn(Object, Text))(
            filter,
            c"Select Folder".as_ptr(),
        );
        // SELECT_FOLDER alone still lists regular files as disabled rows.
        api!(
            gtk_file_filter_add_mime_type,
            unsafe extern "C" fn(Object, Text)
        )(filter, c"inode/directory".as_ptr());
        api!(
            gtk_file_chooser_add_filter,
            unsafe extern "C" fn(Object, Object)
        )(window, filter);
        // Match the preview column of the desktop's native file chooser.
        let preview = api!(gtk_image_new, unsafe extern "C" fn() -> Object)();
        api!(
            gtk_file_chooser_set_use_preview_label,
            unsafe extern "C" fn(Object, c_int)
        )(window, 0);
        api!(
            gtk_file_chooser_set_preview_widget,
            unsafe extern "C" fn(Object, Object)
        )(window, preview);
        if parent != 0 {
            api!(gtk_widget_realize, unsafe extern "C" fn(Object))(window);
            let child = api!(
                gtk_widget_get_window,
                unsafe extern "C" fn(Object) -> Object
            )(window);
            let owner = api!(
                gdk_x11_window_foreign_new_for_display,
                unsafe extern "C" fn(Object, c_ulong) -> Object
            )(display, parent.into());
            if !owner.is_null() && !child.is_null() {
                api!(
                    gdk_window_set_transient_for,
                    unsafe extern "C" fn(Object, Object)
                )(child, owner);
                api!(g_object_unref, unsafe extern "C" fn(Object))(owner);
            }
        }
        let response = api!(gtk_dialog_run, unsafe extern "C" fn(Object) -> c_int)(window);
        if response == ACCEPT {
            let name = api!(
                gtk_file_chooser_get_filename,
                unsafe extern "C" fn(Object) -> *mut c_char
            )(window);
            if !name.is_null() {
                std::io::stdout().write_all(CStr::from_ptr(name).to_bytes())?;
                api!(g_free, unsafe extern "C" fn(Object))(name.cast());
            }
        }
        api!(gtk_widget_destroy, unsafe extern "C" fn(Object))(window);
    }
    Ok(())
}
