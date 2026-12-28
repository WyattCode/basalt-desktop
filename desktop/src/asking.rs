//! The mode a chat works in, and what waits for the user above the message box once a reply has ended: a question of the
//! model with answers to pick, or a plan to go ahead with. Both are read from the chat's turns, so they are there again
//! after a restart.
use crate::{chat::Conversation, i18n::t, state::*};
use serde_json::{Value as V, json};
use std::time::{Duration, Instant};

/// What the agent may do in a chat. The Agent enforces it; Shift+Tab goes through them in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Ask,
    Plan,
    Auto,
}
impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Ask, Mode::Plan, Mode::Auto];
    pub fn id(self) -> &'static str {
        match self {
            Mode::Ask => "ask",
            Mode::Plan => "plan",
            Mode::Auto => "auto",
        }
    }
    pub fn of(v: &V) -> Option<Mode> {
        Self::ALL.into_iter().find(|m| *v == *m.id())
    }
    fn next(self) -> Mode {
        match self {
            Mode::Ask => Mode::Plan,
            Mode::Plan => Mode::Auto,
            Mode::Auto => Mode::Ask,
        }
    }
}

/// A new card takes no answer this long: a second click on the card before it is not meant for it.
const SETTLE: Duration = Duration::from_millis(350);

/// The card as the user has it: which answer the keyboard is on and what is ticked.
#[derive(Default)]
pub struct Asking {
    /// The tool call of the question the card shows.
    id: String,
    since: Option<Instant>,
    pub at: usize,
    pub ticked: Vec<usize>,
    /// The answer on its way, or waiting for a model to load.
    picked: Option<Vec<usize>>,
    sent: bool,
    /// A question came up: the card may take the keyboard.
    pub arrived: bool,
    /// The card has the keyboard.
    pub keys: bool,
    /// The plan the user keeps working on, by its turn.
    put_off: Option<usize>,
}
impl Asking {
    pub fn sending(&self) -> bool {
        self.picked.is_some()
    }
    fn settled(&self) -> bool {
        self.since.is_none_or(|t| t.elapsed() >= SETTLE)
    }
}

/// The questions of the last round without an answer, once the reply that asked them has ended.
pub fn questions(c: &Conversation) -> Vec<&V> {
    if c.streaming {
        return vec![];
    }
    let round = c.turns.iter().rposition(|t| t["role"] != "tool").map_or(0, |i| i + 1);
    c.turns[round..].iter().filter(|t| t["ask"].is_object() && t["ask"]["answer"].is_null()).collect()
}

impl State {
    /// The chat's last reply is a plan nobody has decided on.
    pub fn plan_ready(&self) -> bool {
        let c = &self.chat;
        !c.streaming
            && !self.waits(false)
            && c.edit.is_none()
            && c.turns.last().is_some_and(|t| t["plan"] == true)
            && c.asking.put_off != Some(c.turns.len() - 1)
    }
    /// A question or a plan waits above the message box.
    pub fn asks(&self) -> bool {
        !questions(&self.chat).is_empty() || self.plan_ready()
    }
    /// The mode a plan is carried out in: the one the user has switched to since, else the one before planning.
    pub fn mode_after_plan(&self) -> Mode {
        if self.chat.mode == Mode::Plan { self.chat.before_plan } else { self.chat.mode }
    }
    pub fn set_mode(&mut self, mode: Mode) {
        let c = &mut self.chat;
        if c.mode == mode {
            return;
        }
        if mode == Mode::Plan {
            c.before_plan = c.mode;
        }
        c.mode = mode;
        self.tell_mode();
        if mode != Mode::Plan {
            self.store_choice("mode", json!(mode.id()));
        }
    }
    /// The Agent keeps the chat's mode, and a reply that runs follows at its next step.
    fn tell_mode(&mut self) {
        if !self.chat.id.is_empty() {
            let route = format!("/a/v1/chats/{}", encode(&self.chat.id));
            self.call("agent:request", json!(["PATCH", route, {"mode": self.chat.mode.id()}]), |_, _| {});
        }
    }
    /// The Agent went by `theirs`; what the switch shows is what holds.
    pub(crate) fn confirm_mode(&mut self, theirs: Option<Mode>) {
        if theirs.is_some_and(|m| m != self.chat.mode) {
            self.tell_mode();
        }
    }
    pub fn next_mode(&mut self) {
        self.set_mode(self.chat.mode.next());
    }
    pub fn go_ahead(&mut self) {
        if !self.plan_ready() {
            return;
        }
        self.set_mode(self.mode_after_plan());
        // words already in the message box go along
        let draft = self.field("message").trim();
        let said = if draft.is_empty() { GO.to_owned() } else { format!("{GO}\n\n{draft}") };
        self.enqueue(false, said, None);
    }
    pub fn keep_planning(&mut self) {
        if self.plan_ready() {
            self.chat.asking.put_off = Some(self.chat.turns.len() - 1);
            self.set_mode(Mode::Plan);
            self.focus = Some("message");
        }
    }
    /// The card follows the chat's first open question.
    pub(crate) fn sync_question(&mut self) {
        let id = questions(&self.chat).first().map_or("", |t| text(&t["tool_call_id"])).to_owned();
        if self.chat.asking.id != id {
            let (put_off, keys) = (self.chat.asking.put_off, self.chat.asking.keys);
            let (since, arrived) = ((!id.is_empty()).then(Instant::now), !id.is_empty());
            self.chat.asking = Asking { id, since, arrived, put_off, keys, ..Default::default() };
        }
    }
    /// Pick answer `i`: it goes out at once, or is ticked where several may be picked.
    pub fn pick_answer(&mut self, i: usize) {
        let open = questions(&self.chat);
        let Some(ask) = open.first().map(|t| &t["ask"]).filter(|a| i < list(&a["options"]).len()) else { return };
        let several = ask["multiple"] == true;
        let a = &mut self.chat.asking;
        if !a.settled() || a.sending() {
            return;
        }
        a.at = i;
        if several {
            match a.ticked.iter().position(|t| *t == i) {
                Some(n) => {
                    a.ticked.remove(n);
                }
                None => {
                    a.ticked.push(i);
                    a.ticked.sort_unstable();
                }
            }
        } else {
            self.give_answer(vec![i]);
        }
    }
    /// Send what is ticked, or the answer the keyboard is on.
    pub fn send_answer(&mut self) {
        let a = &self.chat.asking;
        if questions(&self.chat).is_empty() || !a.settled() || a.sending() {
            return;
        }
        let picked = if a.ticked.is_empty() { vec![a.at] } else { a.ticked.clone() };
        self.give_answer(picked);
    }
    pub fn step_answer(&mut self, down: bool) {
        let n = questions(&self.chat).first().map_or(0, |t| list(&t["ask"]["options"]).len());
        if n > 0 {
            let a = &mut self.chat.asking;
            a.at = if down { (a.at + 1) % n } else { (a.at + n - 1) % n };
        }
    }
    fn give_answer(&mut self, picked: Vec<usize>) {
        if self.chat_model().is_empty() && !self.model_coming() {
            self.error = t("Choose a model in Models or start the engine before sending.").into();
            return;
        }
        self.chat.asking.picked = Some(picked);
        self.pass_answer();
    }
    /// Hand the picked answer to the Agent as soon as a model is there to go on with it.
    pub(crate) fn pass_answer(&mut self) {
        let model = self.chat_model().to_owned();
        let c = &mut self.chat;
        let Some(picked) = c.asking.picked.clone().filter(|_| !model.is_empty() && !c.asking.sent && !c.id.is_empty())
        else {
            return;
        };
        c.asking.sent = true;
        let (chat, id, mode) = (c.id.clone(), c.asking.id.clone(), c.mode);
        let mut body = json!({"answer":{"id":id,"picked":picked}});
        self.ask_of(false, model, &mut body);
        self.request("agent:request", json!(["POST", format!("/a/v1/chats/{chat}/send"), body, true]), move |s, r| {
            let Err(e) = r else {
                if s.chat.id == chat {
                    s.confirm_mode(Some(mode));
                }
                return s.load_chats();
            };
            s.error = e;
            if s.chat.id == chat && s.chat.asking.id == id {
                s.chat.asking.picked = None;
                s.chat.asking.sent = false;
            }
        });
    }
}
const GO: &str = "Go ahead with the plan.";
#[cfg(test)]
mod tests;
