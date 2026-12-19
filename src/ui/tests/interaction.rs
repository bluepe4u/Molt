//! Exercise egui's actual hit testing, including previous-frame widget geometry.
use super::*;

const COMPACT: Vec2 = vec2(810., 580.);
const DESKTOP: Vec2 = vec2(1280., 840.);

struct Window {
    app: Molt,
    ctx: Context,
    size: Vec2,
}
impl Window {
    fn new(size: Vec2) -> Self {
        let (ctx, mut app) = fixture();
        ctx.enable_accesskit();
        app.chats[0].draft = "unchanged".into();
        Self { app, ctx, size }
    }
    fn render(&mut self, events: Vec<Event>) -> FullOutput {
        self.ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                ..Default::default()
            },
            |ctx| self.app.show(ctx),
        )
    }
    fn settle(&mut self) {
        for _ in 0..6 {
            self.render(vec![]);
        }
    }
    fn press(&mut self, k: Key, modifiers: Modifiers) {
        let down = key(k, modifiers);
        let mut up = down.clone();
        if let Event::Key { pressed, .. } = &mut up {
            *pressed = false;
        }
        self.render(vec![down, up]);
    }
    fn click(&mut self, pos: Pos2) {
        self.render(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.render(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    }
    fn control(&mut self, label: &str) -> Rect {
        self.settle();
        let tree = self
            .render(vec![])
            .platform_output
            .accesskit_update
            .unwrap();
        let r = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label) && !node.is_disabled())
            .unwrap_or_else(|| panic!("missing {label}"))
            .1
            .bounds()
            .unwrap();
        Rect::from_min_max(
            pos2(r.x0 as f32, r.y0 as f32),
            pos2(r.x1 as f32, r.y1 as f32),
        )
    }
    fn click_button(&mut self, label: &str) {
        let pos = self.control(label).center();
        self.click(pos);
    }
    fn focused(&mut self) -> String {
        self.settle();
        let tree = self
            .render(vec![])
            .platform_output
            .accesskit_update
            .unwrap();
        let node = &tree
            .nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .expect("missing focus")
            .1;
        assert!(!node.is_disabled());
        node.label()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| panic!("unnamed {:?} at {:?}", node.role(), node.bounds()))
            .into()
    }
    fn restored(&mut self) {
        assert!(self.app.dialog.is_none());
        assert_eq!(self.focused(), "Message");
        assert_eq!(self.app.chats[0].draft, "unchanged");
        assert!(self.app.workers.is_empty() && self.app.session().history.is_empty());
    }
}

#[test]
fn settings_close_across_pages_sizes_themes_and_scroll_positions() {
    // Independently target the painted X, not its response rect: a correct
    // accessibility tree alone cannot detect an intercepting scroll region.
    for size in [COMPACT, DESKTOP, vec2(1440., 900.)] {
        for (light, reduced, scroll) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (false, true, true),
        ] {
            let mut w = Window::new(size);
            w.app.prefs.light = light;
            w.app.prefs.reduced = reduced;
            crate::art::style(&w.ctx, light);
            for page in [
                Page::General,
                Page::Appearance,
                Page::Shortcuts,
                Page::Models,
                Page::Context,
                Page::Mcp,
                Page::Skills,
                Page::Usage,
                Page::Workspaces,
                Page::Trash,
                Page::About,
            ] {
                w.app.page = page;
                w.app.open(Dialog::Settings);
                w.settle();
                if scroll {
                    w.render(vec![
                        Event::PointerMoved(size.to_pos2() * 0.5),
                        Event::MouseWheel {
                            unit: MouseWheelUnit::Point,
                            delta: vec2(0., -233.),
                            modifiers: Modifiers::NONE,
                        },
                    ]);
                    for _ in 0..28 {
                        w.render(vec![]);
                    }
                }
                assert!(w.app.dialog == Some(Dialog::Settings));
                let panel = vec2(1120., 800.).min(size - Vec2::splat(36.));
                let pos = pos2(
                    (size.x + panel.x) * 0.5 - 35.,
                    (size.y - panel.y) * 0.5 + 35.,
                );
                let hover = w.render(vec![Event::PointerMoved(pos)]);
                assert_eq!(
                    hover.platform_output.cursor_icon,
                    CursorIcon::PointingHand,
                    "{size:?} {page:?} light={light} reduced={reduced} scroll={scroll}"
                );
                w.click(pos);
                assert!(
                    w.app.dialog.is_none(),
                    "{size:?} {page:?} light={light} reduced={reduced} scroll={scroll}"
                );
                w.restored();
            }
        }
    }
}

#[test]
fn settings_entry_and_exit_routes_restore_focus() {
    for sidebar in [false, true] {
        for route in ["Close", "Escape", "Tab Space", "Backdrop"] {
            let mut w = Window::new(DESKTOP);
            w.settle();
            if sidebar {
                w.click(pos2(69., 810.));
            } else {
                w.press(Key::Comma, Modifiers::COMMAND);
            }
            w.settle();
            assert!(w.app.dialog == Some(Dialog::Settings));
            match route {
                "Close" => w.click(pos2(1165., 55.)),
                "Escape" => w.press(Key::Escape, Modifiers::NONE),
                "Tab Space" => {
                    w.press(Key::Tab, Modifiers::NONE);
                    assert_eq!(w.focused(), "Close settings");
                    w.press(Key::Space, Modifiers::NONE);
                }
                _ => w.click(pos2(52., 400.)),
            }
            w.restored();
        }
    }
}

#[test]
fn tab_stays_inside_settings_and_visits_named_controls_in_order() {
    let mut w = Window::new(COMPACT);
    w.app.open(Dialog::Settings);
    w.settle();
    let mut stops = Vec::new();
    for _ in 0..30 {
        w.press(Key::Tab, Modifiers::NONE);
        let current = w.focused();
        if !stops.is_empty() && current == "Close settings" {
            break;
        }
        stops.push(current);
    }
    assert_eq!(&stops[..3], ["Close settings", "General", "Appearance"]);
    assert!(stops.iter().any(|s| s == "Start in Plan mode"));
    assert!(!stops.iter().any(|s| s == "Message"));
    assert_eq!(w.focused(), "Close settings");
    w.press(Key::Tab, Modifiers::SHIFT);
    assert_eq!(&w.focused(), stops.last().unwrap());
}

#[test]
fn every_modal_and_anchored_menu_dismisses_without_activating_content() {
    use Dialog::*;
    for dialog in [
        Settings,
        ConfirmTurn,
        Search,
        Rename,
        Plan,
        Actions,
        Session,
        Model,
        Project,
        Policy,
    ] {
        for escape in [false, true] {
            let mut w = Window::new(COMPACT);
            match dialog {
                Plan | Actions | Session | Model | Project | Policy => w.app.popup(
                    dialog,
                    Rect::from_min_size(pos2(590., 475.), vec2(100., 30.)),
                ),
                ConfirmTurn => {
                    w.app.chats[0].session.model =
                        crate::Model::default().with_id("claude-fable-5-2");
                    w.app.open(dialog);
                    w.app.start_turn_check(&w.ctx);
                    w.app.simulate_tier(Ok(crate::provider::Tier::Pro));
                }
                _ => w.app.open(dialog),
            }
            w.settle();
            assert!(w.app.dialog == Some(dialog));
            if dialog == ConfirmTurn {
                w.press(Key::Tab, Modifiers::NONE);
                assert_eq!(w.focused(), "Cancel");
            }
            if escape {
                w.press(Key::Escape, Modifiers::NONE);
            } else {
                w.click(pos2(5., 5.));
            }
            assert!(w.app.overlay.anchor.is_none());
            w.restored();
        }
    }
}

#[test]
fn rename_and_search_let_tab_leave_the_input() {
    let mut w = Window::new(COMPACT);
    w.click_button("Session menu");
    w.click_button("Rename");
    assert_eq!(w.focused(), "Conversation name");
    w.press(Key::Tab, Modifiers::NONE);
    assert_eq!(w.focused(), "Save");
    w.press(Key::Escape, Modifiers::NONE);
    w.restored();
    w.click_button("Search");
    assert_eq!(w.focused(), "Search sessions, projects and actions");
    w.press(Key::Tab, Modifiers::NONE);
    assert!(!w.focused().starts_with("Search sessions"));
    w.press(Key::Escape, Modifiers::NONE);
    w.restored();
}

#[test]
fn nested_preset_escape_leaves_settings_open_and_returns_focus() {
    let mut w = Window::new(DESKTOP);
    w.app.open(Dialog::Settings);
    w.app.page = Page::Models;
    w.app.overlay.direct = Some(Default::default());
    w.click_button("Model presets");
    w.settle();
    assert!(Popup::is_any_open(&w.ctx));
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!Popup::is_any_open(&w.ctx));
    assert_eq!(w.focused(), "Model presets");
    assert!(w.app.overlay.direct.is_some());
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.overlay.direct.is_none());
    w.restored();
}

#[test]
fn drawer_and_terminal_cancel_restore_input_without_starting_work() {
    let mut w = Window::new(COMPACT);
    w.click_button("Activity");
    assert!(w.app.activity.is_some());
    w.click_button("Close Activity");
    assert!(w.app.activity.is_none());
    w.restored();
    w.app.work(&w.ctx, View::Terminal);
    let root = w.app.session().cwd().to_owned();
    for escape in [true, false] {
        w.app.bench.confirm = Some(crate::workbench::Action::Terminal(
            root.clone(),
            "echo fixture".into(),
        ));
        w.settle();
        if escape {
            w.press(Key::Escape, Modifiers::NONE);
        } else {
            w.click_button("Cancel");
        }
        assert!(w.app.bench.confirm.is_none());
        assert_eq!(w.focused(), "Local command");
        assert!(w.app.bench.terminals.running().next().is_none());
    }
    w.press(Key::Comma, Modifiers::COMMAND);
    w.click_button("Close settings");
    assert_eq!(w.focused(), "Local command");
    w.click_button("Close panel");
    assert!(!w.app.bench.open);
    w.restored();
}

#[test]
fn dismiss_during_command_review_returns_to_deny_and_escape_still_denies() {
    let mut w = Window::new(COMPACT);
    let session = &mut w.app.chats[0].session;
    session.submit("fixture".into(), None);
    let text = json!({"molt":"shell","command":"echo literal","timeout_s":4});
    let result = json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":text.to_string()});
    session.receive(Completion::parse(&result.to_string()).map(Reply::Model));
    w.app.activity = Some(0);
    w.press(Key::Comma, Modifiers::COMMAND);
    w.click_button("Close settings");
    assert_eq!(w.focused(), "Deny");
    assert!(w.app.session().review().is_some());
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.session().review().is_none() && w.app.workers.is_empty());
}

#[test]
fn close_hit_area_is_stable_and_does_not_swallow_neighboring_clicks() {
    let mut w = Window::new(COMPACT);
    let center = pos2(757., 53.);
    for offset in [
        vec2(-15., -15.),
        vec2(-15., 15.),
        vec2(15., -15.),
        vec2(15., 15.),
    ] {
        w.app.open(Dialog::Settings);
        w.settle();
        w.click(center - vec2(26., 0.));
        assert!(w.app.dialog == Some(Dialog::Settings));
        w.click(center + offset);
        w.restored();
    }
}

#[test]
fn resize_dismisses_anchored_menu_and_warning_click_returns_to_message() {
    let mut w = Window::new(DESKTOP);
    w.click_button("Project actions");
    w.settle();
    assert!(w.app.dialog == Some(Dialog::Actions));
    w.size = COMPACT;
    w.settle();
    w.restored();
    w.app.warning = Some("Fixture warning".into());
    w.click_button("Fixture warning");
    assert!(w.app.warning.is_none());
    w.restored();
}

fn reviewing() -> Window {
    let mut w = Window::new(COMPACT);
    w.app.activity = Some(0);
    let session = &mut w.app.chats[0].session;
    session.submit("fixture".into(), None);
    session.receive(Ok(Reply::Model(Completion::shell(
        "echo original".into(),
        4,
    ))));
    w.settle();
    w.press(Key::F6, Modifiers::NONE);
    assert_eq!(w.focused(), "Deny");
    w
}

#[test]
fn review_reason_requires_an_explicit_send_and_escape_is_plain_denial() {
    for send in [false, true] {
        let mut w = reviewing();
        w.press(Key::Tab, Modifiers::SHIFT);
        assert_eq!(w.focused(), "Reason for denial");
        w.render(vec![Event::Text("read only please".into())]);
        w.press(Key::Enter, Modifiers::NONE);
        let input = w.control("Reason for denial");
        let send_button = w.control("Deny and continue");
        assert!(input.right() < send_button.left() && send_button.right() < 470.);
        assert_eq!(w.focused(), "Reason for denial");
        assert!(w.app.session().review().is_some() && w.app.workers.is_empty());
        assert!(
            !serde_json::to_string(&w.app.snapshot())
                .unwrap()
                .contains("read only please")
        );
        if send {
            w.press(Key::Tab, Modifiers::NONE);
            assert_eq!(w.focused(), "Deny and continue");
            w.press(Key::Space, Modifiers::NONE);
            assert!(!w.app.workers[&0].shell);
            assert_eq!(
                w.app.session().history.last().unwrap().text,
                "Denied by the user: read only please"
            );
        } else {
            w.press(Key::Escape, Modifiers::NONE);
            assert!(w.app.workers.is_empty());
            assert_eq!(
                w.app.session().history.last().unwrap().text,
                "Command denied."
            );
        }
        assert!(w.app.session().review().is_none());
    }
}

#[test]
fn review_edit_returns_to_a_literal_fresh_review_without_running() {
    let mut w = reviewing();
    w.press(Key::Tab, Modifiers::NONE);
    assert_eq!(w.focused(), "Edit");
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.focused(), "Edit script");
    w.press(Key::Enter, Modifiers::NONE);
    w.render(vec![Event::Text("echo '**edited**'".into())]);
    assert_eq!(w.app.session().review().unwrap().command, "echo original");
    assert!(
        !serde_json::to_string(&w.app.snapshot())
            .unwrap()
            .contains("**edited**")
    );
    let out = w.render(vec![]);
    bounds(&out, "Save for review");
    let save = w.control("Save for review");
    assert!(
        out.platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .iter()
            .all(|(_, n)| n.label() != Some("Run once"))
    );
    for name in ["Deny", "Cancel edit", "Save for review"] {
        w.press(Key::Tab, Modifiers::NONE);
        assert_eq!(w.focused(), name);
    }
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.focused(), "Deny");
    let out = w.render(vec![]);
    assert!(save.right() < w.control("Run once").left());
    bounds(&out, "Run edited script?");
    let literal = "echo original\necho '**edited**'";
    assert_eq!(w.app.session().review().unwrap().command, literal);
    assert!(
        out.platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some(literal))
    );
    assert!(w.app.workers.is_empty());
    w.click_button("Edit");
    assert_eq!(w.focused(), "Edit script");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.session().review().is_none() && w.app.workers.is_empty());
}

#[test]
fn review_invalid_edit_is_blocked_and_valid_save_needs_run_once() {
    let mut w = reviewing();
    w.app.prefs.light = true;
    crate::art::style(&w.ctx, true);
    w.click_button("Edit");
    w.render(vec![Event::Paste("\u{202e}hidden".into())]);
    let tree = w.render(vec![]).platform_output.accesskit_update.unwrap();
    assert!(
        tree.nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Save for review") && node.is_disabled())
    );
    w.click_button("Cancel edit");
    assert_eq!(w.focused(), "Deny");
    w.click_button("Edit");
    w.render(vec![Event::Text(" changed".into())]);
    w.click_button("Save for review");
    assert_eq!(w.focused(), "Deny");
    assert_eq!(
        w.app.session().review().unwrap().command,
        "echo original changed"
    );
    assert!(w.app.workers.is_empty());
    for name in ["Edit", "Run once"] {
        w.press(Key::Tab, Modifiers::NONE);
        assert_eq!(w.focused(), name);
    }
    w.press(Key::Space, Modifiers::NONE);
    assert!(w.app.session().review().is_none() && w.app.workers[&0].shell);
    assert_eq!(
        w.app.session().history.last().unwrap().text,
        "echo original changed"
    );
}
