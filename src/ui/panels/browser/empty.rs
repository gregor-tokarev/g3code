use super::*;
use std::sync::{Arc, LazyLock};

fn stacked_cards(light: bool) -> Arc<Image> {
    static IMAGES: LazyLock<[Arc<Image>; 2]> = LazyLock::new(|| {
        [("#111111","#282828"),("#ffffff","#e2e2e2")].map(|(fill,stroke)|{
            let svg=format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="112" height="80" viewBox="0 0 56 40">
                <g fill="{fill}" stroke="{stroke}">
                    <rect x="6" y="5" width="33" height="30" rx="5" transform="rotate(-10 22 20)"/>
                    <rect x="17" y="5" width="33" height="30" rx="5" transform="rotate(10 34 20)"/>
                    <rect x="10.5" y="2.5" width="35" height="35" rx="6"/>
                </g></svg>"#);
            Arc::new(Image::from_bytes(ImageFormat::Svg,svg.into_bytes()))
        })
    });
    IMAGES[usize::from(light)].clone()
}

impl Workspace {
    pub(super) fn browser_start_page(&self, cx: &Context<Self>) -> Div {
        let browser = &self.panel_state.browser;
        let links = self.terminal_servers();
        let page = col().flex_1().min_h_0().items_center();
        if browser.error.is_some() || links.is_empty() || self.client.remote {
            return page.child(col().items_center().text_center().max_w_full().p(px(48.))
                .child(row().relative().justify_center().w(px(56.)).h(px(36.))
                    .child(img(stacked_cards(self.state.options.light)).absolute().left_0().top(px(-2.)).w(px(56.)).h(px(40.)))
                    .child(icon("globe").size(px(18.)).text_color(self.dim())))
                .child(title(if browser.error.is_some() {"Cannot open preview"} else {"No preview yet"})
                    .text_size(px(20.)).line_height(px(28.)).mt(px(48.)))
                .child(div().mt(px(28.)).max_w(px(365.)).text_color(self.dim()).text_size(px(14.)).line_height(px(20.))
                    .child(browser.error.clone().unwrap_or_else(||
                        "Type a URL above, or run a dev script. Local servers this thread starts will show up here automatically.".into()))));
        }
        let mut group = col()
            .gap(px(12.))
            .w_full()
            .max_w(px(628.))
            .px(px(26.))
            .py(px(32.))
            .child(
                row()
                    .h(px(20.))
                    .gap(px(8.))
                    .text_color(self.dim())
                    .font_weight(weight())
                    .child(icon("radio-tower").size(px(16.)))
                    .child("Local servers"),
            );
        let over = self.over();
        for (index, url) in links.into_iter().take(8).enumerate() {
            let address = url
                .split_once("://")
                .map_or(&*url, |(_, host)| host)
                .to_owned();
            let mark = col()
                .size(px(28.))
                .rounded(px(4.))
                .border_1()
                .border_color(self.edge())
                .p(px(4.))
                .bg(self.surface())
                .gap(px(2.))
                .child(
                    row().gap(px(2.)).children(
                        [0xdd6751, 0xf7bd59, 0x43b85f]
                            .map(|color| div().size(px(3.)).rounded_full().bg(rgb(color))),
                    ),
                )
                .child(div().h(px(2.)).bg(self.over()))
                .child(div().h(px(2.)).w(px(10.)).bg(self.over()));
            group = group.child(
                row()
                    .id(("preview-local", index))
                    .cursor_pointer()
                    .p(px(12.))
                    .h(px(62.))
                    .rounded(px(12.))
                    .gap(px(12.))
                    .border_1()
                    .border_color(self.edge())
                    .hover(move |s| s.bg(over))
                    .child(mark)
                    .child(
                        col()
                            .child(div().font_weight(weight()).child("Listening"))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(self.dim())
                                    .child(address),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.navigate_preview(url.clone(), window, cx)
                    })),
            );
        }
        page.child(
            group.child(
                div()
                    .px(px(4.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .child("Select a live local server to open it in this browser tab."),
            ),
        )
    }
}
