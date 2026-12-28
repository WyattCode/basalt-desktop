//! Settings, General: the app's language and what closing the window does.
use super::{pages, *};
use basalt_desktop::{
    app_prefs::OnClose,
    i18n::{Lang, lang, t},
};

/// One of a row of choices, the picked one outlined in the accent.
fn choice(
    cx: &Cx,
    id: &'static str,
    word: &'static str,
    on: bool,
    pick: impl Fn(&mut Desktop, &mut Cx) + 'static,
) -> Stateful<Div> {
    pages::tool(word, None)
        .h(px(32.))
        .text_size(px(13.))
        .when(on, |d| d.border_color(rgb(ACCENT)).text_color(rgb(ACCENT)))
        .measure(id, cx)
        .id(id)
        .cursor_pointer()
        .on_click(cx.listener(move |ui, _, w, cx| {
            pick(ui, cx);
            ui.sync(w, cx)
        }))
}

fn setting(name: &'static str, detail: &'static str, choices: Vec<Stateful<Div>>) -> Div {
    pages::line_card()
        .flex_wrap()
        .child(pages::line_text(name, detail))
        .child(row().flex_none().gap(px(8.)).children(choices))
}

impl Desktop {
    pub(super) fn general_section(&self, cx: &Cx) -> Div {
        let now = lang();
        let mut rows = vec![setting(
            t("Language"),
            t("The language of the app. Replies from the model are not affected."),
            [("language-zh", "简体中文", Lang::Zh), ("language-en", "English", Lang::En)]
                .into_iter()
                .map(|(id, word, language)| {
                    choice(cx, id, word, now == language, move |ui, cx| ui.set_language(language, cx))
                })
                .collect(),
        )];
        if self.local.tray.is_some() {
            let picked = self.local.prefs.on_close;
            rows.push(setting(
                t("When the window is closed"),
                t("Ask every time, or always do the same."),
                [
                    ("close-ask", t("Ask"), OnClose::Ask),
                    ("close-to-tray", t("Minimize to tray"), OnClose::Tray),
                    ("close-to-quit", t("Quit"), OnClose::Quit),
                ]
                .into_iter()
                .map(|(id, word, on_close)| {
                    choice(cx, id, word, picked == on_close, move |ui, _| ui.set_on_close(on_close))
                })
                .collect(),
            ));
        }
        pages::card_rows(rows)
    }
}
