//! Closing the window: quit, or keep Basalt running in the system tray, asking first unless told which.
use super::{dialog::*, shell::*, tray::Event, tray::Tray, *};
use basalt_desktop::{
    app_prefs::{AppPrefs, FILE, OnClose},
    i18n::{self, Lang, t, tf},
};
use std::path::{Path, PathBuf};

/// The app's own choices and the tray.
#[derive(Default)]
pub(super) struct Local {
    pub prefs: AppPrefs,
    path: Option<PathBuf>,
    pub tray: Option<Tray>,
    /// The question of a close is on screen.
    pub asking: bool,
    /// Its "stop asking" switch.
    remember: bool,
    /// Where the keys went before the question, and the dialog that was open then.
    before: Option<(FocusHandle, Option<String>)>,
}

/// Whoever closes the window asks this first.
pub(super) struct Closing(pub WeakEntity<Desktop>);
impl Global for Closing {}

/// What a close does: without a tray there is nothing to ask.
fn choice(tray: bool, picked: OnClose) -> OnClose {
    if tray { picked } else { OnClose::Quit }
}

pub(super) fn may_close(window: &mut Window, cx: &mut App) -> bool {
    let Some(desktop) = cx.try_global::<Closing>().map(|c| c.0.clone()) else { return true };
    let closes = desktop.update(cx, |ui, cx| {
        let free = match choice(ui.local.tray.is_some(), ui.local.prefs.on_close) {
            OnClose::Ask => {
                ui.ask_close(window, cx);
                false
            }
            OnClose::Tray => {
                ui.hide_to_tray(window);
                false
            }
            OnClose::Quit => {
                let free = ui.s.may_quit();
                if !free {
                    ui.surface(window);
                }
                free
            }
        };
        if !free {
            ui.sync(window, cx)
        }
        free
    });
    closes.unwrap_or(true)
}

/// A second start of Basalt: show the window, also from the tray.
pub(super) fn bring_forward(window: &mut Window, cx: &mut App) {
    if let Some(desktop) = cx.try_global::<Closing>().map(|c| c.0.clone()) {
        let _ = desktop.update(cx, |ui, _| {
            if let Some(tray) = &ui.local.tray {
                tray.show(window)
            }
        });
    }
    cx.activate(true);
    window.activate_window();
}

impl Desktop {
    /// Read the app's choices and set up the tray, once the window is there.
    pub(super) fn start_local(&mut self, profile: &Path, window: &mut Window, cx: &mut Cx) {
        let path = profile.join(FILE);
        match AppPrefs::load(&path) {
            Ok(prefs) => self.local.prefs = prefs,
            Err(e) => self.s.error = tf("Could not read the app settings. {0}", &[&format!("{e:#}")]),
        }
        self.local.path = Some(path);
        let (send, events) = async_channel::unbounded();
        match Tray::new(send) {
            Ok(tray) => self.local.tray = tray,
            Err(e) => self.s.error = e,
        }
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this.update_in(cx, |ui, w, cx| ui.tray_event(event, w, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn tray_event(&mut self, event: Event, window: &mut Window, cx: &mut Cx) {
        cx.activate(true);
        self.surface(window);
        if event == Event::Quit && self.s.may_quit() {
            cx.quit();
            return;
        }
        self.sync(window, cx)
    }

    /// Bring the window where it can be seen: out of the tray, or up from the taskbar.
    fn surface(&self, window: &mut Window) {
        if let Some(tray) = &self.local.tray {
            tray.show(window)
        }
        // activating presses Alt on the person's behalf, so only where it is needed
        if !window.is_window_active() {
            window.activate_window();
        }
    }

    /// Ask what closing should do. A close from the taskbar can find the window minimized.
    fn ask_close(&mut self, window: &mut Window, cx: &mut Cx) {
        if !self.local.asking {
            self.local.asking = true;
            self.local.remember = false;
            self.local.before = window.focused(cx).map(|focus| (focus, self.s.modal.clone()));
        }
        self.surface(window);
    }

    /// While the question is up the keys stay with the window itself, so none reach what is behind it. After it they
    /// go back where they were, unless another dialog has taken over.
    pub(super) fn sync_close_focus(&mut self, window: &mut Window, cx: &mut Cx) {
        if self.local.asking {
            self.focus.focus(window, cx)
        } else if let Some((focus, modal)) = self.local.before.take()
            && modal == self.s.modal
        {
            focus.focus(window, cx)
        }
    }

    /// A key pressed while the question is up: Escape takes the question back, the quit shortcut quits, and the rest
    /// do nothing here; Alt and system shortcuts still reach the system. False when there is no question.
    pub(super) fn close_question_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Cx) -> bool {
        if !self.local.asking {
            return false;
        }
        let m = e.keystroke.modifiers;
        match e.keystroke.key.as_str() {
            "escape" => self.back(),
            "q" if quits(&m) => {
                self.local.asking = false;
                if self.s.may_quit() {
                    cx.quit();
                    return true;
                }
            }
            _ => {
                if !m.alt && !m.platform {
                    cx.stop_propagation();
                }
                return true;
            }
        }
        cx.stop_propagation();
        self.sync(window, cx);
        true
    }

    fn hide_to_tray(&mut self, window: &Window) {
        if let Some(tray) = &self.local.tray
            && let Err(e) = tray.hide(window)
        {
            self.s.error = e;
        }
    }

    fn save_local(&mut self) {
        if let Some(path) = &self.local.path
            && let Err(e) = self.local.prefs.save(path)
        {
            self.s.error = tf("Could not save the app settings. {0}", &[&format!("{e:#}")]);
        }
    }

    pub(super) fn set_on_close(&mut self, on_close: OnClose) {
        self.local.prefs.on_close = on_close;
        self.save_local();
    }

    pub(super) fn set_language(&mut self, language: Lang, cx: &mut Cx) {
        self.local.prefs.language = language;
        i18n::set(language);
        self.save_local();
        self.set_placeholders(cx);
    }

    /// The answer to the question of a close.
    fn answer_close(&mut self, picked: OnClose, window: &mut Window, cx: &mut Cx) {
        self.local.asking = false;
        if self.local.remember && picked != OnClose::Ask {
            self.set_on_close(picked);
        }
        match picked {
            OnClose::Tray => self.hide_to_tray(window),
            OnClose::Quit => {
                if self.s.may_quit() {
                    cx.quit();
                    return;
                }
            }
            OnClose::Ask => {}
        }
        self.sync(window, cx)
    }

    pub(super) fn close_question(&self, cx: &Cx) -> Div {
        let answer = |id: &'static str, button: Div, picked: OnClose| {
            button
                .measure(id, cx)
                .id(id)
                .cursor_pointer()
                .on_click(cx.listener(move |ui, _, w, cx| ui.answer_close(picked, w, cx)))
        };
        let remember = row()
            .measure("close-remember", cx)
            .id("close-remember")
            .cursor_pointer()
            .gap(px(12.))
            .mt(px(6.))
            .child(toggle_switch(self.local.remember, false))
            .child(label(t("Remember my choice and stop asking"), 14., FG))
            .on_click(cx.listener(|ui, _, _, cx| {
                ui.local.remember = !ui.local.remember;
                cx.notify()
            }));
        let body = dialog_body()
            .child(dialog_heading(t("Close Basalt?")))
            .child(dialog_summary(t(
                "Keep Basalt running in the system tray, or quit it? Quitting stops what it runs on this computer.",
            )))
            .child(remember)
            .child(label(t("You can change this in Settings, General."), 13., SOFT));
        let footer = dialog_actions()
            .child(answer("close-cancel", dialog_cancel(), OnClose::Ask))
            .child(answer("close-quit", dialog_cancel_style(t("Quit")), OnClose::Quit))
            .child(answer("close-tray", dialog_accept(t("Minimize to tray")), OnClose::Tray));
        action_dialog(prompt_card().measure("close-card", cx), body, footer, cx)
    }
}

#[cfg(test)]
mod tests {
    // Not the glob: `gpui::*` would bring its own `test` attribute.
    use super::{super::Desktop, super::Page, super::json, super::window_tests::window, OnClose, choice};
    /// Where the Agent's settings are read and saved.
    const ROUTE: &str = "/a/v1/settings";
    use gpui::{Entity, TestAppContext, VisualTestContext, px, size};

    #[test]
    fn a_close_asks_only_where_there_is_a_tray() {
        for picked in [OnClose::Ask, OnClose::Tray, OnClose::Quit] {
            assert_eq!(choice(true, picked), picked);
            assert_eq!(choice(false, picked), OnClose::Quit);
        }
    }

    /// Put the window in front, as it is when someone closes it: only there is a lost focus reported.
    fn front(win: &mut VisualTestContext) {
        win.update(|w, _| w.activate_window());
        win.run_until_parked();
    }
    fn click(win: &mut VisualTestContext, what: &'static str) {
        let at = win.debug_bounds(what).unwrap_or_else(|| panic!("no {what}")).center();
        win.simulate_click(at, Default::default());
        win.run_until_parked();
    }
    /// A chat that can send, with the cursor in its message box.
    fn chat(cx: &mut TestAppContext) -> (Entity<Desktop>, &mut VisualTestContext) {
        let (view, win) = window(cx, Page::Chat);
        win.update(|w, app| {
            view.update(app, |ui, cx| {
                ui.s.server = json!({"state":"running"});
                ui.s.frame = json!({"models":[{"id":"m","status":{"value":"loaded"}}]});
                ui.s.chat.id = "c".into();
                ui.s.chat.folder = json!({"id":"f","name":"demo","path":"/work/demo"});
                ui.s.focus = Some("message");
                ui.sync(w, cx)
            })
        });
        win.run_until_parked();
        front(win);
        (view, win)
    }
    /// What `may_close` does where there is a tray and nothing was picked yet.
    fn ask(view: &Entity<Desktop>, win: &mut VisualTestContext) {
        win.update(|w, app| {
            view.update(app, |ui, cx| {
                ui.ask_close(w, cx);
                ui.sync(w, cx);
                ui.s.outbox.clear();
            })
        });
        win.run_until_parked();
    }

    #[gpui::test]
    fn the_question_keeps_the_keys_from_what_is_behind_it(cx: &mut TestAppContext) {
        let (view, win) = chat(cx);
        win.simulate_keystrokes("h i");
        ask(&view, win);
        win.simulate_keystrokes("x enter");
        let sends = |app: &gpui::App| {
            let outbox = &view.read(app).s.outbox;
            outbox.iter().filter(|r| r["args"][1] == "/a/v1/chats/c/send").count()
        };
        win.update(|_, app| {
            let ui = view.read(app);
            assert!(ui.local.asking, "Enter does not answer it");
            assert_eq!((ui.s.field("message"), sends(app)), ("hi", 0));
        });
        win.simulate_keystrokes("escape");
        win.update(|_, app| assert!(!view.read(app).local.asking));
        // the keys are back in the message box
        win.simulate_keystrokes("enter");
        win.update(|_, app| assert_eq!(sends(app), 1));
    }

    #[gpui::test]
    fn enter_does_not_go_on_from_a_setup_page_under_the_question(cx: &mut TestAppContext) {
        let (view, win) = window(cx, Page::Ssh);
        ask(&view, win);
        win.simulate_keystrokes("enter");
        win.update(|_, app| assert_eq!(view.read(app).s.error, ""));
    }

    #[gpui::test]
    fn a_card_that_arrives_under_the_question_takes_the_keys_after_it(cx: &mut TestAppContext) {
        let (view, win) = chat(cx);
        ask(&view, win);
        let turns = json!([{"role":"user","content":"go"},
            {"role":"assistant","content":"","tool_calls":[{"id":"q","function":{"name":"ask","arguments":"{}"}}]},
            {"role":"tool","tool_call_id":"q","content":"","ask":{"question":"Which?","options":["A","B"],"multiple":false}}]);
        win.update(|w, app| {
            view.update(app, |ui, cx| {
                ui.s.agent_event(&json!({"type":"turns","chat":"c","from":0,"len":3,"turns":turns}));
                ui.sync(w, cx)
            })
        });
        win.run_until_parked();
        win.simulate_keystrokes("escape");
        win.update(|w, app| assert!(view.read(app).ask_focus.is_focused(w)));
    }

    #[gpui::test]
    fn the_question_saves_no_half_typed_setting(cx: &mut TestAppContext) {
        let (view, win) = window(cx, Page::Chat);
        win.update(|w, app| {
            view.update(app, |ui, cx| {
                ui.s.cache.insert(ROUTE.into(), json!({"tool_rounds":50,"subagent_rounds":20,"system_prompt":""}));
                ui.s.modal = Some("agent-settings".into());
                ui.s.edit_agent("tool_rounds");
                ui.sync(w, cx)
            })
        });
        front(win);
        win.simulate_keystrokes("end backspace");
        win.update(|_, app| assert_eq!(view.read(app).s.field("agent-rounds"), "5"));
        ask(&view, win);
        win.update(|_, app| {
            let s = &view.read(app).s;
            assert_eq!(s.modal.as_deref(), Some("agent-edit"));
            assert!(s.outbox.iter().all(|r| r["args"][1] != ROUTE), "{:?}", s.outbox);
        });
    }

    #[gpui::test]
    fn the_question_saves_no_half_typed_number(cx: &mut TestAppContext) {
        let (view, win) = window(cx, Page::Settings);
        win.simulate_resize(size(px(1280.), px(800.)));
        win.update(|w, app| {
            view.update(app, |ui, cx| {
                ui.s.cache.insert("/m/v1/settings".into(), json!({"engine_keep":3}));
                ui.sync(w, cx)
            })
        });
        win.run_until_parked();
        front(win);
        click(win, "settings-hardware");
        click(win, "tab-Versions");
        click(win, "settings-keep");
        win.simulate_keystrokes("end backspace 1");
        win.update(|_, app| assert_eq!(view.read(app).s.field("settings-keep"), "1"));
        ask(&view, win);
        win.update(|_, app| {
            let outbox = &view.read(app).s.outbox;
            assert!(outbox.iter().all(|r| r["args"][1] != "/m/v1/settings"), "{outbox:?}");
        });
    }

    #[gpui::test]
    fn answering_the_question_leaves_the_dialog_behind_it_open(cx: &mut TestAppContext) {
        let (view, win) = window(cx, Page::Chat);
        win.update(|w, app| {
            view.update(app, |ui, cx| {
                ui.s.modal = Some("agent-settings".into());
                ui.sync(w, cx)
            })
        });
        win.run_until_parked();
        ask(&view, win);
        click(win, "close-remember");
        click(win, "close-cancel");
        win.update(|_, app| {
            let ui = view.read(app);
            assert!(!ui.local.asking);
            assert_eq!(ui.s.modal.as_deref(), Some("agent-settings"));
        });
    }

    #[gpui::test]
    fn the_question_brings_the_window_to_the_front(cx: &mut TestAppContext) {
        let (view, win) = chat(cx);
        win.deactivate_window();
        win.run_until_parked();
        win.update(|w, _| assert!(!w.is_window_active()));
        ask(&view, win);
        win.update(|w, _| assert!(w.is_window_active()));
    }
}
