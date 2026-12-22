use super::*;
use std::path::Path;

// One chunk is also the text preview limit. Base64 keeps binary bytes out
// of JSON strings and each frame well below the desktop socket limit.
pub const ATTACHMENT_CHUNK_BYTES: usize = 1024 * 1024;
pub const MAX_UPLOAD_BYTES: usize = 50 * 1024 * 1024;
// Only a direct, streaming file transfer can opt into this limit. Buffered
// clipboard pastes and older clients keep the smaller limit.
pub const MAX_DIRECT_FILE_BYTES: usize = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileUpload {
    pub destination: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<Id>,
    pub upload: Id,
    pub name: String,
    pub offset: usize,
    pub base64: String,
    pub complete: bool,
}

/// Only a generated ID and a single leaf name can address a staged file.
/// A preview request never carries the path of a file on the host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedFile {
    pub id: Id,
    pub name: String,
}

impl StagedFile {
    pub fn valid_name(name: &str) -> bool {
        (1..=255).contains(&name.len())
            && !name.trim().is_empty()
            && !matches!(name, "." | "..")
            && !name.eq_ignore_ascii_case(".git")
            && !name.contains(['/', '\\', ':'])
            && !name.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
    }

    pub fn from_path(path: &Path) -> Option<Self> {
        let dir = path.parent()?;
        if !path.is_absolute() || dir.parent()?.file_name()? != "attachments" {
            return None;
        }
        let id = dir
            .file_name()?
            .to_str()?
            .strip_prefix("file-")?
            .parse()
            .ok()?;
        let name = path.file_name()?.to_str()?.to_owned();
        let file = Self { id, name };
        (path == file.path(dir.parent()?)?).then_some(file)
    }

    pub(crate) fn path(&self, folder: &Path) -> Option<PathBuf> {
        Self::valid_name(&self.name)
            .then(|| folder.join(format!("file-{}", self.id)).join(&self.name))
    }
}

pub fn file_mention(path: &Path) -> String {
    let text = path.file_name().unwrap_or_default().to_string_lossy();
    let text = text
        .replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]");
    let path = path.to_string_lossy();
    const SPECIAL: &percent_encoding::AsciiSet = &percent_encoding::CONTROLS
        .add(b' ')
        .add(b'(')
        .add(b')')
        .add(b'#')
        .add(b'?')
        .add(b'%')
        .add(b'\\');
    let encoded = percent_encoding::utf8_percent_encode(&path, SPECIAL).to_string();
    let prefix = if encoded.contains(':') || !encoded.contains(['/', '.']) {
        "./"
    } else {
        ""
    };
    format!("[{text}]({prefix}{encoded})")
}

/// Recover only the exact Markdown generated for a file chip. A stored
/// prompt can outlive the attachment list (for instance after a move), so
/// never require access to the original file or its parent directory here.
/// Other Markdown, including links to websites, stays as the author wrote it.
pub(super) fn file_labels(text: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if !text.contains("](") {
        return Cow::Borrowed(text);
    }
    let mut output = String::new();
    let mut last = 0;
    let mut previous = 0;
    for (end, _) in text.match_indices(')') {
        let chunk = &text[previous..end];
        previous = end + 1;
        let Some((_, encoded)) = chunk.rsplit_once("](") else {
            continue;
        };
        if encoded.contains("://") || encoded.len() > 32768 {
            continue;
        }
        let raw = encoded.strip_prefix("./").unwrap_or(encoded);
        let Ok(decoded) = percent_encoding::percent_decode_str(raw).decode_utf8() else {
            continue;
        };
        let path = Path::new(decoded.as_ref());
        if !path.is_absolute() {
            continue;
        }
        let Some(name) = path.file_name() else {
            continue;
        };
        let marker = file_mention(path);
        if let Some(before) = text[last..=end].strip_suffix(&marker) {
            output.push_str(before);
            output.push_str(&name.to_string_lossy());
            last = end + 1;
        }
    }
    if last == 0 {
        return Cow::Borrowed(text);
    }
    output.push_str(&text[last..]);
    Cow::Owned(output)
}
