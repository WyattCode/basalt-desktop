//! The cards above the message box after a reply has ended: a question of the model with answers to pick, and a plan to
//! go ahead with. They take the keyboard when the message box is empty; what is typed goes to the message box, which is
//! where an answer in one's own words belongs.
use super::{shell::*, *};
use basalt_desktop::{
    asking::{Mode, questions},
    i18n::{t, tf},
};

const ANSWER: u32 = 0xe9eaec;

fn heading(symbol: &'static str, title: &'static str, open: usize) -> Div {
    row()
        .gap(px(8.))
        .child(icon(symbol))
        .child(label(title, 14., FG).font_family("BasaltSemibold"))
        .when(open > 1, |d| d.child(label(tf("1 of {0}", &[&open]), 13., SOFT)))
        .child(div().flex_1())
        .child(label(t("Waiting for you"), 13., WARN))
}

impl Desktop {
    /// The card that waits over the message box, if any.
    pub(super) fn asking_card(&self, cx: &Cx) -> Option<Stateful<Div>> {
        let open = questions(&self.s.chat);
        let card = match open.first() {
            Some(t) => self.question_card(&t["ask"], open.len(), cx),
            None if self.s.plan_ready() => self.plan_card(cx),
            None => return None,
        };
        Some(
            card.gap(px(8.))
                .p(px(14.))
                .bg(rgb(CARD))
                .rounded_md()
                .id("asking-card")
                .track_focus(&self.ask_focus)
                .on_key_down(cx.listener(Self::card_key))
                .measure("asking-card", cx),
        )
    }
    fn question_card(&self, ask: &V, open: usize, cx: &Cx) -> Div {
        let a = &self.s.chat.asking;
        let several = ask["multiple"] == true;
        let keys = self.s.chat.asking.keys;
        let answers = list(&ask["options"]).iter().enumerate().map(|(i, o)| {
            let ticked = a.ticked.contains(&i);
            let face = row()
                .items_start()
                .gap(px(10.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .hover(|d| d.bg(rgb(HOVER)))
                .when(keys && a.at == i, |d| d.bg(rgb(HOVER)))
                .child(label((i + 1).to_string(), 14., 0x84878e).flex_none().w(px(12.)))
                .child(label(text(o).to_owned(), 14., ANSWER).flex_1().min_w_0())
                .when(ticked, |d| d.child(icon("check").mt(px(2.)).text_color(rgb(ACCENT))));
            let choice = action(cx, ("answer", i), face, move |s| s.pick_answer(i))
                .role(if several { accesskit::Role::CheckBox } else { accesskit::Role::Button })
                .aria_label(text(o).to_owned())
                .debug_selector(move || format!("answer-{i}"));
            if several { choice.aria_toggled(ticked.into()) } else { choice }
        });
        let body = col().child(heading("ask", t("Has a question"), open)).child(
            scroll("question")
                .flex_initial()
                .max_h(px(300.))
                .mx(px(-6.))
                .gap(px(8.))
                .child(label(text(&ask["question"]).to_owned(), 15., FG).line_height(px(23.)).px(px(6.)))
                .child(col().gap(px(2.)).children(answers)),
        );
        if a.sending() {
            let ready = !self.s.chat_model().is_empty();
            body.child(label(if ready { t("Sending") } else { t("Sends when the model is ready") }, 13., SOFT))
        } else if several {
            body.child(
                row()
                    .gap(px(10.))
                    .child(if a.ticked.is_empty() {
                        label(t("Pick one or more"), 13., SOFT)
                    } else {
                        div().child(button(cx, t("Send"), State::send_answer))
                    })
                    .h(px(32.)),
            )
        } else {
            body
        }
    }
    fn plan_card(&self, cx: &Cx) -> Div {
        let keys = self.s.chat.asking.keys;
        let at = self.s.chat.asking.at.min(1);
        let next = match self.s.mode_after_plan() {
            Mode::Auto => t("Edits and commands will run without asking."),
            _ => t("Edits and commands will wait for your OK."),
        };
        let choice = |i: usize, title: &'static str, f: fn(&mut State)| {
            button(cx, title, f).when(keys && at == i, |d| d.bg(rgb(HOVER))).debug_selector(move || title.into())
        };
        col().child(heading("plan", t("Plan ready"), 1)).child(label(next, 13., SOFT)).child(
            row().gap(px(6.)).flex_wrap().child(choice(0, t("Go ahead"), State::go_ahead)).child(choice(
                1,
                t("Keep planning"),
                State::keep_planning,
            )),
        )
    }
    fn card_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Cx) {
        let m = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        let question = !questions(&self.s.chat).is_empty();
        if m.control || m.platform || m.alt {
            return;
        }
        match key {
            "tab" if m.shift => self.s.next_mode(),
            "tab" | "escape" => self.s.focus = Some("message"),
            "up" | "down" if question => self.s.step_answer(key == "down"),
            "left" | "right" | "up" | "down" => {
                let a = &mut self.s.chat.asking;
                a.at = 1 - a.at.min(1);
            }
            "enter" if question => self.s.send_answer(),
            "enter" | "space" if !question && self.s.chat.asking.at == 0 => self.s.go_ahead(),
            "enter" | "space" if !question => self.s.keep_planning(),
            "space" => self.s.pick_answer(self.s.chat.asking.at),
            _ => {
                let typed = e.keystroke.key_char.as_deref().filter(|c| !c.chars().any(char::is_control));
                let Some(typed) = typed else { return };
                let place = typed.parse::<usize>().ok().filter(|n| question && *n > 0);
                let answers = questions(&self.s.chat).first().map_or(0, |t| list(&t["ask"]["options"]).len());
                match place.filter(|n| *n <= answers) {
                    Some(n) => self.s.pick_answer(n - 1),
                    // words belong to the message box
                    None => {
                        let mut draft = self.s.field("message").to_owned();
                        draft.push_str(typed);
                        self.s.fields.insert("message", draft);
                        self.s.focus = Some("message");
                    }
                }
            }
        }
        cx.stop_propagation();
        self.sync(w, cx);
    }
    pub(super) fn card_focused(&mut self, on: bool, cx: &mut Cx) {
        self.s.chat.asking.keys = on;
        cx.notify();
    }
    /// A question that comes up takes the keyboard from an empty message box, and gives it back when it is answered.
    pub(super) fn sync_asking(&mut self, w: &mut Window, cx: &mut Cx) {
        // a card that arrives under the question of a close takes the keys after it
        if self.local.asking {
            return;
        }
        let arrived = std::mem::take(&mut self.s.chat.asking.arrived);
        let free = self.focus.is_focused(w) || self.inputs["message"].focus_handle(cx).is_focused(w);
        if arrived && free && self.s.page == Page::Chat && self.s.modal.is_none() && self.s.field("message").is_empty()
        {
            self.ask_focus.focus(w, cx);
        } else if self.ask_focus.is_focused(w) && !self.s.asks() {
            self.s.focus = Some("message");
        }
    }
}
