//! The menu of a right click in a conversation.
use super::*;
use basalt_desktop::i18n::t;

const WIDTH: f32 = 236.;

impl Desktop {
    /// A right click acts on what is selected, or on the word under it.
    pub(in super::super) fn select_menu(&mut self, salty: bool, e: &MouseDownEvent, w: &mut Window, cx: &mut Cx) {
        let of = self.selecting[usize::from(salty)].clone();
        if of.is_empty() {
            of.take_word(e.position);
        }
        // the word it took, or everything there is
        if of.is_empty() && self.s.conv(salty).turns.is_empty() {
            return;
        }
        of.focus.focus(w, cx);
        self.select_menu = Some((salty, e.position));
        self.s.modal = Some("select-menu".into());
        self.sync(w, cx);
    }
    pub(in super::super) fn select_menu_view(&self, cx: &Cx) -> Option<impl IntoElement + use<>> {
        let (salty, at) = self.select_menu?;
        let of = self.selecting[usize::from(salty)].clone();
        let row = |id: &'static str, symbol: &'static str, title: &'static str| {
            sidebar::menu_row(symbol).debug_selector(move || id.into()).child(label(title, 14., 0xe9eaec).flex_1())
        };
        let entry = |id: &'static str, symbol, title, act: fn(&mut Desktop, bool, &mut Cx)| {
            row(id, symbol, title)
                .id(id)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |ui, _, w, cx| {
                    act(ui, salty, cx);
                    ui.s.modal = None;
                    ui.sync(w, cx);
                }))
        };
        let menu =
            col()
                .gap(px(1.))
                .when(!of.is_empty(), |d| {
                    d.child(entry("select-copy", "copy", t("Copy"), |ui, _, cx| ui.copy_selected(false, cx))).child(
                        entry("select-markdown", "code", t("Copy as Markdown"), |ui, _, cx| ui.copy_selected(true, cx)),
                    )
                })
                .child(entry("select-all", "stack", t("Select all"), |ui, salty, _| {
                    ui.selecting[usize::from(salty)].select_all()
                }));
        let menu = overlays::popover(menu, cx).w(px(WIDTH)).measure("select-menu", cx);
        let place = anchored().position(at).snap_to_window_with_margin(Edges::all(px(8.)));
        Some(deferred(place.child(menu)))
    }
}
