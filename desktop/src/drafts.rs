//! What is typed and attached in a chat and not sent yet stays with its chat: when another one is opened, and when the
//! app ends. The Agent keeps it beside the chat's own file; a chat that has not begun has a place of its own there.
use crate::{
    i18n::{tf, tm},
    state::*,
};
use serde_json::{Value as V, json};
use std::rc::Rc;

/// The place of the chat that has not begun.
const NEW: &str = "new";

#[derive(Default, Clone, PartialEq)]
struct Draft {
    text: String,
    files: Rc<Vec<V>>,
}
#[derive(Default)]
pub(crate) struct Kept {
    now: Draft,
    /// What the Agent holds.
    saved: Draft,
    /// The Agent is being given a change. The next one waits for its answer, so an older one never arrives last.
    saving: bool,
}

impl State {
    fn draft_key(&self) -> String {
        if self.chat.id.is_empty() { NEW.into() } else { self.chat.id.clone() }
    }
    /// The message changed: it is kept once the typing pauses (`keep_draft_if` with the number this answers).
    pub fn draft_typed(&mut self) -> u64 {
        self.draft_typed += 1;
        self.draft_typed
    }
    pub fn keep_draft_if(&mut self, typed: u64) {
        if self.draft_typed == typed {
            self.keep_draft();
        }
    }
    /// Keep what the open chat's composer holds; an empty one, as after sending, clears what was kept.
    pub(crate) fn keep_draft(&mut self) {
        let key = self.draft_key();
        let (message, attached) = (self.field("message"), &self.chat.files);
        let known = self.drafts.get(&key).map(|k| &k.now);
        let same_files = known.map_or(attached.is_empty(), |d| *d.files == *attached);
        if same_files && known.map_or("", |d| d.text.as_str()) == message {
            return;
        }
        let files = match known {
            Some(d) if same_files => d.files.clone(),
            _ => Rc::new(attached.clone()),
        };
        let now = Draft { text: message.to_owned(), files };
        self.drafts.entry(key.clone()).or_default().now = now;
        self.save_draft(key);
    }
    /// Give the Agent what changed. The files are sent only when they did: they can take megabytes.
    fn save_draft(&mut self, key: String) {
        let at_rest = key != NEW && key != self.chat.id && self.opening.as_ref().is_none_or(|o| o.id() != key);
        let Some(k) = self.drafts.get_mut(&key).filter(|k| !k.saving) else { return };
        if k.now == k.saved {
            // the chat's own answer brings it when it is opened again
            if at_rest {
                self.drafts.remove(&key);
            }
            return;
        }
        let mut change = json!({});
        if k.now.text != k.saved.text {
            change["text"] = json!(k.now.text);
        }
        if k.now.files != k.saved.files {
            change["files"] = json!(*k.now.files);
        }
        k.saving = true;
        let given = k.now.clone();
        let args = json!(["PUT", format!("/a/v1/chats/{}/draft", encode(&key)), change]);
        self.request("agent:request", args, move |s, r| {
            // a deleted chat has none any more
            let Some(k) = s.drafts.get_mut(&key) else { return };
            k.saving = false;
            match r {
                Ok(_) => {
                    k.saved = given;
                    s.save_draft(key);
                }
                Err(e) => s.error = tf("What you typed could not be saved. {0}", &[&tm(&e)]),
            }
        });
    }
    /// Put the draft of the chat that was just opened in its composer: the one held here, which is never older, else
    /// `read`, the Agent's.
    pub(crate) fn show_draft(&mut self, read: &V) {
        let key = self.draft_key();
        if !self.drafts.contains_key(&key) {
            let now = Draft { text: text(&read["text"]).into(), files: Rc::new(list(&read["files"]).to_vec()) };
            if now == Draft::default() {
                return;
            }
            self.drafts.insert(key.clone(), Kept { saved: now.clone(), now, saving: false });
        }
        let now = self.drafts[&key].now.clone();
        self.fields.insert("message", now.text);
        self.chat.files = now.files.to_vec();
    }
    /// The app starts, or goes to another machine: the answers still on their way are dropped, and the chat that has
    /// not begun gets its draft back.
    pub(crate) fn reread_drafts(&mut self) {
        if self.drafts.contains_key(NEW) {
            return self.show_draft(&V::Null);
        }
        self.get(&format!("/a/v1/chats/{NEW}/draft"), |s, v| {
            let untouched = s.chat.id.is_empty() && s.field("message").is_empty() && s.chat.files.is_empty();
            if untouched && !s.drafts.contains_key(NEW) {
                s.show_draft(&v);
            }
        });
    }
    /// The answers to what is being saved will not come: save it again with the next change.
    pub(crate) fn forget_saving(&mut self) {
        self.drafts.values_mut().for_each(|k| k.saving = false);
    }
    /// The chat that had not begun has: what was typed since its first message is its own.
    pub(crate) fn draft_begun(&mut self) {
        if let Some(k) = self.drafts.get_mut(NEW) {
            k.now = Draft::default();
            self.save_draft(NEW.into());
        }
        self.keep_draft();
    }
    /// The chats are deleted, and their drafts with them.
    pub(crate) fn forget_drafts(&mut self, gone: impl Fn(&str) -> bool) {
        self.drafts.retain(|id, _| !gone(id));
        if gone(&self.chat.id) {
            self.fields.remove("message");
            self.chat.files.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &mut State, message: &str) {
        s.fields.insert("message", message.into());
        let n = s.draft_typed();
        s.keep_draft_if(n);
    }
    /// The draft changes the Agent was asked to keep and has not answered: where, and what.
    fn asked(s: &State) -> Vec<(String, V)> {
        let puts = s.outbox.iter().filter(|r| r["args"][0] == "PUT");
        puts.map(|r| (text(&r["args"][1]).to_owned(), r["args"][2].clone())).collect()
    }
    fn answer(s: &mut State, route: &str, reply: V) {
        let at = s.outbox.iter().position(|r| r["args"][1] == route).unwrap_or_else(|| panic!("no {route}"));
        let id = s.outbox.remove(at)["id"].clone();
        s.receive(json!({"id":id,"reply":reply}));
    }
    fn open(s: &mut State, id: &str, draft: V) {
        s.open_chat(id.into());
        let chat = json!({"id":id,"title":id,"folder":{"id":"f"},"turns":[],"streaming":false,"seq":0,"draft":draft});
        answer(s, &format!("/a/v1/chats/{id}"), json!({"ok":true,"value":chat}));
    }
    const OK: fn() -> V = || json!({"ok":true,"value":{}});

    #[test]
    fn what_is_typed_stays_with_its_chat_when_another_one_is_opened() {
        let mut s = State::default();
        s.page = Page::Chat;
        open(&mut s, "a", V::Null);
        s.fields.insert("message", "half a thought".into());
        s.chat.files.push(json!({"name":"plan.txt","text":"one"}));
        // opened before any pause in the typing
        open(&mut s, "b", V::Null);
        assert_eq!((s.field("message"), s.chat.files.len()), ("", 0));
        let change = json!({"text":"half a thought","files":[{"name":"plan.txt","text":"one"}]});
        assert_eq!(asked(&s), [("/a/v1/chats/a/draft".into(), change)]);
        // back before the Agent answered: its older state does not win
        open(&mut s, "a", V::Null);
        assert_eq!((s.field("message"), s.chat.files.len()), ("half a thought", 1));
        // and in a later run it comes with the chat
        let mut later = State::default();
        open(&mut later, "a", json!({"text":"half a thought","files":[{"name":"plan.txt"}]}));
        assert_eq!((later.field("message"), later.chat.files.len()), ("half a thought", 1));
        assert!(asked(&later).is_empty(), "showing it changes nothing");
    }
    #[test]
    fn a_chat_that_has_not_begun_gets_its_draft_back_and_a_new_run_reads_it() {
        let mut s = State::default();
        s.page = Page::Chat;
        typed(&mut s, "new idea");
        open(&mut s, "a", V::Null);
        assert_eq!(s.field("message"), "");
        s.open_chat(String::new());
        assert_eq!(s.field("message"), "new idea");
        let mut later = State::default();
        later.reread_drafts();
        answer(&mut later, "/a/v1/chats/new/draft", json!({"ok":true,"value":{"text":"new idea","files":[]}}));
        assert_eq!(later.field("message"), "new idea");
        // an answer that comes after the first words does not replace them
        let mut fast = State::default();
        fast.reread_drafts();
        fast.fields.insert("message", "already".into());
        answer(&mut fast, "/a/v1/chats/new/draft", json!({"ok":true,"value":{"text":"new idea","files":[]}}));
        assert_eq!(fast.field("message"), "already");
    }
    #[test]
    fn one_change_at_a_time_is_saved_and_the_files_only_when_they_change() {
        let mut s = State::default();
        s.chat.id = "a".into();
        s.chat.files.push(json!({"name":"big.png","image":"data:"}));
        typed(&mut s, "one");
        typed(&mut s, "one two");
        assert_eq!(asked(&s).len(), 1, "the second waits for the first");
        answer(&mut s, "/a/v1/chats/a/draft", OK());
        assert_eq!(asked(&s), [("/a/v1/chats/a/draft".into(), json!({"text":"one two"}))]);
        answer(&mut s, "/a/v1/chats/a/draft", OK());
        assert!(asked(&s).is_empty());
        // only the last of quick keystrokes counts
        let old = s.draft_typed();
        s.fields.insert("message", "one two three".into());
        s.draft_typed();
        s.keep_draft_if(old);
        assert!(asked(&s).is_empty());
        // what could not be saved is told, stays here and goes with the next change
        typed(&mut s, "more");
        answer(&mut s, "/a/v1/chats/a/draft", json!({"ok":false,"error":"No space left"}));
        assert!(s.error.contains("No space left"));
        typed(&mut s, "more words");
        assert_eq!(asked(&s), [("/a/v1/chats/a/draft".into(), json!({"text":"more words"}))]);
    }
    #[test]
    fn a_sent_message_is_no_draft_any_more() {
        let mut s = State::default();
        s.server = json!({"state":"running"});
        s.frame = json!({"models":[{"id":"m","status":{"value":"loaded"}}]});
        s.chat.folder = json!({"id":"f"});
        typed(&mut s, "hello");
        answer(&mut s, "/a/v1/chats/new/draft", OK());
        s.send(false);
        assert_eq!(asked(&s), [("/a/v1/chats/new/draft".into(), json!({"text":""}))]);
        // typed while the chat is being made: it belongs to that chat, not to the next new one
        s.fields.insert("message", "and then".into());
        answer(&mut s, "/a/v1/chats/new/draft", OK());
        typed(&mut s, "and then");
        answer(&mut s, "/a/v1/chats/new/draft", OK());
        answer(&mut s, "/a/v1/chats", json!({"ok":true,"value":{"id":"c1","seq":0}}));
        let changes = asked(&s);
        assert!(changes.contains(&("/a/v1/chats/new/draft".into(), json!({"text":""}))), "{changes:?}");
        assert!(changes.contains(&("/a/v1/chats/c1/draft".into(), json!({"text":"and then"}))), "{changes:?}");
        s.open_chat(String::new());
        assert_eq!(s.field("message"), "");
    }
    #[test]
    fn a_deleted_chat_leaves_no_draft() {
        let mut s = State::default();
        s.page = Page::Chat;
        open(&mut s, "a", V::Null);
        s.fields.insert("message", "gone".into());
        s.forget_chats(|c| c == "a");
        assert!(asked(&s).is_empty(), "nothing is written for a chat that is gone");
        assert_eq!(s.field("message"), "");
        assert!(s.chat.id.is_empty());
    }
    #[test]
    fn another_machine_keeps_the_drafts() {
        let mut s = State::default();
        typed(&mut s, "for later");
        s.select(json!({"id":"m2","name":"box"}));
        let id = s.outbox.iter().find(|r| r["channel"] == "machines:select").unwrap()["id"].clone();
        s.receive(json!({"id":id,"reply":{"ok":true,"value":null}}));
        assert_eq!(s.field("message"), "for later");
    }
}
