use super::*;
use std::sync::Arc;

pub(in crate::ui::panels) fn html_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|v| v.to_str())
        .is_some_and(|v| v.eq_ignore_ascii_case("html") || v.eq_ignore_ascii_case("htm"))
}

fn local_html_document(source: &str) -> String {
    const MAX_FILE_HTML: usize = 2 * 1024 * 1024;
    let marker = g3_server::browser::LOCAL_HTML_FORM_MARKER;
    if source.len() + marker.len() <= MAX_FILE_HTML {
        format!("{marker}{source}")
    } else {
        source.to_owned()
    }
}

pub(super) struct Preview {
    id: Id,
    raw: SharedString,
    document: Arc<HtmlRender>,
}

impl Workspace {
    pub(super) fn open_file_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self.current() else { return };
        let Some(doc) = self
            .docs
            .get(&thread.id)
            .filter(|doc| html_supported(&doc.path))
        else {
            return;
        };
        let Ok(address) = url::Url::from_file_path(thread.cwd.join(&doc.path)) else {
            return;
        };
        let source = doc.editor.read(cx).value();
        let title = regex::Regex::new(r"(?is)<title(?:\s[^>]*)?>(.*?)</title\s*>")
            .unwrap()
            .captures(&source)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(200).collect())
            .unwrap_or_else(|| {
                doc.path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
        let page = Arc::new(HtmlRender {
            title,
            height: 480,
            html: local_html_document(&source),
        });
        self.new_browser(
            browser::Bookmark {
                url: address.to_string(),
                file: Some(page),
                ..Default::default()
            },
            window,
            cx,
        );
    }
    pub(super) fn prefer_html(&mut self, enabled: bool) {
        self.panel_state.render_html = enabled;
        if let Some(dir) = self.client.recovery_dir.parent()
            && let Err(error) = std::fs::write(dir.join("render-html"), enabled.to_string())
        {
            self.toast = Some(format!("Could not save the HTML preview setting. {error}"));
        }
    }

    pub(super) fn html_file_view(
        &self,
        path: &Path,
        content: SharedString,
    ) -> impl IntoElement + use<> {
        let mut cache = self.panel_state.files.web.borrow_mut();
        if cache.as_ref().is_none_or(|p| p.raw != content) {
            *cache = Some(Preview {
                id: Id::new_v4(),
                raw: content.clone(),
                document: Arc::new(HtmlRender {
                    title: path.display().to_string(),
                    height: 480,
                    html: local_html_document(&content),
                }),
            });
        }
        let page = cache.as_ref().unwrap();
        chat::file_view(page.id, page.document.clone(), !self.state.options.light)
    }
}
