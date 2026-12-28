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
                if !ui.local.asking {
                    ui.local.asking = true;
                    ui.local.remember = false;
                }
                false
            }
            OnClose::Tray => {
                ui.hide_to_tray(window);
                false
            }
            OnClose::Quit => ui.s.may_quit(),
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
        if let Some(tray) = &self.local.tray {
            tray.show(window)
        }
        cx.activate(true);
        window.activate_window();
        if event == Event::Quit && self.s.may_quit() {
            cx.quit();
            return;
        }
        self.sync(window, cx)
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
    use super::{OnClose, choice};

    #[test]
    fn a_close_asks_only_where_there_is_a_tray() {
        for picked in [OnClose::Ask, OnClose::Tray, OnClose::Quit] {
            assert_eq!(choice(true, picked), picked);
            assert_eq!(choice(false, picked), OnClose::Quit);
        }
    }
}
