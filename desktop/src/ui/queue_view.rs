//! The messages that wait above the message box, and the files an `@` in it offers.
use super::{shell::*, *};
use basalt_desktop::asking::questions;
use basalt_desktop::chat::edit_key;
use basalt_desktop::i18n::t;

/// A waiting message on its way to another place in the queue.
struct Moving {
    salty: bool,
    id: String,
    title: SharedString,
}
struct Ghost(SharedString);
impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .max_w(px(320.))
            .px(px(12.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(rgb(HOVER))
            .font_family("Geist")
            .child(label(self.0.clone(), 14., FG).truncate())
    }
}

const ROW: f32 = 34.;

/// The line a waiting message is known by: its words, or its files when it has none.
fn title(q: &V) -> String {
    let words = text(&q["text"]).split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        list(&q["files"]).iter().map(|f| text(&f["name"])).collect::<Vec<_>>().join(", ")
    } else {
        words
    }
}

impl Desktop {
    /// What waits in a conversation, one row a message; None when nothing does. While a request of the agent (`asked`)
    /// or a question of the model waits for the person, nothing can be sent at once.
    pub(super) fn queue_card(&self, salty: bool, asked: bool, cx: &Cx) -> Option<Div> {
        let c = self.s.conv(salty);
        let queue = &c.queue;
        if queue.items.is_empty() {
            return None;
        }
        let question = !salty && !questions(c).is_empty();
        let when = if queue.paused {
            t("Paused, sent with your next message")
        } else if c.streaming {
            t("Sent at the next step")
        } else if question {
            t("Sent after your answer")
        } else {
            t("Sent when the model is ready")
        };
        let rows = queue.items.iter().enumerate().map(|(i, q)| self.queued_row(salty, i, q, asked || question, cx));
        Some(
            col()
                .w_full()
                .rounded(px(12.))
                .bg(rgb(CARD))
                .p(px(6.))
                .measure(if salty { "salty-queue" } else { "queue" }, cx)
                .child(
                    row()
                        .px(px(10.))
                        .h(px(28.))
                        .gap(px(8.))
                        .child(label(t("Queued"), 13., FG).font_family("BasaltMedium").flex_none())
                        .child(label(when, 13., if queue.paused { WARN } else { SOFT }).truncate()),
                )
                .child(
                    scroll(if salty { "salty-queue-rows" } else { "queue-rows" })
                        .flex_initial()
                        // half a row at the end says that there are more
                        .max_h(px(4.5 * ROW))
                        .children(rows),
                ),
        )
    }
    fn queued_row(&self, salty: bool, i: usize, q: &V, asked: bool, cx: &Cx) -> AnyElement {
        let id = text(&q["id"]).to_owned();
        let name = |what: &str| SharedString::from(format!("{what}-{}{i}", if salty { "salty-" } else { "" }));
        if self.s.conv(salty).queue.editing.as_ref() == Some(&id) {
            let field = self.field(edit_key(salty)).measure("queued-field", cx);
            return col()
                .flex_none()
                .gap(px(4.))
                .p(px(4.))
                .child(field)
                .child(
                    row()
                        .justify_end()
                        .child(action(cx, name("queued-cancel"), control("", t("Cancel")), move |s| {
                            s.cancel_edit(salty)
                        }))
                        .child(action(cx, name("queued-save"), control("", t("Save")), move |s| s.submit_edit(salty))),
                )
                .into_any_element();
        }
        let does = |what: &'static str, symbol: &'static str, tip: &'static str, act: fn(&mut State, bool, &str)| {
            let id = id.clone();
            let face = row()
                .group("queued-action")
                .size(px(28.))
                .flex_none()
                .justify_center()
                .rounded(px(7.))
                .hover(|d| d.bg(rgb(HOVER)))
                .child(
                    icon(symbol)
                        .size(px(15.))
                        .text_color(rgb(0x84878e))
                        .group_hover("queued-action", |d| d.text_color(rgb(0xe9eaec))),
                );
            action(cx, name(what), face.measure(name(what), cx), move |s| act(s, salty, &id))
                .role(accesskit::Role::Button)
                .aria_label(tip)
                .tooltip(move |_, cx| cx.new(|_| Tip(tip.into())).into())
        };
        let words = title(q);
        let files = list(&q["files"]).len();
        let moving = Moving { salty, id: id.clone(), title: words.clone().into() };
        row()
            .id(name("queued"))
            .flex_none()
            .w_full()
            .h(px(ROW))
            .pl(px(10.))
            .pr(px(2.))
            .gap(px(2.))
            .rounded(px(8.))
            .child(ellipsized(words, "Geist", 14., if q["held"] == true { 0x84878e } else { FG }))
            .when(files > 0, |d| {
                d.child(icon("clip").size(px(14.)).ml(px(8.))).child(label(files.to_string(), 13., SOFT).mr(px(6.)))
            })
            .when(!asked, |d| d.child(does("queued-now", "up", t("Send now"), State::send_queued_now)))
            .child(does("queued-edit", "edit", t("Edit"), State::edit_queued))
            .child(does("queued-delete", "trash", t("Delete"), State::delete_queued))
            .measure(name("queued"), cx)
            .cursor_grab()
            .on_drag(moving, |moving, _, _, cx| cx.new(|_| Ghost(moving.title.clone())))
            .drag_over::<Moving>(move |d, moving, _, _| {
                // it takes the place of the row it is dropped on
                if moving.salty == salty { d.bg(rgb(HOVER)) } else { d }
            })
            .on_drop(cx.listener(move |ui, moving: &Moving, w, cx| {
                if moving.salty == salty {
                    ui.s.move_queued(salty, &moving.id, i);
                    ui.sync(w, cx)
                }
            }))
            .into_any_element()
    }

    /// The files that match what is typed after an `@`, above the message box.
    pub(super) fn mention_list(&self, cx: &Cx) -> Option<impl IntoElement + use<>> {
        if !self.s.mention_open() {
            return None;
        }
        let m = &self.s.mention;
        let rows = m.files.iter().enumerate().map(|(i, path)| {
            let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
            let face = row()
                .flex_none()
                .h(px(32.))
                .px(px(9.))
                .gap(px(9.))
                .rounded(px(7.))
                .when(i == m.pick, |d| d.bg(rgb(HOVER)))
                .hover(|d| d.bg(rgb(HOVER)))
                .child(icon("file").size(px(15.)))
                .child(label(name.to_owned(), 14., FG).flex_none().max_w(relative(0.6)).truncate())
                .child(ellipsized_middle(dir.to_owned(), "Geist", 13., SOFT));
            div()
                .id(("mention", i))
                .cursor_pointer()
                // the message box keeps the focus
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |ui, _, w, cx| {
                        cx.stop_propagation();
                        w.prevent_default();
                        ui.pick_mention(i, w, cx);
                    }),
                )
                .child(face.measure(format!("mention-{i}"), cx))
        });
        let body =
            scroll("mentions").flex_initial().max_h(px(264.)).track_scroll(&self.mentions).gap(px(1.)).children(rows);
        let card = overlays::popover(col().child(body), cx).w_full().measure("mention-list", cx).on_mouse_down_out(
            cx.listener(|ui, _, w, cx| {
                if ui.local.asking {
                    return;
                }
                ui.s.close_mention();
                ui.sync(w, cx)
            }),
        );
        Some(deferred(div().absolute().bottom(relative(1.)).left_0().right_0().pb(px(8.)).child(card)))
    }
    pub(super) fn pick_mention(&mut self, i: usize, w: &mut Window, cx: &mut Cx) {
        if let Some((range, name)) = self.s.mention_pick(i) {
            self.inputs["message"].update(cx, |input, cx| input.splice(range, &name, cx));
            self.took_text("message", cx);
        }
        self.sync(w, cx)
    }
    /// A field was changed from outside it: the state knows its text before the two are compared.
    pub(super) fn took_text(&mut self, key: &'static str, cx: &Cx) {
        self.s.fields.insert(key, self.inputs[key].read(cx).text().to_owned());
    }
}
