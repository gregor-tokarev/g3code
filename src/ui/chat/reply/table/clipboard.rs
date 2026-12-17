//! GPUI's X11 writer advertises only UTF-8, even for ClipboardItem::Image.
//! Serve rich table exports until another application takes the selection.
use super::{ClipboardEntry, ClipboardItem, Format, escape};
use anyhow::{Result, ensure};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection,
    protocol::{Event, xproto::*},
    wrapper::ConnectionExt as _,
};

pub(super) fn publish(item: &ClipboardItem, format: Format) -> Result<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let atom = |name: &[u8]| -> Result<Atom> { Ok(conn.intern_atom(false, name)?.reply()?.atom) };
    let clipboard = atom(b"CLIPBOARD")?;
    let targets = atom(b"TARGETS")?;
    let mut formats = vec![targets];
    let mut payloads = Vec::new();
    if let Some(ClipboardEntry::Image(image)) = item.entries().first() {
        payloads.push(image.bytes.clone());
        formats.push(atom(b"image/png")?);
    } else {
        let plain = item.text().unwrap_or_default();
        let html = if matches!(format, Format::Chat) {
            format!(
                "<pre>{}</pre>",
                escape(plain.trim_matches('`').trim_matches('\n'))
            )
        } else {
            plain.clone()
        };
        formats.extend([
            atom(b"text/html")?,
            atom(b"UTF8_STRING")?,
            atom(b"text/plain")?,
            atom(b"text/plain;charset=utf-8")?,
            AtomEnum::STRING.into(),
        ]);
        payloads.extend([html.into_bytes(), plain.into_bytes()]);
    }
    let owner = conn.generate_id()?;
    conn.create_window(
        0,
        owner,
        conn.setup().roots[screen].root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new(),
    )?
    .check()?;
    conn.set_selection_owner(owner, clipboard, CURRENT_TIME)?
        .check()?;
    ensure!(
        conn.get_selection_owner(clipboard)?.reply()?.owner == owner,
        "Clipboard unavailable"
    );

    std::thread::Builder::new()
        .name("table-clipboard".into())
        .spawn(move || {
            while let Ok(event) = conn.wait_for_event() {
                let request = match event {
                    Event::SelectionClear(_) => break,
                    Event::SelectionRequest(req)
                        if req.owner == owner && req.selection == clipboard =>
                    {
                        req
                    }
                    _ => continue,
                };
                let target = request.target;
                let property = if request.property == NONE {
                    target
                } else {
                    request.property
                };
                let window = request.requestor;
                let mut reply = SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT,
                    sequence: 0,
                    time: request.time,
                    requestor: window,
                    selection: clipboard,
                    target,
                    property,
                };
                if target == targets {
                    let _ = conn.change_property32(
                        PropMode::REPLACE,
                        window,
                        property,
                        AtomEnum::ATOM,
                        &formats,
                    );
                } else if let Some(i) = formats.iter().position(|atom| *atom == target) {
                    let data = &payloads[if i == 1 { 0 } else { 1 }];
                    // Split large PNGs into writes below the X11 request limit.
                    for (part, bytes) in data.chunks(60 * 1024).enumerate() {
                        let mode = if part == 0 {
                            PropMode::REPLACE
                        } else {
                            PropMode::APPEND
                        };
                        let _ = conn.change_property8(mode, window, property, target, bytes);
                    }
                } else {
                    reply.property = NONE;
                }
                let _ = conn.send_event(false, window, EventMask::NO_EVENT, reply);
                if conn.flush().is_err() {
                    break;
                }
            }
        })?;
    Ok(())
}
