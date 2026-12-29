use super::*;
use Page::*;
use basalt_desktop::checks::Blocker;
use basalt_desktop::i18n::{t, tf, tm};
fn client() -> &'static str {
    if cfg!(target_os = "macos") { "Mac" } else { "PC" }
}
fn link(cx: &Cx, s: &'static str, a: impl Fn(&mut State) + 'static) -> Stateful<Div> {
    action(cx, s, div().py(px(10.)).child(shell::underlined_label(s, 15., SECOND)), a)
}
/// The OS keychain is locked or could not be read. The error shows as one short line, and Try again (on Linux after
/// opening the keyring prompt once more) repeats the page's work.
fn keyring(s: &State) -> bool {
    s.keyring_locked()
}
fn again(s: &State, action: fn(&mut State)) -> fn(&mut State) {
    if s.keyring_locked() { State::retry_keyring } else { action }
}
/// Where this OS keeps the pairing keys, for the keychain screens.
fn keychain() -> &'static str {
    if cfg!(target_os = "macos") {
        t("this Mac's login keychain")
    } else if cfg!(windows) {
        t("Credential Manager")
    } else {
        t("this PC's keyring")
    }
}
fn machine_name(m: &V) -> String {
    if m["kind"] == "local" { t("this PC").into() } else { format!("“{}”", text(&m["name"])) }
}
fn primary(cx: &Cx, s: impl Into<SharedString>, a: impl Fn(&mut State) + 'static) -> Stateful<Div> {
    action(cx, "primary", primary_face(s).hover(|d| d.bg(rgb(0xff8a52))), a)
}
fn primary_face(s: impl Into<SharedString>) -> Div {
    row()
        .h(px(46.))
        .px(px(22.))
        .rounded(px(8.))
        .bg(rgb(ACCENT))
        .child(label(s, 15., BG).font_weight(FontWeight::MEDIUM))
}
struct Layout {
    w: f32,
    h: f32,
}
impl Layout {
    fn intro(&self, title: impl Into<SharedString>, lede: impl Into<SharedString>) -> Div {
        let sz = (self.w * 0.036).min(self.h * 0.062).clamp(28., 44.);
        let body = (self.h * 0.022).clamp(16., 18.);
        col()
            .w_full()
            .child(
                label(title, sz, FG)
                    .font_family("BasaltDisplay")
                    .line_height(px(sz * 1.06))
                    .mb(px((self.h * 0.02).clamp(10., 18.))),
            )
            .child(label(lede, body, 0xaab3ba).max_w(px(body * 32.)).mb(px((self.h * 0.036).clamp(16., 32.))))
    }
    /// A wait with nothing to choose yet: the hex loader beside a short title, and one sentence under it.
    fn waiting(&self, title: &'static str, detail: &'static str) -> Div {
        let size = (self.w * 0.026).clamp(22., 30.);
        col()
            .w_full()
            .child(
                row()
                    .gap(px(14.))
                    .mb(px((self.h * 0.02).clamp(10., 18.)))
                    .child(steps::loading())
                    .child(label(title, size, FG).font_family("BasaltDisplay").line_height(px(size * 1.06))),
            )
            .child(label(detail, (self.h * 0.022).clamp(16., 18.), 0xaab3ba))
    }
    fn loading(&self, note: String, detail: &'static str) -> Div {
        let size = (self.w * 0.026).clamp(22., 30.);
        let block = |w, h| div().w(px(w)).max_w_full().h(px(h)).rounded(px(4.)).bg(rgb(LINE));
        let skeleton = card()
            .debug_selector(|| "model-skeleton".into())
            .px(px(24.))
            .py(px((self.h * 0.028).clamp(14., 22.)))
            .child(col().min_w_0().gap(px(10.)).child(block(176., 20.)).child(block(256., 14.)))
            .child(block(80., 26.));
        col()
            .w_full()
            .child(
                row()
                    .gap(px(14.))
                    .mb(px((self.h * 0.02).clamp(10., 18.)))
                    .child(steps::loading())
                    .child(label(note, size, FG).font_family("BasaltDisplay").line_height(px(size * 1.06))),
            )
            .child(label(detail, (self.h * 0.022).clamp(16., 18.), 0xaab3ba).mb(px((self.h * 0.036).clamp(16., 32.))))
            .child(skeleton)
            .child(self.actions().child(primary_face(t("Get started")).opacity(0.45)))
    }
    fn option(
        &self,
        cx: &Cx,
        id: usize,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        off: bool,
        a: impl Fn(&mut State) + 'static,
    ) -> Stateful<Div> {
        action(
            cx,
            ("choice", id),
            card()
                .group("choice")
                .px(px(18.))
                .py(px((self.h * 0.019).clamp(10., 16.)))
                .when(!off, |d| d.hover(|d| d.bg(rgba(0xff7a3d0d)).border_color(rgba(0xff7a3d73))))
                .when(off, |d| d.opacity(0.6))
                .child(
                    col()
                        .min_w_0()
                        .gap(px(2.))
                        .child(label(title, 16., FG).font_weight(FontWeight::SEMIBOLD))
                        .child(label(detail, 14., SECOND)),
                )
                .when(!off, |d| d.child(label("→", 18., MUTED).group_hover("choice", |d| d.text_color(rgb(ACCENT))))),
            a,
        )
    }
    fn actions(&self) -> Div {
        row().flex_wrap().gap(px(20.)).mt(px((self.h * 0.034).clamp(16., 28.)))
    }
}

impl Desktop {
    fn content(&self, l: &Layout, cx: &Cx) -> Div {
        let s = &self.s;
        let setup = &s.setup;
        let name = if matches!(s.page, Paired | Install) && setup.paired.is_object() {
            text(&setup.paired["name"])
        } else {
            &setup.name
        };
        let form = |d: Div, button, back| {
            let back = link(cx, t("Back"), move |s| s.go(back));
            d.child(l.actions().child(primary(cx, button, State::advance)).child(back))
        };
        let field = |k, title: &'static str| {
            col().gap(px(6.)).mb(px(14.)).max_w(px(440.)).child(label(title, 14., SECOND)).child(self.field(k))
        };
        let ssh = || {
            l.intro(t("Set up Basalt on a computer over SSH."),tf("Basalt signs in with your SSH keys, installs itself on that computer and pairs with this {0}. No pairing code needed.",&[&client()]))
        };
        match s.page {
            Machines => self.machines(l, cx),
            Address => {
                let d = l.intro(
                    t("Connect by address."),
                    t("For a computer that isn't on this network, or doesn't show up."),
                );
                form(d.child(field("address", t("Address"))), t("Continue"), Machines)
            }
            Ssh => {
                let d = ssh()
                    .child(field("target", t("SSH target")))
                    .child(field("options", t("SSH options, if you need any")));
                form(d, t("Install and connect"), Machines)
            }
            Pair => {
                let d=l.intro(tf("Enter the code from {0}.",&[&name]),
                    t("On that computer, run basalt-manager pair and type the code it prints. Or pair over SSH, which needs no code."));
                let codes = row().gap(px(10.)).children(CODES.iter().enumerate().map(|(i, k)| {
                    row()
                        .gap(px(10.))
                        .when(i > 0, |d| d.child(label("–", 16., MUTED)))
                        .child(div().w(px(92.)).child(self.field(k)))
                }));
                form(
                    d.child(codes),
                    if setup.busy { t("Connecting") } else { t("Connect") },
                    if setup.manual { Address } else { Machines },
                )
            }
            Paired => {
                let title = tf("Paired with “{0}”.", &[&name]);
                let lead = tf(
                    "This {0} and “{1}” trust each other now. Next, Basalt checks what that computer can run.",
                    &[&client(), &name],
                );
                l.intro(title, lead).child(l.actions().child(primary(cx, t("Continue"), State::advance)))
            }
            Install => {
                let done = setup.paired.is_object();
                let header = if done {
                    l.intro(
                        t("Basalt is installed."),
                        tf("Basalt is installed on “{0}” and paired with this {1}.", &[&name, &client()]),
                    )
                } else {
                    ssh()
                };
                let retry = again(s, State::install);
                let actions = l
                    .actions()
                    .when(setup.busy, |d| d.child(steps::installing()))
                    .when(done, |d| d.child(primary(cx, t("Continue"), State::advance)))
                    .when(!setup.busy && !done, |d| {
                        d.child(primary(cx, t("Try again"), retry)).child(link(cx, t("Change the SSH target"), |s| {
                            s.go(Ssh);
                            s.focus = Some("target")
                        }))
                    })
                    .when(!done, |d| d.child(link(cx, t("Back"), |s| s.go(Machines))));
                // A step's name stays English in the state, where the host's reports are matched to it.
                let shown = setup.steps.iter().map(|step| {
                    let mut step = step.clone();
                    let name = tm(text(&step["step"])).into_owned();
                    step["step"] = name.into();
                    step
                });
                let shown = shown.collect::<Vec<_>>();
                header.child(steps::checklist(&shown)).child(actions.debug_selector(|| "install-actions".into()))
            }
            StillOpen => l
                .intro(
                    t("Basalt is still open."),
                    t("It has not closed yet and does not answer. Wait a minute, then start Basalt again."),
                )
                .child(
                    l.actions().child(
                        primary_face(t("Close"))
                            .id("still-open-close")
                            .debug_selector(|| "still-open-close".into())
                            .cursor_pointer()
                            .hover(|d| d.bg(rgb(0xff8a52)))
                            .on_click(|_, _, cx| cx.quit()),
                    ),
                ),
            Repair => {
                let m = s.machine.clone();
                let id = text(&m["id"]).to_owned();
                let lead = tf(
                    "The pairing key is gone from {0}, or this machine no longer accepts it. Pair again, or remove it from your list.",
                    &[&keychain()],
                );
                l.intro(tf("Pair {0} again.", &[&machine_name(&m)]), lead).child(
                    l.actions()
                        .debug_selector(|| "repair-actions".into())
                        .child(
                            primary(cx, t("Pair again"), move |s| s.repair(&m)).debug_selector(|| "repair-pair".into()),
                        )
                        .child(
                            link(cx, t("Remove this machine"), move |s| s.forget_machine(&id))
                                .debug_selector(|| "repair-remove".into()),
                        )
                        .child(link(cx, t("Other machines"), |s| s.go(Machines))),
                )
            }
            Checking if keyring(s) => {
                let title = if cfg!(target_os = "macos") {
                    t("Basalt can't access your keychain.")
                } else if cfg!(windows) {
                    t("Credential Manager can't be read.")
                } else {
                    t("Unlock or set up your keyring.")
                };
                let lead = if s.data("pairing-here") == true {
                    tf("Basalt needs {0} to save the pairing key.", &[&keychain()])
                } else if s.machine["kind"] == "local" {
                    tf("Basalt keeps the pairing key in {0}.", &[&keychain()])
                } else {
                    tf("Basalt keeps the pairing key for {0} in {1}.", &[&machine_name(&s.machine), &keychain()])
                };
                let lead = if cfg!(target_os = "macos") {
                    tf("{0} Click Try again and allow access.", &[&lead])
                } else {
                    lead
                };
                l.intro(title, lead).child(
                    l.actions().child(primary(cx, t("Try again"), State::retry_keyring)).child(link(
                        cx,
                        t("Back"),
                        |s| s.go(Machines),
                    )),
                )
            }
            Checking => {
                if let Some(stage @ ("blocked" | "busy" | "updating")) = s.manager_updating() {
                    let back = link(cx, t("Back"), |s| s.go(Machines));
                    if stage == "blocked" && s.data("stopping-for-update") != true {
                        return l
                            .intro(
                                t("Update required"),
                                t("The engine is running. Basalt will update the Manager when the engine stops."),
                            )
                            .child(
                                l.actions()
                                    .child(primary(cx, t("Stop engine"), State::ask_stop_for_update))
                                    .child(back),
                            );
                    }
                    let (title, detail) = match stage {
                        "blocked" => (t("Stopping engine"), t("The update starts when the engine stops.")),
                        "busy" => (t("Machine busy"), t("The update starts when the machine is idle.")),
                        _ => (t("Updating Manager"), t("Basalt continues when the update finishes.")),
                    };
                    return l.waiting(title, detail).child(l.actions().child(back));
                }
                let local = s.data("pairing-here") == true;
                let note = if local || s.machine.is_null() && s.gpu_here {
                    t("Setting up this PC.").into()
                } else if setup.machine.is_null() {
                    t("Reading the machine.").into()
                } else {
                    tf("Finding the fastest model for your {0}.", &[&setup.card()])
                };
                if !s.error.is_empty() {
                    let retry = again(s, if local { State::local } else { State::inspect_machine });
                    return l.intro(note, "").child(l.actions().child(link(cx, t("Try again"), retry)).child(link(
                        cx,
                        t("Back"),
                        |s| s.go(Machines),
                    )));
                }
                let detail = if local && cfg!(target_os = "linux") {
                    t("Your keyring may ask you to unlock or set it up so Basalt can save this PC’s pairing key.")
                } else {
                    t("Checking the hardware and installed models.")
                };
                l.loading(note, detail)
            }
            Welcome | Choose => self.recommendation(l, cx),
            Progress => self.progress(l, cx),
            Ready => {
                let size = (l.w * 0.074).min(l.h * 0.14).clamp(44., 96.);
                let rate = label(format!("{:.0} tok/s", setup.demo.rate), size, FG)
                    .line_height(px(size * 1.06))
                    .mb(px((l.h * 0.026).clamp(12., 26.)));
                let demo = card()
                    .flex_col()
                    .items_start()
                    .justify_start()
                    .overflow_hidden()
                    .h(px((l.h * 0.34).clamp(150., 260.)))
                    .py(px((l.h * 0.026).clamp(14., 22.)))
                    .px(px(24.))
                    .child(label(ASK, 15., SECOND).mb(px(12.)))
                    .child(label(setup.demo.output.clone(), 17., 0xd6dbdf).line_height(px(27.2)));
                let actions = l
                    .actions()
                    .child(primary(cx, t("Start chatting"), State::advance))
                    .when(!setup.demo.active, |d| d.child(link(cx, t("Run it again"), State::demo)))
                    .when(setup.demo.active, |d| d.child(label(t("Run it again"), 15., MUTED)));
                let model = s.catalog(text(&setup.progress["model"]))["name"]
                    .as_str()
                    .or(setup.progress["model"].as_str())
                    .unwrap_or_else(|| s.model());
                col()
                    .child(label(tf("{0} is ready on {1}", &[&model, &s.location()]), 14., SECOND))
                    .child(rate.font_family("BasaltDisplay"))
                    .child(demo)
                    .child(actions)
            }
            _ => unreachable!(),
        }
    }
    pub fn welcome(&self, window: &mut Window, cx: &Cx) -> Div {
        let mut size = window.viewport_size();
        if cfg!(windows) || linux_csd(window) {
            size.height -= px(caption::STRIP_HEIGHT);
        }
        let l = Layout { w: size.width.into(), h: size.height.into() };
        let cover = (l.w / 1600.).max(l.h / 900.);
        let wide = self.s.page == Choose && list(&self.s.setup.choices["setups"]).len() > 4;
        let fade = |left: f32, width: f32, alpha: u32, beta: u32| {
            div().absolute().top_0().left(relative(left)).w(relative(width)).h_full().bg(linear_gradient(
                90.,
                linear_color_stop(rgba((BG << 8) | alpha), 0.),
                linear_color_stop(rgba((BG << 8) | beta), 1.),
            ))
        };
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(BG))
            .font_family("Geist")
            .text_color(rgb(FG))
            .child(img(self.art.clone()).absolute().right_0().bottom_0().w(px(1600. * cover)).h(px(900. * cover)))
            .child(fade(0., 0.38, 255, 230))
            .child(fade(0.38, 0.4, 230, 38))
            .child(fade(0.78, 0.22, 38, 38))
            .child(
                row()
                    .id("onboarding")
                    .overflow_y_scroll()
                    .size_full()
                    .pt(px(52.))
                    .px(px((l.w * 0.07).clamp(24., 96.)))
                    .pb(px((l.h * 0.04).clamp(12., 40.)))
                    .child(
                        col()
                            .w_full()
                            .max_w(px(if wide || self.s.page == Ready { 820. } else { 700. }))
                            .flex_none()
                            .child(self.content(&l, cx))
                            .when(!self.s.error.is_empty() && !keyring(&self.s), |d| {
                                d.child(
                                    label(tm(&self.s.error).into_owned(), 15., 0xff9b78)
                                        .mt(px(18.))
                                        .debug_selector(|| "setup-error".into()),
                                )
                            })
                            .when(keyring(&self.s), |d| d.child(self.keyring_error(cx))),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(52.))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move()),
            )
            .when(self.s.modal.as_deref() == Some("update-stop"), |d| {
                d.child(
                    DialogPrompt::new(
                        t("Stop the engine?"),
                        t("This interrupts active requests and unloads all models on this machine."),
                        t("Stop"),
                        State::stop_for_update,
                    )
                    .destructive()
                    .show(&self.s, cx),
                )
            })
    }
    /// The keychain line. Checking and Install have Try again among their actions; elsewhere it follows the line.
    fn keyring_error(&self, cx: &Cx) -> Div {
        row()
            .gap(px(20.))
            .mt(px(18.))
            .child(label(tm(&self.s.error).into_owned(), 15., 0xff9b78).debug_selector(|| "setup-error".into()))
            .when(!matches!(self.s.page, Checking | Install), |d| {
                d.child(link(cx, t("Try again"), State::retry_keyring).mt(px(-10.)).mb(px(-10.)))
            })
    }
    fn machines(&self, l: &Layout, cx: &Cx) -> Div {
        let s = &self.s;
        let setup = &s.setup;
        let mut cards = col().gap(px(8.));
        let mut count = 0;
        for m in list(&s.machines).iter().filter(|m| m["kind"] != "local") {
            let v = m.clone();
            count += 1;
            cards = cards.child(l.option(
                cx,
                count,
                text(&m["name"]).to_owned(),
                format!(
                    "{} · {}",
                    if m["needsPairing"] == true { t("Pair again") } else { t("Paired") },
                    if m["kind"] == "ssh" {
                        format!("ssh {}", text(&m["sshTarget"]))
                    } else {
                        text(&m["host"]).to_owned()
                    }
                ),
                false,
                move |s| if v["needsPairing"] != true { s.select(v.clone()) } else { s.repair(&v) },
            ));
        }
        let mut fresh = false;
        for m in list(&setup.found)
            .iter()
            .filter(|m| !list(&s.machines).iter().any(|p| p["fingerprint"] == m["fingerprint"]))
        {
            let v = m.clone();
            count += 1;
            fresh = true;
            let gpus = list(&m["gpus"]).iter().map(text).collect::<Vec<_>>().join(t(" and "));
            let detail =
                [gpus.as_str(), text(&m["host"])].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
            cards = cards.child(l.option(cx, count, text(&m["name"]).to_owned(), detail, false, move |s| s.found(&v)));
        }
        l.intro(
            t("Connect to the computer with your NVIDIA GPU."),
            tf("Basalt runs on NVIDIA GPUs, so this {0} drives one on your network. Pick it below.", &[&client()]),
        )
        .child(label(t("On your network"), 14., SECOND).mb(px(10.)))
        .child(cards.child(l.option(
            cx,
            0,
            t("Connect over SSH"),
            t("With your keys. Basalt is installed there if it is missing"),
            false,
            |s| s.go(Ssh),
        )))
        .when(setup.searching || !fresh, |d| {
            d.child(
                label(
                    if setup.searching {
                        t("Looking for computers on your network.")
                    } else {
                        t("No computer with Basalt found on your network yet.")
                    },
                    14.,
                    MUTED,
                )
                .mt(px(16.)),
            )
        })
        .child(
            row()
                .mt(px(10.))
                .gap(px(24.))
                .child(link(cx, t("Connect by address"), |s| s.go(Address)))
                .when(!setup.searching, |d| d.child(link(cx, t("Look again"), |s| s.go(Machines))))
                .when(setup.return_page.is_some(), |d| d.child(link(cx, t("Back"), State::leave_machines))),
        )
    }
    fn recommendation(&self, l: &Layout, cx: &Cx) -> Div {
        let s = &self.s;
        let setup = &s.setup;
        let choices = list(&setup.choices["setups"]);
        let other = if setup.busy || (!setup.ready && s.error.is_empty()) {
            label(t("Set up without a model"), 15., MUTED).into_any_element()
        } else {
            link(cx, t("Set up without a model"), |s| s.start_setup(true)).into_any_element()
        };
        if s.page == Welcome
            && let Some(block) = s.blocker()
        {
            let again = link(cx, t("Check again"), State::inspect_machine);
            let change = primary(cx, t("Connect to another computer"), |s| s.go(Machines));
            let elsewhere = link(cx, t("Connect to another computer"), |s| s.go(Machines));
            let name = if s.machine["kind"] == "local" { t("This PC").into() } else { format!("“{}”", s.name()) };
            return match block {
                Blocker::NoGpu => l
                    .intro(
                        tf("{0} has no NVIDIA GPU.", &[&name]),
                        t("Basalt runs on NVIDIA GPUs. Connect to a computer that has one."),
                    )
                    .child(l.actions().child(change)),
                Blocker::Machine(message) => l
                    .intro(tf("Basalt cannot run on {0} yet.", &[&name]), message)
                    .child(l.actions().child(change).child(again)),
                Blocker::Driver { loops, installed, need } => {
                    let title = if loops {
                        t("This NVIDIA driver makes every reply loop.")
                    } else {
                        t("The NVIDIA driver is too old.")
                    };
                    let action = label(t("Get the driver from nvidia.com"), 15., ACCENT)
                        .id("driver")
                        .cursor_pointer()
                        .on_click(|_, _, cx| cx.open_url("https://www.nvidia.com/en-us/drivers/"));
                    let lead = tf("{0} has driver {1} and Basalt needs {2}.", &[&name, &installed, &need]);
                    l.intro(title, lead).child(l.actions().child(action).child(again).child(elsewhere))
                }
                Blocker::Storage { dir, available, required } => {
                    let lead = tf(
                        "The model goes to {0}, which has {1} free and needs {2}. Free some space, or choose a smaller model.",
                        &[&dir, &available, &required],
                    );
                    l.intro(t("There is not enough disk space."), lead).child(
                        l.actions()
                            .child(again)
                            .child(link(cx, t("Choose another model"), |s| s.go(Choose)))
                            .child(elsewhere),
                    )
                }
            };
        }
        let multiple = list(&setup.machine["gpus"]).len() > 1;
        let in_use = setup.in_use_gib().map(|held| {
            (
                tf("Your {0} is in use.", &[&setup.card()]),
                tf("Other programs hold {0} GB of its memory. Close them, then check again.", &[&held]),
            )
        });
        if s.page == Welcome
            && let Some((title, lead)) = in_use
        {
            return l.intro(title, lead).child(
                l.actions()
                    .child(primary(cx, t("Check again"), State::inspect_machine))
                    .child(link(cx, t("See the models"), |s| s.go(Choose)))
                    .child(other)
                    .child(link(cx, t("Connect to another computer"), |s| s.go(Machines))),
            );
        }
        if choices.is_empty() || (s.page == Welcome && setup.choice()["fit"] == "no") {
            return l
                .intro(
                    if multiple {
                        t("No single-card setup fits yet.").to_string()
                    } else {
                        tf("No measured model fits “{0}” yet.", &[&s.name()])
                    },
                    if multiple {
                        t("Set up without a model, then check multi-GPU plans in Models.")
                    } else {
                        t("Another computer with a bigger card can run a model for this one.")
                    },
                )
                .child(
                    l.actions()
                        .when(!choices.is_empty(), |d| d.child(primary(cx, t("See the models"), |s| s.go(Choose))))
                        .child(other)
                        .child(link(cx, t("Connect to another computer"), |s| s.go(Machines))),
                );
        }
        let model = |v: &V| {
            let id = text(&v["model"]);
            s.catalog(id)["name"].as_str().unwrap_or(id).to_string()
        };
        if s.page == Choose {
            let mut options = choices.iter().enumerate().collect::<Vec<_>>();
            options.sort_by(|(_, a), (_, b)| {
                (a["fit"] == "no")
                    .cmp(&(b["fit"] == "no"))
                    .then_with(|| number(&b["speed_tps"]).total_cmp(&number(&a["speed_tps"])))
                    .then_with(|| (b["recommended"] == true).cmp(&(a["recommended"] == true)))
            });
            let columns = if options.len() > 4 { 2 } else { 1 };
            let rows = options.chunks(columns).map(|pair| {
                div()
                    .flex()
                    .w_full()
                    .gap(px(8.))
                    .children(pair.iter().map(|&(i, v)| {
                        let mut detail = vec![];
                        if let Some(held) = v["in_use_gib"].as_u64() {
                            detail.push(tf("No room now. Other programs hold {0} GB of the GPU.", &[&held]))
                        } else if v["fit"] == "no" {
                            let scope = if multiple { t("Too large for one GPU") } else { t("Does not fit") };
                            detail.push(tf("{0}. {1}", &[&scope, &tm(text(&v["fit_note"]))]))
                        } else {
                            if let Some(n) = v["speed_tps"].as_f64() {
                                detail.push(tf("up to {0} tok/s", &[&n]))
                            }
                            if let Some(n) = v["pack_gib"].as_f64() {
                                detail.push(bytes(n * 1073741824.))
                            }
                            if v["fit"] == "ram" {
                                detail.push(t("experts in RAM").into())
                            }
                        }
                        let mut title = model(v);
                        if text(&v["title"]).contains("peer expert tier") {
                            title.push_str(t(" with a second card"))
                        }
                        let off = v["fit"] == "no";
                        div()
                            .flex_1()
                            .min_w_0()
                            .debug_selector(move || format!("choice-{i}"))
                            .child(l.option(cx, i, title, detail.join(" · "), off, move |s| s.choose(i)).h_full())
                    }))
                    .when(pair.len() < columns, |d| d.child(div().flex_1().min_w_0()))
            });
            let lead = if multiple {
                t("Estimates are for one GPU. Check multi-GPU fits in Models after setup.")
            } else {
                t(
                    "Fastest first, the ones that do not fit at the end. Pick one to start. You can download more models any time later.",
                )
            };
            return l
                .intro(t("Choose a model."), lead)
                .child(col().gap(px(8.)).children(rows))
                .child(l.actions().child(link(cx, t("Back"), |s| s.go(Welcome))).child(other));
        }
        let model = s.recommendation();
        let facts = col()
            .min_w_0()
            .flex_1()
            .child(label(model.title, 22., FG).font_weight(FontWeight::SEMIBOLD))
            .child(label(model.facts, 14., SECOND));
        let size = col().items_end().child(label(model.size, 30., FG).font_family("BasaltDisplay")).child(label(
            if model.parts.is_empty() && !model.installed { t("to download").into() } else { model.parts.clone() },
            14.,
            SECOND,
        ));
        let title = if setup.busy { t("Starting").into() } else { tf("Get {0} and start", &[&model.short]) };
        let actions = l
            .actions()
            .when(setup.ready && !setup.busy, |d| d.child(primary(cx, title.clone(), State::advance)))
            .when(!setup.ready || setup.busy, |d| {
                d.child(
                    row()
                        .h(px(46.))
                        .px(px(22.))
                        .rounded(px(8.))
                        .bg(rgb(ACCENT))
                        .opacity(0.55)
                        .child(label(title, 15., BG)),
                )
            })
            .when(!setup.ready && !s.error.is_empty(), |d| {
                d.child(link(cx, t("Try again"), |s| s.choose(s.setup.pick)))
            })
            .child(link(cx, t("Choose another model"), |s| s.go(Choose)))
            .child(other);
        l.intro(model.headline, model.lead)
            .child(card().gap(px(12.)).px(px(24.)).py(px(20.)).child(facts).child(size))
            .child(actions)
    }
    fn progress(&self, l: &Layout, cx: &Cx) -> Div {
        let s = &self.s;
        let setup = &s.setup;
        let p = &setup.progress;
        let done = p["state"] == "done";
        let failed = p["state"] == "failed";
        let (title, lead) = s.progress_copy();
        let rows = setup.parts().into_iter().map(|part| {
            let detail = row().gap(px(8.)).when(part.loading, |d| d.child(steps::spinner())).child(label(
                part.detail,
                15.,
                if part.done { 0x8fc79a } else { SECOND },
            ));
            let bar = div().bg(rgb(if part.done { 0x5c8a66 } else { ACCENT })).h_full().w(relative(part.fraction));
            col()
                .gap(px(6.))
                .when(part.waiting, |d| d.opacity(0.6))
                .child(row().justify_between().child(label(part.label, 15., FG)).child(detail))
                .child(div().bg(rgb(LINE)).h(px(3.)).rounded(px(2.)).overflow_hidden().child(bar))
        });
        l.intro(title, lead)
            .child(col().gap(px((l.h * 0.024).clamp(10., 16.))).mt(px(4.)).children(rows))
            .when(failed, |d| {
                d.child(
                    label(
                        p["error"]
                            .as_str()
                            .filter(|e| !e.is_empty())
                            .map_or_else(|| t("The setup stopped.").to_owned(), |e| tm(e).into_owned()),
                        15.,
                        0xff9b78,
                    )
                    .mt(px(12.)),
                )
            })
            .when(failed || done, |d| {
                d.child(
                    l.actions()
                        .mt(px(36.))
                        .child(primary(cx, if done { t("Continue") } else { t("Try again") }, State::advance))
                        .when(failed, |d| {
                            d.child(label(
                                if list(&p["lanes"]).iter().any(|lane| lane["damaged"] == true) {
                                    t("The damaged file will download again.")
                                } else {
                                    t("Finished parts are kept, and downloads resume where they stopped.")
                                },
                                14.,
                                MUTED,
                            ))
                        }),
                )
            })
    }
}
