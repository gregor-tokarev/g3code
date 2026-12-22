use super::*;
use vt100::{MouseProtocolEncoding, MouseProtocolMode};

// DECCKM changes unmodified cursor keys from CSI to SS3. Modified
// navigation and function keys always carry an xterm modifier parameter.
pub(super) fn cursor(code: char, application: bool) -> String {
    if application {
        format!("\x1bO{code}")
    } else {
        format!("\x1b[{code}")
    }
}

pub(super) fn key(k: &Keystroke, screen: &vt100::Screen) -> String {
    let application = screen.application_cursor();
    let mods = &k.modifiers;
    // Let the shell redraw its own prompt and pending input on clear.
    // Full-screen programs keep their normal cursor navigation.
    if !mods.shift && !mods.control {
        if !screen.alternate_screen() && !mods.platform && mods.alt {
            match k.key.as_str() {
                "left" => return "\x1bb".into(),
                "right" => return "\x1bf".into(),
                _ => {}
            }
        }
        if cfg!(target_os = "macos") && mods.platform && !mods.alt {
            match k.key.as_str() {
                "k" => return "\x0c".into(),
                "backspace" => return "\x15".into(),
                "left" if !screen.alternate_screen() => return "\x01".into(),
                "right" if !screen.alternate_screen() => return "\x05".into(),
                _ => {}
            }
        }
    }
    if mods.platform {
        return String::new();
    }
    let ctrl = mods.control;
    let alt = mods.alt && !cfg!(target_os = "macos");
    let modifier = 1 + u8::from(mods.shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
    let letter = |code, ss3| {
        if modifier == 1 {
            cursor(code, ss3)
        } else {
            format!("\x1b[1;{modifier}{code}")
        }
    };
    let tilde = |n| {
        if modifier == 1 {
            format!("\x1b[{n}~")
        } else {
            format!("\x1b[{n};{modifier}~")
        }
    };
    let key = k.key.as_str();
    let mut value = match key {
        "up" => return letter('A', application),
        "down" => return letter('B', application),
        "right" => return letter('C', application),
        "left" => return letter('D', application),
        "home" => return letter('H', application),
        "end" => return letter('F', application),
        "f1" => return letter('P', true),
        "f2" => return letter('Q', true),
        "f3" => return letter('R', true),
        "f4" => return letter('S', true),
        "insert" => return tilde(2),
        "delete" => return tilde(3),
        "pageup" => return tilde(5),
        "pagedown" => return tilde(6),
        "f5" => return tilde(15),
        "f6" => return tilde(17),
        "f7" => return tilde(18),
        "f8" => return tilde(19),
        "f9" => return tilde(20),
        "f10" => return tilde(21),
        "f11" => return tilde(23),
        "f12" => return tilde(24),
        "menu" | "contextmenu" => return tilde(29),
        "enter" => "\r".into(),
        "backspace" if ctrl => "\x08".into(),
        "backspace" => "\x7f".into(),
        "tab" if mods.shift => return "\x1b[Z".into(),
        "tab" => "\t".into(),
        "escape" => "\x1b".into(),
        "space" if ctrl => "\0".into(),
        "space" => " ".into(),
        // Unclaimed Ctrl+Shift letters use CSI u with the lowercase codepoint.
        _ if modifier == 6 && key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() => {
            return format!("\x1b[{};6u", key.as_bytes()[0].to_ascii_lowercase());
        }
        _ if ctrl && key.len() == 1 => String::from((key.as_bytes()[0] & 31) as char),
        _ => k.key_char.clone().unwrap_or_else(|| {
            if key.len() == 1 {
                key.into()
            } else {
                String::new()
            }
        }),
    };
    if alt && !value.is_empty() {
        value.insert(0, '\x1b');
    }
    value
}

#[derive(Clone, Copy)]
pub(super) enum Pointer {
    Press(MouseButton),
    Release(MouseButton),
    Move(Option<MouseButton>),
    Wheel(isize),
}

// A terminal program opts into mouse reporting with DEC private modes.
// Shift is reserved for selecting and copying text in the terminal itself.
pub(super) fn report(
    screen: &vt100::Screen,
    event: Pointer,
    (row, col): CellPosition,
    modifiers: Modifiers,
) -> Option<Vec<u8>> {
    use MouseProtocolMode::{AnyMotion, ButtonMotion, Press};
    let mode = screen.mouse_protocol_mode();
    if mode == MouseProtocolMode::None || modifiers.shift {
        return None;
    }
    let button = |b| match b {
        MouseButton::Left => Some(0),
        MouseButton::Middle => Some(1),
        MouseButton::Right => Some(2),
        _ => None,
    };
    let sgr = screen.mouse_protocol_encoding() == MouseProtocolEncoding::Sgr;
    let release = matches!(event, Pointer::Release(_));
    let mut code: u8 = match event {
        Pointer::Press(b) => button(b)?,
        Pointer::Release(_) if mode == Press => return None,
        Pointer::Release(b) => {
            if sgr {
                button(b)?
            } else {
                3
            }
        }
        Pointer::Move(Some(b)) if matches!(mode, ButtonMotion | AnyMotion) => 32 + button(b)?,
        Pointer::Move(None) if mode == AnyMotion => 35,
        Pointer::Move(_) => return None,
        Pointer::Wheel(lines) if mode != Press => {
            if lines > 0 {
                64
            } else {
                65
            }
        }
        Pointer::Wheel(_) => return None,
    };
    if mode != Press {
        code += 8 * u8::from(modifiers.alt) + 16 * u8::from(modifiers.control);
    }
    let (x, y) = (col + 1, row + 1);
    let payload = match screen.mouse_protocol_encoding() {
        MouseProtocolEncoding::Sgr => {
            let end = if release { 'm' } else { 'M' };
            format!("\x1b[<{code};{x};{y}{end}").into_bytes()
        }
        MouseProtocolEncoding::Utf8 => {
            let x = char::from_u32(u32::from(x) + 32)?;
            let y = char::from_u32(u32::from(y) + 32)?;
            format!("\x1b[M{}{x}{y}", char::from(code + 32)).into_bytes()
        }
        MouseProtocolEncoding::Default => {
            let x = u8::try_from(x + 32).ok()?;
            let y = u8::try_from(y + 32).ok()?;
            vec![0x1b, b'[', b'M', code + 32, x, y]
        }
    };
    Some(payload)
}
