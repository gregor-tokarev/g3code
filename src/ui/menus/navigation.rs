use super::*;
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;

/// Keyboard navigation in menus without a search field. A repeated initial
/// advances through rows beginning with that letter, as in the desktop menu.
#[derive(Default)]
pub(in crate::ui) struct MenuNavigation {
    prefix: Option<(String, Instant)>,
}

fn folded(text: &str) -> String {
    text.to_lowercase()
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect()
}

impl MenuNavigation {
    pub(in crate::ui) fn next<S: AsRef<str>>(
        &mut self,
        k: &Keystroke,
        pos: usize,
        rows: &[S],
    ) -> Option<usize> {
        let count = rows.len();
        if count == 0 || k.modifiers.control || k.modifiers.platform || k.modifiers.alt {
            return None;
        }
        let key = k.key.as_str();
        let next = match key {
            "home" => 0,
            "end" => count - 1,
            "up" => {
                if pos == 0 || pos >= count {
                    count - 1
                } else {
                    pos - 1
                }
            }
            "down" => {
                if pos >= count {
                    0
                } else {
                    (pos + 1) % count
                }
            }
            _ if key.chars().count() == 1 => {
                let letter = folded(k.key_char.as_deref().unwrap_or(key));
                let mut prefix = self
                    .prefix
                    .take()
                    .filter(|(_, time)| time.elapsed() < Duration::from_millis(750))
                    .map_or(String::new(), |(s, _)| s);
                let cycle = prefix.is_empty() || prefix == letter;
                if cycle {
                    prefix = letter;
                } else {
                    prefix.push_str(&letter);
                }
                let start = if pos >= count {
                    0
                } else {
                    pos + usize::from(cycle)
                };
                let hit = (start..start + count)
                    .map(|i| i % count)
                    .find(|&i| folded(rows[i].as_ref()).starts_with(&prefix));
                self.prefix = Some((prefix, Instant::now()));
                return Some(hit.unwrap_or(pos));
            }
            _ => return None,
        };
        self.prefix = None;
        Some(next)
    }
}
