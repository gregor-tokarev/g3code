//! Read only the data files used by a theme. No archive entry is written to disk.
use super::registry::object;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::HashMap, io::Read};

const INVALID: &str = "That extension package has an invalid ZIP directory.";
const FILE: usize = 256 * 1024;

fn short(bytes: &[u8], i: usize) -> Result<usize> {
    let b = bytes.get(i..i + 2).context(INVALID)?;
    Ok(u16::from_le_bytes([b[0], b[1]]) as usize)
}
fn long(bytes: &[u8], i: usize) -> Result<usize> {
    let b = bytes.get(i..i + 4).context(INVALID)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}
pub(super) fn resolve(base: &str, relative: &str) -> Result<String> {
    let mut path = base.split('/').collect::<Vec<_>>();
    path.pop();
    let relative = relative.replace('\\', "/");
    ensure!(
        !relative.starts_with('/')
            && !relative.is_empty()
            && !relative.contains(['\0', ':'])
            && relative.len() <= 1024,
        "Theme path is not a safe relative package path."
    );
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                ensure!(path.len() > 1, "Theme path escapes the extension package.");
                path.pop();
            }
            _ => path.push(segment),
        }
    }
    let result = path.join("/");
    ensure!(
        result.starts_with("extension/") && result.len() <= 1024,
        "Theme path escapes the extension package."
    );
    Ok(result)
}

struct Entry<'a> {
    data: &'a [u8],
    method: usize,
    size: usize,
}
pub(super) struct Package<'a> {
    entries: HashMap<&'a str, Entry<'a>>,
}
impl<'a> Package<'a> {
    pub(super) fn open(bytes: &'a [u8]) -> Result<Self> {
        let end = (bytes.len().saturating_sub(65557)..=bytes.len().saturating_sub(22))
            .rev()
            .find(|&i| {
                long(bytes, i).ok() == Some(0x06054b50)
                    && short(bytes, i + 20).ok() == bytes.len().checked_sub(i + 22)
            })
            .context(INVALID)?;
        let mut at = long(bytes, end + 16)?;
        let count = short(bytes, end + 10)?;
        ensure!(
            count <= 5000
                && short(bytes, end + 8)? == count
                && long(bytes, end + 4)? == 0
                && at.checked_add(long(bytes, end + 12)?) == Some(end),
            INVALID
        );
        let payload = bytes.get(..at).context(INVALID)?;
        let mut total = 0usize;
        let mut entries = HashMap::new();
        for _ in 0..count {
            ensure!(at + 46 <= end && long(bytes, at)? == 0x02014b50, INVALID);
            let method = short(bytes, at + 10)?;
            let packed = long(bytes, at + 20)?;
            let size = long(bytes, at + 24)?;
            let length = short(bytes, at + 28)?;
            let next = at + 46 + length + short(bytes, at + 30)? + short(bytes, at + 32)?;
            ensure!(
                next <= end
                    && length <= 1024
                    && short(bytes, at + 8)? & 1 == 0
                    && packed <= payload.len(),
                INVALID
            );
            total = total.checked_add(size).context(INVALID)?;
            ensure!(
                total <= 100 * 1024 * 1024 && size <= packed.saturating_mul(200),
                "That extension package expands beyond the safe import limit."
            );
            let name = std::str::from_utf8(bytes.get(at + 46..at + 46 + length).context(INVALID)?)?;
            ensure!(
                !name.starts_with('/')
                    && !name.contains(['\0', '\\', ':'])
                    && !name.split('/').any(|s| s == ".."),
                INVALID
            );
            let offset = long(bytes, at + 42)?;
            ensure!(
                offset < payload.len()
                    && long(payload, offset)? == 0x04034b50
                    && short(payload, offset + 8)? == method
                    && short(payload, offset + 6)? & 1 == 0
                    && short(payload, offset + 26)? == length,
                INVALID
            );
            let local = offset + 30;
            ensure!(
                payload.get(local..local + length) == Some(name.as_bytes()),
                INVALID
            );
            let start = local + length + short(payload, offset + 28)?;
            let data = payload.get(start..start + packed).context(INVALID)?;
            ensure!(
                entries.insert(name, Entry { data, method, size }).is_none(),
                INVALID
            );
            at = next;
        }
        ensure!(at == end, INVALID);
        Ok(Self { entries })
    }
    pub(super) fn json(&self, path: &str) -> Result<Value> {
        let file = self
            .entries
            .get(path)
            .context("Theme file is missing from the extension package.")?;
        ensure!(file.size <= FILE, "That theme file is too large.");
        match file.method {
            0 => {
                ensure!(file.data.len() == file.size, INVALID);
                object(file.data)
            }
            8 => {
                let mut plain = Vec::with_capacity(file.size);
                flate2::read::DeflateDecoder::new(file.data)
                    .take((file.size + 1) as u64)
                    .read_to_end(&mut plain)?;
                ensure!(plain.len() == file.size, INVALID);
                object(&plain)
            }
            _ => bail!("That theme uses an unsupported compression method."),
        }
    }
    pub(super) fn theme(&self, path: &str, depth: usize, budget: &mut usize) -> Result<Value> {
        ensure!(
            depth < 8 && *budget > 0,
            "Theme includes are nested too deeply."
        );
        *budget -= 1;
        let v = self.json(path)?;
        let mut theme = if let Some(parent) = v["include"].as_str() {
            self.theme(&resolve(path, parent)?, depth + 1, budget)?
        } else {
            json!({"colors":{}})
        };
        if let Some(colors) = v["colors"].as_object() {
            for (key, color) in colors {
                if key.len() <= 128 && color.as_str().is_some_and(|s| s.len() <= 128) {
                    theme["colors"][key] = color.clone();
                }
            }
        }
        ensure!(
            theme["colors"].as_object().is_some_and(|c| !c.is_empty()),
            "That extension has no compatible color themes."
        );
        Ok(theme)
    }
}
