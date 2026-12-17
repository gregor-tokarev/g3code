//! Localized presentation only. Control IDs, menu actions, stored values and
//! user content stay independent of the language used to display the window.
use super::*;
use std::sync::LazyLock;

const LANGUAGES: &[(&str, &str, &str)] = &[
    ("system", "System default", ""),
    ("en", "English", ""),
    ("de", "Deutsch", include_str!("../../assets/i18n/de.json")),
    ("es", "Español", include_str!("../../assets/i18n/es.json")),
    ("fr", "Français", include_str!("../../assets/i18n/fr.json")),
    ("ja", "日本語", include_str!("../../assets/i18n/ja.json")),
    ("ko", "한국어", include_str!("../../assets/i18n/ko.json")),
    ("pl", "Polski", include_str!("../../assets/i18n/pl.json")),
    (
        "pt-BR",
        "Português (Brasil)",
        include_str!("../../assets/i18n/pt-BR.json"),
    ),
    ("ru", "Русский", include_str!("../../assets/i18n/ru.json")),
    ("sv", "Svenska", include_str!("../../assets/i18n/sv.json")),
    (
        "zh",
        "中文（简体）",
        include_str!("../../assets/i18n/zh.json"),
    ),
];

pub(super) fn names() -> impl Iterator<Item = &'static str> {
    LANGUAGES.iter().map(|entry| entry.1)
}

pub(super) fn name(code: &str) -> &'static str {
    LANGUAGES
        .iter()
        .find(|entry| entry.0 == code)
        .unwrap_or(&LANGUAGES[0])
        .1
}

pub(super) fn code(name: &str) -> &'static str {
    LANGUAGES
        .iter()
        .find(|entry| entry.1 == name)
        .unwrap_or(&LANGUAGES[0])
        .0
}

fn match_language(tag: &str) -> Option<&'static str> {
    let tag = tag
        .trim()
        .split(['.', '@'])
        .next()?
        .replace('_', "-")
        .to_ascii_lowercase();
    let mut pieces = tag.split('-');
    let base = pieces.next()?;
    // The upstream zh catalog is simplified Chinese.
    if base == "zh" && matches!(pieces.next(), Some("hant" | "tw" | "hk" | "mo")) {
        return None;
    }
    LANGUAGES
        .iter()
        .skip(1)
        .find(|entry| entry.0.eq_ignore_ascii_case(&tag) || entry.0 == base)
        .map(|entry| entry.0)
}

#[cfg(target_os = "macos")]
fn macos_preferred_language() -> Option<&'static str> {
    use std::ffi::{CStr, c_char, c_void};
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFLocaleCopyPreferredLanguages() -> *const c_void;
        fn CFArrayGetCount(array: *const c_void) -> isize;
        fn CFArrayGetValueAtIndex(array: *const c_void, idx: isize) -> *const c_void;
        fn CFStringGetCString(
            string: *const c_void,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
        fn CFRelease(cf: *const c_void);
    }
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    unsafe {
        let langs = CFLocaleCopyPreferredLanguages();
        if langs.is_null() {
            return None;
        }
        let count = CFArrayGetCount(langs);
        let mut buf = [0 as c_char; 128];
        let mut matched = None;
        for i in 0..count {
            let cf_str = CFArrayGetValueAtIndex(langs, i);
            if !cf_str.is_null()
                && CFStringGetCString(
                    cf_str,
                    buf.as_mut_ptr(),
                    buf.len() as isize,
                    K_CF_STRING_ENCODING_UTF8,
                ) != 0
                && let Ok(tag) = CStr::from_ptr(buf.as_ptr()).to_str()
                && let Some(code) = match_language(tag)
            {
                matched = Some(code);
                break;
            }
        }
        CFRelease(langs);
        matched
    }
}

static SYSTEM: LazyLock<&'static str> = LazyLock::new(|| {
    #[cfg(target_os = "macos")]
    if let Some(code) = macos_preferred_language() {
        return code;
    }
    ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .find_map(|list| list.split(':').find_map(match_language))
        .unwrap_or("en")
});

pub(super) struct Catalog {
    code: &'static str,
    labels: HashMap<String, String>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            code: "en",
            labels: HashMap::new(),
        }
    }
}

impl Workspace {
    pub(super) fn sync_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.preference("language", "en");
        if saved == self.catalog.code {
            return;
        }
        let code = LANGUAGES
            .iter()
            .skip(1)
            .find(|entry| entry.0 == saved)
            .map_or_else(|| *SYSTEM, |entry| entry.0);
        if code == self.catalog.code {
            return;
        }
        let catalog = LANGUAGES.iter().find(|entry| entry.0 == code).unwrap().2;
        self.catalog = Catalog {
            code,
            labels: if catalog.is_empty() {
                HashMap::new()
            } else {
                serde_json::from_str(catalog).expect("bundled G3 language catalog")
            },
        };
        let search = self.tr("Search");
        for input in [&self.settings_search, &self.thread_search.input] {
            input.update(cx, |field, cx| {
                field.set_placeholder(search.clone(), window, cx)
            });
        }
    }

    pub(super) fn localized<'a>(&'a self, label: &'a str) -> &'a str {
        self.catalog
            .labels
            .get(label)
            .map(String::as_str)
            .unwrap_or(label)
    }

    pub(super) fn relative_time(&self, at: i64) -> String {
        let seconds = now().saturating_sub(at);
        let (label, count) = match seconds {
            ..60 => return self.localized("just now").to_owned(),
            60..3600 => ("{count}m ago", seconds / 60),
            3600..86400 => ("{count}h ago", seconds / 3600),
            _ => ("{count}d ago", seconds / 86400),
        };
        self.localized(label).replace("{count}", &count.to_string())
    }

    pub(super) fn tr(&self, label: impl Into<SharedString>) -> SharedString {
        let source = label.into();
        self.catalog
            .labels
            .get(source.as_ref())
            .map_or(source, |s| s.clone().into())
    }
}
