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
    fn tab_to(&mut self, label: &str) {
        for _ in 0..40 {
            if self.focused() == label {
                return;
            }
            self.press(Key::Tab, Modifiers::NONE);
        }
        panic!("Tab never reached {label}");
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
            for (page, ..) in settings::PAGES {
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
    for control in [
        "Start in Plan mode",
        "Share project reads automatically",
        "Desktop notifications",
        "Command awaiting review",
        "Answer finished",
        "Turn failed",
        "Hide conversation titles in notifications",
    ] {
        assert!(stops.iter().any(|s| s == control), "missing {control}");
    }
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
                        crate::provider::Protocol::OpenAI.direct("fixture").unwrap();
                    w.app.open(dialog);
                    w.app.start_turn_check(&w.ctx, Delivery::Here);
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
    w.app.overlay.models = ModelPage::Direct(Default::default());
    w.click_button("Model presets");
    w.settle();
    assert!(Popup::is_any_open(&w.ctx));
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!Popup::is_any_open(&w.ctx));
    assert_eq!(w.focused(), "Model presets");
    assert!(matches!(w.app.overlay.models, ModelPage::Direct(_)));
    w.press(Key::Escape, Modifiers::NONE);
    assert!(matches!(w.app.overlay.models, ModelPage::Overview));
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
    session.receive(Ok(Reply::Model(Completion::shell(
        "echo literal".to_owned(),
        4,
    ))));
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

#[test]
fn general_changes_new_chats_only_and_links_to_models() {
    let mut w = Window::new(COMPACT);
    w.app.open(Dialog::Settings);
    w.click_button("Start in Plan mode");
    assert!(w.app.prefs.start_plan);
    assert_eq!(w.app.session().policy, crate::Policy::Manual);
    let original = w.app.session().model.clone();
    w.click_button("Manage models");
    assert_eq!(w.app.page, Page::Models);
    assert_eq!(w.app.prefs.model, original);
    w.press(Key::Escape, Modifiers::NONE);
    w.restored();
    w.press(Key::N, Modifiers::COMMAND);
    assert_eq!(w.app.session().policy, crate::Policy::Plan);
    assert_eq!(w.app.chats[0].draft, "unchanged");
    assert_eq!(w.app.chats[0].session.policy, crate::Policy::Manual);
}

#[test]
fn settings_controls_fit_and_static_shortcuts_are_not_buttons() {
    for light in [false, true] {
        let mut w = Window::new(COMPACT);
        w.app.prefs.light = light;
        crate::art::style(&w.ctx, light);
        w.app.open(Dialog::Settings);
        for (page, ..) in settings::PAGES {
            w.app.page = page;
            w.settle();
            let out = w.render(vec![]);
            for paint in &out.shapes {
                if let Shape::Text(t) = &paint.shape {
                    let text = t.galley.text();
                    assert!(!matches!(
                        text,
                        "Preview only"
                            | "Progress updates"
                            | "Next question"
                            | "MCP servers"
                            | "Skills"
                    ));
                }
            }
            if page == Page::Shortcuts {
                center(&out, "Shift + Enter");
                assert!(
                    !out.platform_output
                        .accesskit_update
                        .unwrap()
                        .nodes
                        .iter()
                        .any(|(_, node)| {
                            node.role() == accesskit::Role::Button
                                && node.label() == Some("Shift + Enter")
                        })
                );
            }
        }
        w.app.page = Page::Models;
        w.app.overlay.models = ModelPage::Direct(Default::default());
        w.settle();
        let out = w.render(vec![]);
        for label in ["Save", "Check", "Delete", "Verify live…"] {
            assert!(
                out.shapes.iter().any(|paint| {
                    let Shape::Text(text) = &paint.shape else {
                        return false;
                    };
                    text.galley.text() == label
                        && !text.galley.elided
                        && paint
                            .clip_rect
                            .contains_rect(text.galley.rect.translate(text.pos.to_vec2()))
                }),
                "clipped {label}"
            );
        }
        assert!(w.app.workers.is_empty());
    }
}

#[test]
fn context_inspection_is_local_and_blocked_during_review() {
    let mut w = Window::new(COMPACT);
    w.app.page = Page::Context;
    w.app.open(Dialog::Settings);
    w.settle();
    let out = w.render(vec![]);
    center(&out, "No requests yet");
    inspect_input(&mut w);
    wait_for(&mut w, "\"unchanged\"");
    w.press(Key::Escape, Modifiers::NONE);
    w.restored();
    let session = &mut w.app.chats[0].session;
    session.submit("fixture".into(), None);
    session.receive(Ok(Reply::Model(Completion::shell(
        "echo literal".to_owned(),
        4,
    ))));
    w.app.open(Dialog::Settings);
    w.settle();
    let out = w.render(vec![]);
    center(
        &out,
        "Unavailable: Finish the current turn or review to inspect the next input.",
    );
    assert!(w.app.session().review().is_some() && w.app.workers.is_empty());
}

/// Below the fold in the smallest window, so scroll to it as a person would.
fn inspect_input(w: &mut Window) {
    let middle = w.size.to_pos2() / 2.;
    w.render(vec![
        Event::PointerMoved(middle),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., -400.),
            modifiers: Modifiers::NONE,
        },
    ]);
    w.settle();
    let out = w.render(vec![]);
    w.click(center(&out, "Inspect input"));
}
/// The page reads AGENTS.md on a worker, so wait for a label instead of a frame count.
fn wait_for(w: &mut Window, label: &str) {
    let start = Instant::now();
    loop {
        let out = w.render(vec![]);
        let tree = out.platform_output.accesskit_update.unwrap();
        if tree.nodes.iter().any(|(_, n)| {
            [n.label(), n.value()]
                .into_iter()
                .flatten()
                .any(|text| text.contains(label))
        }) {
            return;
        }
        assert!(start.elapsed().as_secs() < 10, "missing {label}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
#[test]
fn context_page_says_whether_project_instructions_are_sent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file = root.join("AGENTS.md");
    let mut w = Window::new(COMPACT);
    w.app.chats[0].session = crate::agent::Session::new(root);
    let open = |w: &mut Window| {
        w.app.page = Page::Context;
        w.app.open(Dialog::Settings);
        w.settle();
    };
    open(&mut w);
    wait_for(
        &mut w,
        "Molt sends AGENTS.md from the project folder when there is one.",
    );
    // Opening the page again picks up a new file.
    std::fs::write(&file, "Run `make check`.").unwrap();
    open(&mut w);
    wait_for(&mut w, "17 bytes");
    inspect_input(&mut w);
    wait_for(&mut w, "Run `make check`.");
    std::fs::write(&file, [0xff]).unwrap();
    open(&mut w);
    wait_for(&mut w, "Cannot read as UTF-8 text");
    std::fs::write(&file, "Run `make check`.").unwrap();
    w.app.prefs.share_reads = false;
    open(&mut w);
    wait_for(
        &mut w,
        "Share project reads automatically is off in General",
    );
    w.app.chats[0].session.policy = crate::Policy::Plan;
    open(&mut w);
    wait_for(&mut w, "17 bytes");
    w.app.chats[0].session.policy = crate::Policy::ChatOnly;
    open(&mut w);
    wait_for(&mut w, "Chat only sends no project files.");
    assert!(w.app.workers.is_empty() && w.app.session().history.is_empty());
}

#[test]
fn usage_distinguishes_empty_totals_and_reported_and_estimated_prices() {
    let mut w = Window::new(DESKTOP);
    w.app.page = Page::Usage;
    w.app.open(Dialog::Settings);
    w.settle();
    center(&w.render(vec![]), "No usage yet");
    let session = &mut w.app.chats[0].session;
    let cli = session.usage.entry("Fixture CLI".into()).or_default();
    cli.calls = 1;
    cli.tokens = 503;
    cli.list_usd = Some(0.125);
    let api = session.usage.entry("Fixture API".into()).or_default();
    api.calls = 1;
    api.tokens = 400;
    api.details.estimated_calls = 1;
    api.details.estimated_usd = 0.25;
    w.settle();
    let out = w.render(vec![]);
    for label in ["903", "$0.125000", "~$0.250000", "Local token goal"] {
        center(&out, label);
    }
    assert!(w.app.workers.is_empty());
}

#[test]
fn invalid_gateway_disables_add_and_names_the_error() {
    let mut w = Window::new(COMPACT);
    w.app.page = Page::Models;
    w.app.open(Dialog::Settings);
    w.app.overlay.models = ModelPage::Gateway(settings::ApiForm {
        port: "65536".into(),
        id: "fixture".into(),
        ..Default::default()
    });
    w.settle();
    let out = w.render(vec![]);
    center(&out, "Error: Enter a port between 1 and 65535.");
    let tree = out.platform_output.accesskit_update.unwrap();
    assert!(
        tree.nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Add API model") && node.is_disabled())
    );
    assert!(w.app.prefs.gateways.is_empty() && w.app.workers.is_empty());
}

#[test]
fn model_overview_separates_saved_profiles_from_local_and_live_evidence() {
    use crate::provider::{Gateway, Protocol};
    for size in [COMPACT, DESKTOP] {
        let mut w = Window::new(size);
        w.app.setup.fixture();
        let gateway = Gateway {
            protocol: Protocol::Gemini,
            port: 12345,
        };
        w.app.prefs.gateways = vec![
            Protocol::Anthropic.direct("test-a").unwrap(),
            Protocol::OpenAI.direct("test-b").unwrap(),
            gateway.model("test-c").unwrap(),
        ];
        w.app.open_models();
        w.settle();
        let out = w.render(vec![]);
        for label in [
            "No API key",
            "ChatGPT plan",
            "Server unverified",
            "Anthropic · OpenAI",
            "Gemini",
            "2 configured · Unverified",
            "1 configured · Unverified",
            "API access · Billed separately from subscriptions",
        ] {
            bounds(&out, label);
        }
        let tree = out.platform_output.accesskit_update.unwrap();
        let direct = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Direct API"))
            .unwrap();
        assert!(
            direct
                .1
                .description()
                .unwrap()
                .contains("2 configured · Unverified")
        );
        assert!(matches!(w.app.picker.poll_local(), (false, None)));
        assert!(matches!(w.app.overlay.models, ModelPage::Overview));
        w.click_button("Ollama");
        w.app
            .picker
            .simulate_local_tags(vec!["installed:fixture".into()]);
        w.click_button("Back");
        bounds(&w.render(vec![]), "1 listed · Unverified");
        w.press(Key::Escape, Modifiers::NONE);
        w.restored();
    }
}

#[test]
fn picker_management_and_staged_default_do_not_route_a_draft() {
    use crate::provider::Protocol;
    let mut w = Window::new(COMPACT);
    let original = w.app.session().model.clone();
    let direct = Protocol::OpenAI.direct("fixture-1").unwrap();
    w.app.prefs.gateways.push(direct.clone());
    let prefs = w.app.prefs.clone();
    w.click_button("Model: ChatGPT plan · GPT-6.2 Sol");
    w.render(vec![Event::Text("not-a-match".into())]);
    w.click_button("Manage models");
    assert!(w.app.dialog == Some(Dialog::Settings) && w.app.page == Page::Models);
    assert!(matches!(w.app.overlay.models, ModelPage::Overview));
    for save in [false, true] {
        w.click_button("Change default");
        w.settle();
        w.render(vec![Event::Text("fixture-1".into())]);
        w.settle();
        let out = w.render(vec![]);
        bounds(&out, "Direct HTTPS · API billing");
        w.click_button("OpenAI API · Direct HTTPS · fixture-1");
        assert!(matches!(&w.app.overlay.models, ModelPage::Choose {model, ..} if model == &direct));
        assert!(w.app.prefs == prefs);
        w.click_button(if save {
            "Use for new conversations"
        } else {
            "Back"
        });
        assert_eq!(
            w.app.prefs.model,
            if save {
                direct.clone()
            } else {
                original.clone()
            }
        );
        assert_eq!(w.app.session().model, original);
    }
    w.press(Key::Escape, Modifiers::NONE);
    w.restored();
}

#[test]
fn anchored_model_search_and_management_stay_in_place_as_results_narrow() {
    for size in [COMPACT, DESKTOP] {
        let mut w = Window::new(size);
        w.click_button("Model: ChatGPT plan · GPT-6.2 Sol");
        w.settle();
        let before = w.render(vec![]);
        let search = bounds(&before, "Search models");
        let manage = bounds(&before, "Manage models");
        assert!(search.top() > 0. && manage.bottom() < size.y);
        assert!(
            bounds(&before, "ChatGPT plan").right() < bounds(&before, "Native · Plan usage").left()
        );
        w.render(vec![Event::Text("Ollama".into())]);
        w.settle();
        let after = w.render(vec![]);
        bounds(&after, "Example");
        assert_eq!(bounds(&after, "Manage models"), manage);
        assert!((bounds(&after, "Ollama").center().y - search.center().y).abs() < 2.);
        w.press(Key::Escape, Modifiers::NONE);
        w.restored();
    }
}

fn widget(frame: &FullOutput, label: &str) -> Rect {
    let rect = frame
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(label))
        .unwrap_or_else(|| panic!("missing {label}"))
        .1
        .bounds()
        .unwrap();
    Rect::from_min_max(
        pos2(rect.x0 as f32, rect.y0 as f32),
        pos2(rect.x1 as f32, rect.y1 as f32),
    )
}

#[test]
fn a_chat_at_its_end_stays_there_when_the_window_changes_size() {
    let mut w = Window::new(DESKTOP);
    let session = &mut w.app.chats[0].session;
    session.submit("a long request\n".repeat(60), None);
    session
        .end("Interrupted before completion. Check the last result before repeating work.".into());
    w.settle();
    let delay = |out: &FullOutput| out.viewport_output[&ViewportId::ROOT].repaint_delay;
    let edit = "Edit in new chat";
    let gap = DESKTOP.y - widget(&w.render(vec![]), edit).bottom();
    for size in [
        vec2(DESKTOP.x, 700.),
        vec2(DESKTOP.x, 640.),
        COMPACT,
        DESKTOP,
    ] {
        w.size = size;
        // Nothing else happens after a resize, so draw only the frames Molt asks for.
        let mut out = w.render(vec![]);
        let mut frames = 1;
        while delay(&out).is_zero() {
            out = w.render(vec![]);
            frames += 1;
            assert!(frames < 10, "still repainting at {size}");
        }
        let bottom = widget(&out, edit).bottom();
        assert!((size.y - bottom - gap).abs() < 1., "{size}: {bottom}");
    }
}

#[test]
fn progress_is_literal_and_visually_separate_from_the_response() {
    let update = "**Checking** `fixture.rs`";
    let answer = r#"{"molt":"shell","command":"ls","timeout_s":5}"#;
    for light in [false, true] {
        let ctx = Context::default();
        crate::art::style(&ctx, light);
        let c = colors(light);
        for interrupted in [false, true] {
            let view = crate::live::Preview {
                progress: update.into(),
                text: answer.into(),
                ..Default::default()
            };
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, COMPACT)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.set_max_width(320.);
                        reply::preview(ui, &view, false, interrupted, 15., c);
                    });
                },
            );
            let order = [
                "Progress · Preview only",
                update,
                "Final response · Preview only",
                answer,
            ]
            .map(|label| bounds(&out, label));
            assert!(
                order
                    .windows(2)
                    .all(|pair| pair[0].bottom() <= pair[1].top())
            );
            if interrupted {
                assert!(
                    bounds(&out, "Interrupted · Preview only · Not sent back").bottom()
                        < order[0].top()
                );
            }
            assert!(out.shapes.iter().any(|s| {
                matches!(&s.shape, Shape::Text(t) if t.galley.text() == update
                    && t.galley.job.sections[0].format.color == c.muted)
            }));
        }
    }
}

#[test]
fn sidebar_yields_to_drawers_without_losing_the_manual_choice() {
    let mut w = Window::new(DESKTOP);
    w.settle();
    let wide = widget(&w.render(vec![]), "Hide sidebar");
    w.app.activity = Some(3);
    w.settle();
    let middle = widget(&w.render(vec![]), "Hide sidebar");
    assert!(middle.left() < wide.left());
    w.size = COMPACT;
    w.settle();
    widget(&w.render(vec![]), "Show sidebar");
    assert_eq!(w.app.sidebar, Some(true));
    w.size = DESKTOP;
    w.settle();
    assert_eq!(widget(&w.render(vec![]), "Hide sidebar"), middle);
    w.click_button("Hide sidebar");
    w.click_button("Show sidebar");
    assert_eq!(w.app.activity, Some(3));
    w.click_button("Hide sidebar");
    w.click_button("Close Activity");
    assert_eq!(w.app.sidebar, Some(false));
    w.restored();
}

#[test]
fn multiline_paste_reflows_at_the_caret_and_shrinks_after_deletion() {
    let mut w = Window::new(DESKTOP);
    w.app.prefs.reduced = true;
    w.app.prefs.font = 18;
    w.settle();
    w.app.chats[0].draft.clear();
    w.render(vec![Event::Text("unchanged".into())]);
    let line = widget(&w.render(vec![]), "Message");
    w.press(Key::Enter, Modifiers::SHIFT);
    w.settle();
    assert!(widget(&w.render(vec![]), "Message").height() > line.height());
    let pasted = "measured wrapping of a large draft with a visible caret ".repeat(44);
    w.render(vec![Event::Paste(pasted.clone())]);
    for size in [DESKTOP, COMPACT] {
        w.size = size;
        if size == COMPACT {
            w.app.activity = Some(0);
        }
        w.settle();
        let frame = w.render(vec![]);
        let input = widget(&frame, "Message");
        let send = widget(&frame, "Send");
        let caret = frame.platform_output.ime.unwrap().cursor_rect;
        assert!(input.height() > size.y * 0.75);
        assert!(
            caret.bottom() < send.top() && caret.top() > send.top() - size.y * 0.25,
            "{caret:?} vs {send:?}"
        );
        assert_eq!(w.app.chats[0].draft, format!("unchanged\n{pasted}"));
    }
    w.press(Key::A, Modifiers::COMMAND);
    w.press(Key::Backspace, Modifiers::NONE);
    w.settle();
    assert!(w.app.chats[0].draft.is_empty());
    assert_eq!(widget(&w.render(vec![]), "Message").height(), line.height());
    assert!(w.app.workers.is_empty());
}

#[test]
fn narrow_toolbar_keeps_the_branch_suffix_policy_model_and_actions_separate() {
    let mut w = Window::new(COMPACT);
    w.app.activity = Some(0);
    let branch = "feature/naïve-wide-WWWWWWWWWWWWWWWWWWW-12345";
    w.app.bench.branch = branch.into();
    w.app.chats[0].session.policy = crate::Policy::ChatOnly;
    for light in [false, true] {
        w.app.prefs.light = light;
        crate::art::style(&w.ctx, light);
        w.settle();
        let frame = w.render(vec![]);
        let git = widget(&frame, &format!("Git status and branches: {branch}"));
        let policy = widget(&frame, "Approval mode: Chat only");
        let model = widget(&frame, "Model: ChatGPT plan · GPT-6.2 Sol");
        assert!(
            git.right() < policy.left()
                && policy.right() < model.left()
                && model.right() < widget(&frame, "Send").left()
        );
        assert!(policy.contains_rect(bounds(&frame, "Chat only")));
        assert!(model.contains_rect(bounds(&frame, "GPT-6.2 Sol")));
        assert!(frame.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().ends_with("12345") && t.galley.text().contains('…') && git.contains_rect(Rect::from_min_size(t.pos, t.galley.size())))));
    }
}

#[test]
fn empty_search_does_not_move_or_lose_focus_on_enter() {
    for size in [COMPACT, DESKTOP] {
        let mut w = Window::new(size);
        w.click_button("Search");
        w.settle();
        let label = "Search sessions, projects and actions";
        let before = widget(&w.render(vec![]), label);
        w.render(vec![Event::Text("nothing matches this query".into())]);
        w.settle();
        let frame = w.render(vec![]);
        bounds(&frame, "No matches");
        assert_eq!(widget(&frame, label), before);
        w.press(Key::Enter, Modifiers::NONE);
        assert_eq!(w.focused(), label);
        w.click_button("Close Search");
        w.restored();
    }
}

#[test]
fn folderless_welcome_is_ready_for_typing_without_project_controls() {
    for size in [COMPACT, DESKTOP] {
        let mut w = Window::new(size);
        w.app = Molt::new(&w.ctx, None);
        w.app.splash = None;
        w.app.setup.fixture();
        w.settle();
        assert_eq!(w.focused(), "Message");
        let frame = w.render(vec![]);
        widget(&frame, "Open folder");
        widget(&frame, "Approval mode: Chat only");
        assert!(
            !frame
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .iter()
                .any(|(_, node)| {
                    matches!(
                        node.label(),
                        Some("Attach project text" | "Git status and branches: Git")
                    )
                })
        );
        w.render(vec![Event::Text("No project needed".into())]);
        let active = w.app.active;
        w.click_button("Open folder");
        w.press(Key::O, Modifiers::COMMAND);
        w.press(Key::Num1, Modifiers::COMMAND);
        assert_eq!(w.focused(), "Message");
        assert_eq!(w.app.active, active);
        assert!(!w.app.bench.open && w.app.dialog.is_none());
        assert_eq!(w.app.chats[0].draft(), "No project needed");
        w.press(Key::N, Modifiers::COMMAND);
        assert_eq!(w.app.chats.len(), 2);
        assert!(!w.app.session().has_project());
        assert_eq!(w.app.session().policy, crate::Policy::ChatOnly);
        assert!(w.app.dialog.is_none() && !w.app.bench.open);
    }
}

#[test]
fn packaging_first_run_without_providers() {
    for size in [COMPACT, DESKTOP, vec2(1920., 1080.)] {
        for light in [false, true] {
            for (font, reduced) in [(14, false), (16, true), (18, true)] {
                let mut w = Window::new(size);
                w.app.chats[0].draft.clear();
                w.app.setup.missing_tools();
                w.app.prefs.light = light;
                w.app.prefs.font = font;
                w.app.prefs.reduced = reduced;
                crate::art::style(&w.ctx, light);
                let prefs = w.app.prefs.clone();
                assert_eq!(w.focused(), "Message");
                if reduced {
                    assert_eq!(w.ctx.style().animation_time, 0.);
                    w.click_button("Wave at Pip");
                    assert!(w.app.wave.is_none());
                }
                let welcome = w.render(vec![]);
                let screen = Rect::from_min_size(Pos2::ZERO, size);
                for name in ["Set up models", "Explore files", "Not now"] {
                    let r = widget(&welcome, name);
                    assert!(screen.contains_rect(r) && r.contains(bounds(&welcome, name).center()));
                }
                w.click_button("Set up models");
                w.settle();
                let overview = w.render(vec![]);
                bounds(&overview, "No API key");
                bounds(&overview, "Requires curl");
                w.click_button("Ollama");
                w.settle();
                let local = w.render(vec![]);
                bounds(
                    &local,
                    "Unavailable: Install curl and rescan tools to list models.",
                );
                let list = widget(&local, "List models");
                assert!(
                    local
                        .platform_output
                        .accesskit_update
                        .unwrap()
                        .nodes
                        .iter()
                        .any(|(_, n)| n.label() == Some("List models") && n.is_disabled())
                );
                w.click(list.center());
                assert!(matches!(w.app.picker.poll_local(), (false, None)));
                w.press(Key::Escape, Modifiers::NONE);
                w.click_button("Not now");
                assert_eq!(w.focused(), "Message");
                w.render(vec![Event::Text("unchanged".into())]);
                w.restored();
                assert!(!w.app.setup.first_run && w.app.prefs == prefs);
                assert_eq!(w.app.session().model, prefs.model);
            }
        }
    }
}

#[test]
fn compact_auto_navigation_preserves_explicit_choices_and_draft() {
    let mut w = Window::new(COMPACT);
    w.app.sidebar = None;
    w.settle();
    widget(&w.render(vec![]), "Show sidebar");
    assert!(widget(&w.render(vec![]), "Message").width() > 700.);
    w.size = DESKTOP;
    w.settle();
    widget(&w.render(vec![]), "Hide sidebar");
    w.size = COMPACT;
    w.settle();
    w.press(Key::B, Modifiers::COMMAND);
    w.settle();
    widget(&w.render(vec![]), "Hide sidebar");
    w.press(Key::Num4, Modifiers::COMMAND);
    w.settle();
    widget(&w.render(vec![]), "Show sidebar");
    w.press(Key::B, Modifiers::COMMAND);
    w.settle();
    assert!(w.app.activity.is_none());
    w.click_button("Hide sidebar");
    w.size = DESKTOP;
    w.settle();
    widget(&w.render(vec![]), "Show sidebar");
    assert_eq!(w.app.chats[0].draft, "unchanged");
}

#[test]
fn first_run_plan_preference_needs_no_cli_and_does_not_send() {
    for size in [COMPACT, DESKTOP] {
        for route in ["Change default", "ChatGPT plan"] {
            let mut w = Window::new(size);
            w.app.sidebar = None;
            w.app.chats[0].draft.clear();
            w.app.setup.missing_tools();
            w.click_button("Set up models");
            w.click_button(route);
            if route == "ChatGPT plan" {
                w.click_button("Choose model");
            }
            w.settle();
            w.click_button("Use here and for new chats");
            assert!(!w.app.setup.first_run && w.app.dialog.is_none());
            assert_eq!(w.focused(), "Message");
            w.render(vec![Event::Text("unchanged".into())]);
            assert_eq!(w.app.chats[0].draft, "unchanged");
            assert!(w.app.workers.is_empty() && w.app.session().history.is_empty());
        }
    }
}

#[test]
fn full_project_and_branch_are_disclosed_on_keyboard_focus() {
    let mut w = Window::new(COMPACT);
    let project = w
        .app
        .session()
        .cwd()
        .join("team-common-long-prefix-Überwinterung-release-43210");
    let branch = "feature/same-prefix-same-prefix-same-prefix-54321";
    w.app.chats[0].session = crate::agent::Session::new(project.clone());
    w.app.bench.branch = branch.into();
    w.settle();
    let path = project.display().to_string();
    let mut expected = [
        (format!("Collapse {path}"), path.clone()),
        (
            format!("Git status and branches: {branch}"),
            format!("{branch} · Git status and branches"),
        ),
    ];
    for _ in 0..36 {
        w.press(Key::Tab, Modifiers::NONE);
        let focus = w.focused();
        for (label, full) in &mut expected {
            if *label == focus {
                w.settle();
                let frame = w.render(vec![]);
                assert!(
                    frame
                        .shapes
                        .iter()
                        .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == full)),
                    "{focus}"
                );
                label.clear();
            }
        }
        if expected.iter().all(|(name, _)| name.is_empty()) {
            return;
        }
    }
    panic!("Unreached names: {expected:?}");
}

#[test]
fn offline_choice_and_local_recheck_are_not_a_send_or_a_route_change() {
    use crate::provider::{Model, Provider};
    let mut w = Window::new(COMPACT);
    w.app.setup = Default::default();
    assert!(
        w.app
            .setup
            .blocked(Provider::Ollama)
            .unwrap()
            .contains("not checked")
    );
    w.app.setup.missing_tools();
    let original = w.app.session().model.clone();
    let chosen = Model::new(Provider::Ollama);
    w.app.open_models();
    w.app.setup_default(chosen.clone());
    assert_eq!(w.app.prefs.model, chosen);
    assert!(w.app.setup.first_run && w.app.setup.blocked(Provider::OpenAI).is_none());
    assert!(w.app.setup.blocked(Provider::Ollama).is_some());
    w.click_button("Rescan tools");
    w.settle();
    w.press(Key::Escape, Modifiers::NONE);
    w.app.setup.fixture();
    assert!(w.app.setup.blocked(Provider::Ollama).is_none()); // curl alone suffices
    assert!(w.app.setup.blocked(Provider::OpenAI).is_none());
    assert_eq!(w.app.session().model, original);
    w.restored();
}

fn shift_click_chat(w: &mut Window, label: &str) {
    w.settle();
    let pos = widget(&w.render(vec![]), label).center();
    for pressed in [true, false] {
        let _ = w.ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, w.size)),
                modifiers: Modifiers::SHIFT,
                events: vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::SHIFT,
                    },
                ],
                ..Default::default()
            },
            |ctx| w.app.show(ctx),
        );
    }
    w.settle();
}

#[test]
fn inbox_batch_rename_settle_undo_and_snooze_at_minimum_width() {
    let mut w = Window::new(COMPACT);
    let active = w.app.active;
    w.app.chats[0].title = "First".into();
    for name in ["Second", "Third"] {
        let mut chat = crate::Chat::new(w.app.session().cwd().to_owned());
        chat.title = name.into();
        w.app.insert_chat(chat);
    }
    shift_click_chat(&mut w, "Third");
    assert_eq!(w.app.inbox.selected.len(), 3);
    assert_eq!(w.app.active, active);
    w.click_button("Rename");
    assert_eq!(w.focused(), "Conversation name");
    w.render(vec![Event::Text("Batch".into())]);
    w.click_button("Save");
    for i in 0..3 {
        assert_eq!(w.app.chats[i].title, format!("Batch {}", i + 1));
    }
    shift_click_chat(&mut w, "Batch 2");
    w.click_button("Settle");
    assert!(w.app.chats[0].settled && w.app.chats[1].settled && !w.app.chats[2].settled);
    assert_ne!(w.app.active, active);
    w.settle();
    widget(&w.render(vec![]), "Undo settle");
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.app.active, active);
    assert!(w.app.chats.values().all(crate::Chat::in_inbox));
    assert_eq!(w.app.chats[0].draft, "unchanged");
    shift_click_chat(&mut w, "Batch 3");
    w.click_button("Snooze");
    w.click_button("1 hour");
    let until = w.app.chats[0].snoozed_until.unwrap();
    assert!(
        w.app
            .chats
            .values()
            .take(3)
            .all(|c| c.snoozed_until == Some(until))
    );
    assert!(w.app.inbox.selected.is_empty());
    w.settle();
    let delay = w.render(vec![]).viewport_output[&ViewportId::ROOT].repaint_delay;
    assert!((3590..=3600).contains(&delay.as_secs()), "{delay:?}");
    w.app.chats[0].snoozed_until = Some(1);
    w.settle();
    assert!(w.app.chats[0].unread);
    w.click_button("Batch 1");
    w.restored();
}

#[test]
fn idle_note_stays_until_closed_and_never_touches_the_draft() {
    use crate::inbox::IdleNote;
    // Plain text carries its words as the value, not the label.
    let said = |w: &mut Window, text: &str| {
        w.settle();
        let tree = w.render(vec![]).platform_output.accesskit_update.unwrap();
        tree.nodes
            .iter()
            .find(|(_, n)| n.value() == Some(text))
            .and_then(|(_, n)| n.bounds())
    };
    let shown = |w: &mut Window| said(w, "Idle chats moved").is_some();
    let idle = |w: &mut Window, title: &str| {
        let mut chat = crate::Chat::new(w.app.session().cwd().to_owned());
        chat.title = title.into();
        chat.updated = 100;
        w.app.insert_chat(chat)
    };
    for size in [COMPACT, DESKTOP] {
        for button in ["Got it", "Change days"] {
            let mut w = Window::new(size);
            assert!(!shown(&mut w));
            let first = idle(&mut w, "First");
            assert!(shown(&mut w));
            assert!(w.app.chats[&first].settled);
            let text = "Chats idle for 3 days leave this list. Search still finds them.";
            let note = said(&mut w, text).unwrap();
            let out = w.render(vec![]);
            let close = widget(&out, "Got it");
            let change = widget(&out, "Change days");
            assert!(note.y1 < f64::from(close.top()) && close.right() < change.left());
            assert!(change.right() < widget(&out, "Hide sidebar").right());
            assert!(close.bottom() < widget(&out, "Settings").top());

            // Bulk actions need the room, and 0 turns idle settlement off.
            w.app.inbox.selected = vec![w.app.active];
            assert!(!shown(&mut w));
            w.app.inbox.selected.clear();
            w.app.prefs.settle_days = 0;
            assert!(!shown(&mut w));
            w.app.prefs.settle_days = 1;
            assert!(shown(&mut w));
            let text = "Chats idle for 1 day leave this list. Search still finds them.";
            assert!(said(&mut w, text).is_some());

            if size == COMPACT {
                w.click_button(button);
            } else {
                // Enter on the focused button must not also send the draft.
                w.tab_to(button);
                w.press(Key::Enter, Modifiers::NONE);
            }
            assert_eq!(w.app.prefs.idle_note, IdleNote::Seen);
            if button == "Change days" {
                assert!(w.app.dialog == Some(Dialog::Settings) && w.app.page == Page::General);
                widget(&w.render(vec![]), "Auto-settle after idle days");
                w.press(Key::Escape, Modifiers::NONE);
            }
            w.restored();
            let second = idle(&mut w, "Second");
            assert!(!shown(&mut w));
            assert!(w.app.chats[&second].settled);
        }
    }
}

#[test]
fn opening_a_chat_from_the_sidebar_with_enter_does_not_send_its_draft() {
    let mut w = Window::new(DESKTOP);
    let mut chat = crate::Chat::new(w.app.session().cwd().to_owned());
    chat.title = "Saved draft".into();
    chat.draft = "not sent yet".into();
    let id = w.app.insert_chat(chat);
    w.settle();
    w.tab_to("Saved draft");
    w.press(Key::Enter, Modifiers::NONE);
    w.settle();
    assert_eq!(w.app.active, id);
    assert!(w.app.workers.is_empty() && w.app.chats[&id].session.history.is_empty());
    assert_eq!(w.app.chats[&id].draft, "not sent yet");
}

#[test]
fn inbox_keeps_a_project_when_its_only_chat_needs_attention() {
    let mut w = Window::new(DESKTOP);
    let original = w.app.active;
    let root = w.app.session().cwd().to_owned();
    w.app.chats[0].title = "Failed task".into();
    w.app.chats[0].session.end("fixture error".into());
    w.settle();
    let out = w.render(vec![]);
    let new = format!("New in {}", root.display());
    assert!(widget(&out, "Failed task").bottom() < widget(&out, &new).top());
    let tree = out.platform_output.accesskit_update.unwrap();
    for label in ["Failed task", &new] {
        assert_eq!(
            tree.nodes
                .iter()
                .filter(|(_, node)| node.label() == Some(label))
                .count(),
            1
        );
    }
    w.click_button(&new);
    assert_ne!(w.app.active, original);
    assert_eq!(w.app.session().cwd(), root);
    assert!(w.app.chats[&original].failed());
}

#[test]
fn inbox_priority_pins_and_single_chat_menu() {
    let mut w = Window::new(DESKTOP);
    let active = w.app.active;
    w.app.chats[0].title = "Quiet".into();
    let root = tempfile::tempdir().unwrap();
    for name in ["Answer", "Error", "Review me", "Saved", "Running now"] {
        let mut chat = crate::Chat::new(root.path().join(name));
        chat.title = name.into();
        w.app.insert_chat(chat);
    }
    w.app.chats[1].unread = true;
    w.app.chats[2].session.end("fixture error".into());
    let review = &mut w.app.chats[3].session;
    review.submit("fixture".into(), None);
    review.receive(Ok(Reply::Model(Completion::shell(
        "echo test".to_owned(),
        2,
    ))));
    w.app.chats[4].pinned = true;
    let id = w.app.chats[5].id;
    let job = w.app.chats[5].session.submit("offline".into(), None);
    w.app.launch(&w.ctx, id, job);
    // Keep completion under test control while exercising the disclosure.
    let (_tx, rx) = std::sync::mpsc::sync_channel(1);
    w.app.workers.get_mut(&id).unwrap().inbox = rx;
    w.settle();
    let out = w.render(vec![]);
    let order = [
        "Review me",
        "Error",
        "Answer",
        "Collapse Working",
        "Running now",
        "Saved",
        "Quiet",
    ]
    .map(|label| widget(&out, label).top());
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    w.click_button("Collapse Working");
    w.settle();
    let out = w.render(vec![]);
    assert!(
        out.platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .all(|(_, n)| n.label() != Some("Running now"))
    );
    widget(&out, "Saved");
    for name in ["Answer", "Error", "Review me", "Saved", "Running now"] {
        widget(
            &out,
            &format!("New in {}", root.path().join(name).display()),
        );
    }
    w.click_button("Session menu");
    w.click_button("Settle");
    w.click_button("Undo settle");
    assert_eq!(w.app.active, active);
    w.click_button("Session menu");
    w.click_button("Snooze");
    w.click_button("1 day");
    assert!(w.app.chats[&active].snoozed_until.is_some());
    assert_eq!(
        w.app.chats[3].session.review().unwrap().command,
        "echo test"
    );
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
            assert!(!w.app.workers[&w.app.active].shell);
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
    assert!(w.app.session().review().is_none() && w.app.workers[&w.app.active].shell);
    assert_eq!(
        w.app.session().history.last().unwrap().text,
        "echo original changed"
    );
}

/// Whether the button is there and can be pressed.
fn enabled(output: &FullOutput, label: &str) -> bool {
    let tree = output.platform_output.accesskit_update.as_ref().unwrap();
    let node = tree.nodes.iter().find(|(_, n)| n.label() == Some(label));
    !node.expect("missing button").1.is_disabled()
}

#[test]
fn lookalike_spaces_are_named_in_both_reviews_and_nothing_is_replaced() {
    let note = "Marked: not ordinary spaces (U+00A0, U+3000). The shell may read them differently.";
    let script = "echo a\u{a0}b\u{3000}c";
    for light in [false, true] {
        let mut w = reviewing();
        w.app.prefs.light = light;
        crate::art::style(&w.ctx, light);
        let noted = |out: &FullOutput| places(out, note).next().is_some();
        w.settle();
        assert!(!noted(&w.render(vec![])));
        let call = w.app.session().review().unwrap().call;
        w.app.chats[0].session.edit(call, script.into()).unwrap();
        w.settle();
        let out = w.render(vec![]);
        assert!(bounds(&out, note).bottom() < bounds(&out, script).top());
        assert!(bounds(&out, script).bottom() < bounds(&out, "Deny").top());
        let tree = out.platform_output.accesskit_update.as_ref().unwrap();
        assert!(tree.nodes.iter().any(|(_, n)| n.value() == Some(script)));
        assert!(enabled(&out, "Run once"));
        w.click_button("Run once");
        assert_eq!(w.app.session().history.last().unwrap().text, script);

        let mut w = Window::new(COMPACT);
        w.app.prefs.light = light;
        crate::art::style(&w.ctx, light);
        w.app.work(&w.ctx, View::Terminal);
        for (script, marked) in [("echo a b\tc", false), (script, true)] {
            let root = w.app.session().cwd().to_owned();
            w.app.bench.confirm = Some(crate::workbench::Action::Terminal(root, script.into()));
            w.settle();
            let out = w.render(vec![]);
            assert_eq!(noted(&out), marked);
            assert!(enabled(&out, "Run once"));
            assert!(w.app.bench.terminals.running().next().is_none());
        }
    }
}

#[test]
fn an_emoji_selector_shows_no_box_in_answers_but_still_blocks_both_reviews() {
    let script = "echo ⚠\u{fe0f}";
    let mut w = Window::new(COMPACT);
    w.app.chats[0].session.history.push(
        serde_json::from_value(
            json!({"role":"assistant","text":"## Done ✔\u{fe0f}\n⚠\u{fe0f} Careful"}),
        )
        .unwrap(),
    );
    w.settle();
    let out = w.render(vec![]);
    bounds(&out, "Done ✔");
    bounds(&out, "⚠ Careful");

    let mut w = reviewing();
    let call = w.app.session().review().unwrap().call;
    w.app.chats[0].session.edit(call, script.into()).unwrap();
    w.settle();
    let out = w.render(vec![]);
    bounds(&out, script);
    bounds(&out, "Unsupported characters. Run disabled.");
    assert!(!enabled(&out, "Run once"));

    let mut w = Window::new(COMPACT);
    w.app.work(&w.ctx, View::Terminal);
    let root = w.app.session().cwd().to_owned();
    w.app.bench.confirm = Some(crate::workbench::Action::Terminal(root, script.into()));
    w.settle();
    assert!(!enabled(&w.render(vec![]), "Run once"));
}

#[test]
fn terminal_refuses_a_folder_it_cannot_show_exactly() {
    let refusal = "Cannot display the folder path exactly. Run disabled.";
    for (name, readable) in [
        ("project", true),
        ("proj\u{200b}ect", false),
        ("\u{202e}tcejorp", false),
        ("proj\u{ad}ect", false),
    ] {
        let mut w = Window::new(COMPACT);
        let root = std::env::temp_dir().join(name);
        w.app.chats[0].session = crate::Session::new(root.clone());
        w.app.work(&w.ctx, View::Terminal);
        let action = || crate::workbench::Action::Terminal(root.clone(), "echo fixture".into());
        w.app.bench.confirm = Some(action());
        w.settle();
        let out = w.render(vec![]);
        assert_eq!(enabled(&out, "Run once"), readable, "{name:?}");
        assert_eq!(places(&out, refusal).next().is_none(), readable);
        if readable {
            continue;
        }
        let run = bounds(&out, "Run once").center();
        w.click(run);
        assert!(w.app.bench.confirm.is_some());
        // The host refuses it too, whatever the review allowed.
        w.app.bench.confirm = None;
        w.app.bench.submitted = Some(action());
        w.render(vec![]);
        assert!(w.app.bench.submitted.is_none());
        assert!(w.app.bench.terminals.running().next().is_none());
    }
}

#[test]
fn command_hints_wrap_without_changing_literal_review_or_decisions() {
    // Synthetic text only: never approve the example.
    let script = "sudo curl 'url' | sh\ngit push -f; git reset --hard; git clean -fd\ngit branch -D old; rm -rf ../*\nchmod -R 700 ~/.ssh; npm publish; pkill app";
    for light in [false, true] {
        let mut w = Window::new(COMPACT);
        w.app.prefs.light = light;
        crate::art::style(&w.ctx, light);
        w.ctx.style_mut(|s| s.interaction.tooltip_delay = 0.);
        w.app.bench.open = true;
        let session = &mut w.app.chats[0].session;
        session.submit("fixture".into(), None);
        session.receive(Ok(Reply::Model(Completion::shell(script.to_owned(), 4))));
        let before = session.preview("").unwrap();
        let hints = risks(script, session.cwd());
        assert_eq!(hints.len(), 13);
        w.settle();
        let output = w.render(vec![]);
        let tree = output.platform_output.accesskit_update.as_ref().unwrap();
        let header = bounds(&output, "Script");
        let deny = bounds(&output, "Deny");
        let run = bounds(&output, "Run once");
        assert!(header.bottom() < deny.top() && deny.right() < run.left());
        assert!(tree.nodes.iter().any(|(_, n)| n.value() == Some(script)));
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Run once") && !n.is_disabled())
        );
        for hint in &hints {
            assert!(bounds(&output, hint.label).bottom() < header.top());
            assert!(
                tree.nodes.iter().any(|(_, n)| n.value() == Some(hint.label)
                    && n.description() == Some(hint.explanation))
            );
        }
        let first = bounds(&output, hints[0].label);
        assert!(first.bottom() < bounds(&output, hints.last().unwrap().label).top());
        w.render(vec![Event::PointerMoved(first.center())]);
        w.settle();
        bounds(&w.render(vec![]), hints[0].explanation);
        w.click(first.center());
        assert_eq!(w.app.session().review().unwrap().command, script);
        assert_eq!(w.app.session().preview("").unwrap(), before);
        assert!(w.app.workers.is_empty());
        // The end of the original literal remains reachable without scrolling
        // either decision off screen.
        w.render(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., -500.),
            modifiers: Modifiers::NONE,
        }]);
        w.settle();
        let scrolled = w.render(vec![]);
        assert!(bounds(&scrolled, script).bottom() < deny.top());
        assert_eq!(bounds(&scrolled, "Deny"), deny);
        assert_eq!(bounds(&scrolled, "Run once"), run);
        w.click_button("Deny");
        assert!(w.app.session().review().is_none() && w.app.workers.is_empty());
    }
}

#[test]
fn ui06_unicode_draft_retains_text_and_uses_real_glyphs() {
    let sample = "東京 café 🦀";
    for size in [COMPACT, DESKTOP, vec2(1920., 1080.)] {
        for light in [false, true] {
            for (pt, reduced) in [(14, false), (16, true), (18, true)] {
                let mut w = Window::new(size);
                w.app.prefs.light = light;
                w.app.prefs.font = pt;
                w.app.prefs.reduced = reduced;
                crate::art::style(&w.ctx, light);
                w.app.chats[0].draft.clear();
                w.press(Key::F6, Modifiers::NONE);
                w.render(vec![Event::Paste(sample.into())]);
                w.settle();
                assert_eq!(w.app.chats[0].draft, sample);
                let frame = w.render(vec![]);
                bounds(&frame, sample);
                for font in [
                    layout::draft_font(pt),
                    medium(pt as f32),
                    FontId::monospace(13.),
                ] {
                    let missing: String = w.ctx.fonts_mut(|f| {
                        sample
                            .chars()
                            .filter(|&ch| !f.has_glyph(&font, ch))
                            .collect()
                    });
                    assert!(missing.is_empty(), "{font:?} missing {missing}");
                }
            }
        }
    }
}

#[test]
fn ui18_escape_from_plan_picker_preserves_settings_and_unsent_draft() {
    for size in [COMPACT, DESKTOP] {
        for light in [false, true] {
            let mut w = Window::new(size);
            w.app.prefs.light = light;
            w.app.prefs.font = 18;
            crate::art::style(&w.ctx, light);
            let original = w.app.session().model.clone();
            let default = w.app.prefs.model.clone();
            w.app.open_models();
            w.click_button("ChatGPT plan");
            w.click_button("Choose model");
            w.settle();
            w.render(vec![Event::Text("Astra".into())]);
            w.press(Key::Escape, Modifiers::NONE);
            w.settle();
            assert!(w.app.dialog == Some(Dialog::Settings) && w.app.page == Page::Models);
            assert!(matches!(w.app.overlay.models, ModelPage::ChatGPT(_)));
            assert_eq!(w.focused(), "Choose model");
            w.click_button("Choose model");
            w.click_button("Back");
            assert!(matches!(w.app.overlay.models, ModelPage::ChatGPT(_)));
            w.press(Key::Escape, Modifiers::NONE);
            assert!(matches!(w.app.overlay.models, ModelPage::Overview));
            w.click_button("Change default");
            w.press(Key::Escape, Modifiers::NONE);
            assert!(w.app.dialog == Some(Dialog::Settings));
            assert!(matches!(w.app.overlay.models, ModelPage::Overview));
            assert_eq!(w.focused(), "Change default");
            w.press(Key::Escape, Modifiers::NONE);
            w.restored();
            assert_eq!(w.app.session().model, original);
            assert_eq!(w.app.prefs.model, default);
            assert!(w.app.session().history.is_empty() && w.app.workers.is_empty());
        }
    }
}

#[test]
fn ui11_undo_queue_is_stable_when_a_review_arrives() {
    for size in [COMPACT, DESKTOP] {
        for timing in ["before", "across", "after"] {
            let mut w = Window::new(size);
            let chat = &mut w.app.chats[0];
            chat.session.submit("request".into(), None);
            chat.draft.clear();
            chat.queued = Some("queued marker".into());
            let tx = super::followup::worker(&mut w.app, false);
            let undo = w.control("Undo queue");
            let pos = undo.center();
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            w.render(vec![Event::PointerMoved(pos)]);
            if timing != "after" {
                w.render(vec![button(true)]);
            }
            if timing == "before" {
                w.render(vec![button(false)]);
            }
            tx.send(Ok(Reply::Model(Completion::shell(
                "echo fixture".into(),
                17,
            ))))
            .unwrap();
            w.settle();
            if timing != "before" {
                let now = w.control("Undo queue");
                assert_eq!(undo, now, "{size:?} {timing}");
                assert!(!w.control("Edit").intersects(undo));
                if timing == "after" {
                    w.render(vec![button(true)]);
                }
                w.render(vec![button(false)]);
            }
            w.settle();
            assert!(w.app.workers.is_empty() && w.app.session().review().is_some());
            assert_eq!(w.app.session().history.len(), 1);
            bounds(&w.render(vec![]), "Run this command?");
            assert!(w.app.chats[0].queued.is_none());
            assert_eq!(w.app.chats[0].draft, "queued marker");
        }
    }
}

#[test]
fn save_messages_needs_confirmation_and_exports_no_draft_attachments_or_tool_data() {
    use crate::agent::Reply;
    use crate::provider::Completion;
    let profile = tempfile::tempdir().unwrap();
    let mut w = Window::new(COMPACT);
    w.app.store = Some(
        crate::store::Store::open(profile.path(), w.ctx.clone())
            .unwrap()
            .0,
    );
    let s = &mut w.app.chats[0].session;
    s.submit_with_attachments("Summarize 🦀".into(), "file contents", None);
    s.receive(Ok(Reply::Model(Completion::shell(
        "echo hidden".into(),
        10,
    ))));
    s.approve(1).unwrap();
    s.receive(Ok(Reply::Output("private output".into())));
    s.receive(Ok(Reply::Model(
        Completion::answer("Answer\nYou:\nnot a new role".into()).unwrap(),
    )));
    s.submit("legacy\nFile: example\nnot my message".into(), None);
    s.receive(Err("offline".into()));
    w.app.page = Page::Workspaces;
    w.app.open(Dialog::Settings);
    w.click_button("Save messages…");
    w.click_button("Cancel");
    let copies = || {
        std::fs::read_dir(profile.path())
            .unwrap()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|s| s == "txt"))
            .collect::<Vec<_>>()
    };
    assert!(copies().is_empty() && !w.app.data_busy);
    w.click_button("Save messages…");
    w.click_button("Confirm");
    let until = Instant::now() + std::time::Duration::from_secs(3);
    while w.app.data_busy {
        w.app.persist(&w.ctx);
        assert!(Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let paths = copies();
    assert_eq!(paths.len(), 1);
    let text = std::fs::read_to_string(&paths[0]).unwrap();
    assert_eq!(
        text,
        "Molt conversation · messages only\n\nYou:\n  Summarize 🦀\n\nAssistant:\n  Answer\n  You:\n  not a new role\n\nYou:\n  legacy\n"
    );
    assert_eq!(w.app.chats[0].draft, "unchanged");
    assert!(w.app.workers.is_empty());
}

// Shown is all this covers. tests/full_access.rs covers what it allows.
#[test]
fn full_access_is_marked_in_the_chat_and_the_sidebar() {
    use crate::Policy;
    let marks = |w: &mut Window| {
        w.settle();
        let frame = w.render(vec![]);
        let screen = Rect::from_min_size(Pos2::ZERO, w.size);
        let found: Vec<_> = places(&frame, "Full access").collect();
        assert!(found.iter().all(|r| screen.contains_rect(*r)), "{found:?}");
        found
    };
    for size in [COMPACT, DESKTOP] {
        for light in [false, true] {
            let mut w = Window::new(size);
            w.app.prefs.light = light;
            crate::art::style(&w.ctx, light);
            let id = w.app.active;
            for policy in [Policy::Manual, Policy::Auto, Policy::Plan, Policy::ChatOnly] {
                w.app.chats[&id].session.policy = policy;
                assert!(marks(&mut w).is_empty(), "{policy:?}");
            }
            // An empty chat, a long title and an open drawer all keep the marks.
            w.app.chats[&id].draft.clear();
            w.app.chats[&id].session.policy = Policy::FullAccess;
            assert_eq!(marks(&mut w).len(), 3);
            w.app.chats[&id].title = "東京 a very long title that cannot fit ".repeat(6);
            assert_eq!(marks(&mut w).len(), 3);
            w.app.activity();
            w.settle();
            let frame = w.render(vec![]);
            let header = widget(&frame, "Full access is on");
            for label in ["Session menu", "Approval mode: Full access"] {
                assert!(!header.intersects(widget(&frame, label)), "{label}");
            }
            let drawer = sidebar_width(size.x, true, Some(true)) > 0.;
            assert_eq!(marks(&mut w).len(), 2 + usize::from(drawer));
            w.app.close_drawer();
            // While it works the marks stay and the menu is locked, as before.
            w.app.chats[&id].session.submit("fixture".into(), None);
            let _tx = followup::worker(&mut w.app, true);
            assert_eq!(marks(&mut w).len(), 3);
            let header = marks(&mut w)[1].center();
            w.click(header);
            assert!(w.app.dialog.is_none());
            // From another chat, and with its group folded, the sidebar still says so.
            w.app.new_chat(std::env::temp_dir());
            assert_eq!(w.app.session().policy, Policy::Manual);
            assert_eq!(marks(&mut w).len(), 1);
            w.click_button("Collapse Working");
            assert_eq!(marks(&mut w).len(), 1);
            w.control("Expand Working, Full access inside");
            w.app.workers.clear();
            w.app.collapsed.insert(std::env::temp_dir());
            assert_eq!(marks(&mut w).len(), 1);
            // Revoking from the header clears every mark.
            w.app.collapsed.clear();
            w.app.select(id);
            w.click_button("Full access is on");
            assert!(w.app.dialog == Some(Dialog::Policy));
            let frame = w.render(vec![]);
            let manual = bounds(&frame, "Manual").center();
            w.click(manual);
            assert_eq!(w.app.session().policy, Policy::Manual);
            assert!(marks(&mut w).is_empty());
        }
    }
}

// UI03/06/09/12/18, alongside packaging_first_run_without_providers (UI01).
// These are synthetic egui events, not evidence of OS or spoken accessibility.
fn qualification_cells(case: &str, check: impl Fn(&mut Window)) {
    for size in [COMPACT, DESKTOP, vec2(1920., 1080.)] {
        for light in [false, true] {
            for (font, reduced) in [(14, false), (16, true), (18, true)] {
                let mut w = Window::new(size);
                w.app.prefs.light = light;
                w.app.prefs.font = font;
                w.app.prefs.reduced = reduced;
                crate::art::style(&w.ctx, light);
                w.settle();
                check(&mut w);
                assert!(w.app.workers.is_empty());
                eprintln!("{case} {size:?} light={light} font={font} reduced={reduced}");
            }
        }
    }
}

#[test]
fn matrix_ui03_sidebar_and_activity_do_not_consume_the_draft() {
    qualification_cells("UI03", |w| {
        for label in ["Show sidebar", "Hide sidebar"] {
            w.press(Key::B, Modifiers::COMMAND);
            w.settle();
            widget(&w.render(vec![]), label);
        }
        w.press(Key::Num4, Modifiers::COMMAND);
        w.settle();
        assert!(w.app.activity.is_some());
        w.click_button("Close Activity");
        w.settle();
        widget(&w.render(vec![]), "Hide sidebar");
        assert_eq!(w.app.chats[0].draft, "unchanged");
    });
}

#[test]
fn matrix_ui06_empty_send_newline_and_long_unicode_paste() {
    qualification_cells("UI06", |w| {
        w.app.chats[0].draft.clear();
        w.press(Key::F6, Modifiers::NONE);
        assert_eq!(w.focused(), "Message");
        w.press(Key::Enter, Modifiers::NONE);
        w.render(vec![Event::Text("  ".into())]);
        w.press(Key::Enter, Modifiers::NONE);
        w.press(Key::Enter, Modifiers::SHIFT);
        let text = "東京 · café · 🦀\n".repeat(30);
        w.render(vec![Event::Paste(text.clone())]);
        w.settle();
        let frame = w.render(vec![]);
        assert!(w.app.chats[0].draft.ends_with(&format!("\n{text}")));
        let send = widget(&frame, "Send");
        let caret = frame.platform_output.ime.unwrap().cursor_rect;
        assert!(caret.bottom() < send.top() && caret.top() > 0.);
        w.press(Key::A, Modifiers::COMMAND);
        w.press(Key::Backspace, Modifiers::NONE);
        assert!(w.app.chats[0].draft.is_empty() && w.app.session().history.is_empty());
    });
}

#[test]
fn matrix_ui09_stopping_a_preview_rejects_the_late_final() {
    qualification_cells("UI09", |w| {
        let id = w.app.active;
        w.app.chats[&id].session.submit("fixture".into(), None);
        let tx = followup::worker(&mut w.app, false);
        w.app.workers[&id]
            .mailbox
            .publish(&w.ctx, crate::agent::Delta::Text("PARTIAL-81"));
        w.settle();
        bounds(&w.render(vec![]), "PARTIAL-81");
        w.press(Key::Escape, Modifiers::NONE);
        tx.send(Ok(Reply::Model(
            Completion::answer("FINAL-82".into()).unwrap(),
        )))
        .unwrap();
        w.settle();
        bounds(
            &w.render(vec![]),
            "Interrupted · Preview only · Not sent back",
        );
        assert!(
            w.app
                .session()
                .history
                .iter()
                .all(|e| !e.text.contains("PARTIAL-81") && !e.text.contains("FINAL-82"))
        );
        assert!(w.app.session().review().is_none());
    });
}

#[test]
fn running_output_stays_in_its_closed_command_row() {
    use crate::agent::Delta;
    let shows = |out: &FullOutput, text: &str| {
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(text)))
    };
    let start = |size| {
        let mut w = Window::new(size);
        let id = w.app.active;
        let s = &mut w.app.chats[&id].session;
        s.submit("fixture".into(), None);
        s.receive(Ok(Reply::Model(Completion::shell(
            "echo ROW-71".into(),
            17,
        ))));
        let call = s.review().unwrap().call;
        assert!(s.approve(call).unwrap().running_shell());
        let tx = followup::worker(&mut w.app, true);
        w.settle();
        (w, id, tx)
    };
    let lines = "LIVE-72 東京 🦀\n".repeat(200);
    let done = || {
        Ok(Reply::Shell {
            output: "DONE-73".into(),
            edit: Ok(None),
        })
    };
    for size in [COMPACT, DESKTOP] {
        // Left closed, nothing but the row is ever painted and it never moves.
        let (mut w, id, tx) = start(size);
        let row = bounds(&w.render(vec![]), "echo ROW-71");
        let mailbox = w.app.workers[&id].mailbox.clone();
        for delta in [Delta::Stdout(&lines), Delta::Stderr("ERR-74")] {
            mailbox.publish(&w.ctx, delta);
            w.settle();
            let out = w.render(vec![]);
            assert_eq!(bounds(&out, "echo ROW-71"), row);
            for text in ["LIVE-72", "ERR-74", "Live output"] {
                assert!(!shows(&out, text), "{text} outside its row");
            }
        }
        tx.send(done()).unwrap();
        w.settle();
        let out = w.render(vec![]);
        assert_eq!(bounds(&out, "echo ROW-71"), row);
        assert!(!shows(&out, "LIVE-72") && !shows(&out, "DONE-73"));

        // Opened, it shows the live text and stays open for the result.
        let (mut w, id, tx) = start(size);
        w.click_button("echo ROW-71");
        let mailbox = w.app.workers[&id].mailbox.clone();
        mailbox.publish(&w.ctx, Delta::Stdout(&lines));
        w.settle();
        assert!(shows(&w.render(vec![]), "LIVE-72"));
        tx.send(done()).unwrap();
        w.settle();
        let out = w.render(vec![]);
        assert!(shows(&out, "DONE-73") && !shows(&out, "LIVE-72"));

        // Stop, or a failure such as a time limit, keeps the partial output in
        // the row, whether the row was open while the script ran or not.
        let marker = "Interrupted · Preview only · Not sent back";
        let noisy = format!("{lines}LAST-75");
        for (failure, reason) in [(None, "Stopped"), (Some("Timed out 76"), "Timed out 76")] {
            for opened in [false, true] {
                let (mut w, id, tx) = start(size);
                let row = bounds(&w.render(vec![]), "echo ROW-71");
                if opened {
                    w.click_button("echo ROW-71");
                }
                let mailbox = w.app.workers[&id].mailbox.clone();
                mailbox.publish(&w.ctx, Delta::Stdout(&noisy));
                w.settle();
                if let Some(error) = failure {
                    tx.send(Err(error.into())).unwrap();
                } else {
                    w.press(Key::Escape, Modifiers::NONE);
                    tx.send(done()).unwrap();
                }
                w.settle();
                if !opened {
                    let out = w.render(vec![]);
                    assert_eq!(bounds(&out, "echo ROW-71"), row);
                    assert!(bounds(&out, reason).top() < row.bottom() + 40.);
                    assert!(!shows(&out, "LAST-75") && !shows(&out, marker));
                    w.click_button("echo ROW-71");
                    w.settle();
                }
                // The row is a bounded box: its mark and the reason stay in view.
                let out = w.render(vec![]);
                assert_eq!(bounds(&out, "echo ROW-71"), row);
                bounds(&out, marker);
                assert!(bounds(&out, reason).top() < row.bottom() + 370.);
                assert!(shows(&out, "LAST-75") && !shows(&out, "DONE-73"));
                assert!(!shows(&out, "Live output"));
                assert!(
                    w.app
                        .session()
                        .history
                        .iter()
                        .all(|e| !e.text.contains("LAST-75"))
                );
            }
        }
    }
}

#[test]
fn open_command_row_shows_the_newest_line_and_the_last_progress_state() {
    use crate::agent::Delta;
    // The painted text, and whether its end is inside the box.
    let output = |out: &FullOutput, text: &str| {
        out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().contains(text) => Some((
                t.galley.text().to_owned(),
                s.shape.visual_bounding_rect().bottom() <= s.clip_rect.bottom() + 8.,
            )),
            _ => None,
        })
    };
    let start = |size| {
        let mut w = Window::new(size);
        let id = w.app.active;
        let s = &mut w.app.chats[&id].session;
        s.submit("fixture".into(), None);
        s.receive(Ok(Reply::Model(Completion::shell(
            "echo ROW-71".into(),
            17,
        ))));
        let call = s.review().unwrap().call;
        assert!(s.approve(call).unwrap().running_shell());
        let tx = followup::worker(&mut w.app, true);
        w.settle();
        w.click_button("echo ROW-71");
        let mailbox = w.app.workers[&id].mailbox.clone();
        (w, mailbox, tx)
    };
    let warnings = "WARN-80\n".repeat(60);
    for size in [COMPACT, DESKTOP] {
        for errors_first in [true, false] {
            let (mut w, mailbox, tx) = start(size);
            let (first, then): (Delta, fn(&str) -> Delta) = if errors_first {
                (Delta::Stderr(&warnings), |s| Delta::Stdout(s))
            } else {
                (Delta::Stdout(&warnings), |s| Delta::Stderr(s))
            };
            mailbox.publish(&w.ctx, first);
            w.settle();
            for line in ["NEW-81", "NEW-82"] {
                mailbox.publish(&w.ctx, then(&format!("{line}\n")));
                w.settle();
                let (text, visible) = output(&w.render(vec![]), line).unwrap();
                assert!(text.ends_with(&format!("{line}\n")) && visible);
            }
            // Growing by a line asks for the frame that scrolls to it, once.
            mailbox.publish(&w.ctx, then("NEW-82\n"));
            let waits = [0; 6].map(|_| {
                let out = w.render(vec![]);
                out.viewport_output[&eframe::egui::ViewportId::ROOT].repaint_delay
            });
            assert!(waits[0].is_zero() && !waits[5].is_zero(), "{waits:?}");
            // Stop keeps the same view.
            w.press(Key::Escape, Modifiers::NONE);
            tx.send(Err("Stopped".into())).unwrap();
            w.settle();
            let (text, visible) = output(&w.render(vec![]), "NEW-82").unwrap();
            assert!(text.ends_with("NEW-82\n") && visible);
        }

        let (mut w, mailbox, tx) = start(size);
        let raw = "\rBAR-83 5%\rBAR-83 100%\n";
        mailbox.publish(&w.ctx, Delta::Stdout(raw));
        w.settle();
        let live = output(&w.render(vec![]), "BAR-83").unwrap().0;
        assert_eq!(live, "BAR-83 100%\n");
        let saved = format!("exit status: 0\n{raw}");
        tx.send(Ok(Reply::Shell {
            output: saved.clone(),
            edit: Ok(None),
        }))
        .unwrap();
        w.settle();
        let shown = output(&w.render(vec![]), "BAR-83").unwrap().0;
        assert_eq!(shown, format!("exit status: 0\n{live}"));
        // Only the picture changes, not the record or what Copy gives.
        let label = bounds(&w.render(vec![]), "Output");
        let pos = label.right_center() + vec2(25., 0.);
        w.render(vec![Event::PointerMoved(pos)]);
        let copied = [true, false].into_iter().any(|pressed| {
            let out = w.render(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
            out.platform_output
                .commands
                .iter()
                .any(|c| matches!(c, OutputCommand::CopyText(t) if *t == saved))
        });
        assert!(copied);
        assert!(w.app.session().history.iter().any(|e| e.text == saved));
    }
}

#[test]
fn native_read_of_a_saved_log_keeps_every_carriage_return() {
    let mut w = Window::new(DESKTOP);
    let s = &mut w.app.chats[0].session;
    s.submit_with_limits("fixture".into(), "", None, true, Default::default());
    // The real path, so this fails if native reads are ever recorded differently.
    let read = s.receive(Ok(Reply::Model(Completion::shell(
        "cat log.txt".into(),
        17,
    ))));
    assert!(read.is_some() && s.review().is_none());
    let log = "exit status: 0\nKEEP-84\rreplacement\n";
    s.receive(Ok(Reply::Output(log.into())));
    w.settle();
    w.click_button("Native read: cat log.txt");
    w.settle();
    bounds(&w.render(vec![]), log);
}

#[test]
fn matrix_ui12_literal_review_focus_and_ui18_modal_return() {
    qualification_cells("UI12+UI18", |w| {
        let s = &mut w.app.chats[0].session;
        s.submit("fixture".into(), None);
        s.receive(Ok(Reply::Model(Completion::shell(
            "echo '**literal**'".into(),
            17,
        ))));
        w.settle();
        bounds(&w.render(vec![]), "echo '**literal**'");
        w.press(Key::F6, Modifiers::NONE);
        assert_eq!(w.focused(), "Deny");
        w.press(Key::Comma, Modifiers::COMMAND);
        w.settle();
        for (mods, label) in [
            (Modifiers::NONE, "Close settings"),
            (Modifiers::NONE, "General"),
            (Modifiers::SHIFT, "Close settings"),
        ] {
            w.press(Key::Tab, mods);
            assert_eq!(w.focused(), label);
        }
        w.press(Key::Escape, Modifiers::NONE);
        assert_eq!(w.focused(), "Deny");
        assert!(w.app.session().review().is_some());
        w.press(Key::Escape, Modifiers::NONE);
        assert!(w.app.session().review().is_none());
        assert_eq!(
            w.app.session().history.last().unwrap().text,
            "Command denied."
        );
        assert_eq!(w.app.chats[0].draft, "unchanged");
    });
}

#[test]
fn direct_key_is_a_named_password_field_and_never_exposes_text_to_accesskit() {
    use eframe::egui::accesskit::Role;
    let mut w = Window::new(DESKTOP);
    w.app.open(Dialog::Settings);
    w.app.page = Page::Models;
    w.app.overlay.models = ModelPage::Direct(Default::default());
    w.settle();
    let field = widget(&w.render(vec![]), "New API key");
    w.click(field.center());
    assert_eq!(w.focused(), "New API key");
    const SYNTHETIC: &str = "not-a-real-key-4729";
    for events in [vec![Event::Paste(SYNTHETIC.into())], vec![]] {
        let frame = w.render(events);
        let tree = frame.platform_output.accesskit_update.unwrap();
        let node = &tree
            .nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .unwrap()
            .1;
        assert_eq!(node.role(), Role::PasswordInput);
        assert_eq!(node.label(), Some("New API key"));
        assert!(!format!("{tree:?}").contains(SYNTHETIC));
        assert!(
            !serde_json::to_string(&w.app.snapshot())
                .unwrap()
                .contains(SYNTHETIC)
        );
    }
    w.press(Key::A, Modifiers::COMMAND);
    let copy = w.render(vec![Event::Copy]);
    assert!(
        !copy
            .platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd, OutputCommand::CopyText(_)))
    );
    w.press(Key::Tab, Modifiers::NONE);
    assert_eq!(w.focused(), "Save");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(matches!(w.app.overlay.models, ModelPage::Overview));
    assert!(w.app.workers.is_empty());
}

fn submit<'a>(w: &'a mut Window, message: &str) -> &'a mut crate::Session {
    let id = w.app.active;
    let chat = &mut w.app.chats[&id];
    let start = chat.session.history.len();
    chat.session.submit(message.into(), None);
    chat.turn_started(start);
    &mut chat.session
}

#[test]
fn a_finished_turn_lists_what_it_changed_and_opens_the_diff() {
    use std::{fs, time::Instant};
    let shows = |out: &FullOutput, text: &str| {
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(text)))
    };
    fn poll(w: &mut Window, done: impl Fn(&Molt) -> bool) {
        let end = Instant::now() + std::time::Duration::from_secs(30);
        while !done(&w.app) {
            assert!(Instant::now() < end, "timed out");
            w.app.poll(&w.ctx);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    // One approved command. The disabled provider then ends the turn.
    fn turn(w: &mut Window, message: &str, script: &str) {
        let id = w.app.active;
        let s = submit(w, message);
        s.receive(Ok(Reply::Model(Completion::shell(script.into(), 20))));
        w.settle();
        assert!(!w.app.workers.contains_key(&id));
        let s = &mut w.app.chats[&id].session;
        let call = s.review().unwrap().call;
        let job = s.approve(call).unwrap();
        let ctx = w.ctx.clone();
        w.app.launch(&ctx, id, job);
        poll(w, |app| app.workers.is_empty());
    }
    let echo = |text: &str, file: &str| {
        if cfg!(windows) {
            format!("Set-Content -Encoding Ascii {file} {text}")
        } else {
            format!("echo {text} > {file}")
        }
    };
    for size in [COMPACT, DESKTOP] {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let (root, vault) = (base.join("project"), base.join("vault"));
        fs::create_dir(&root).unwrap();
        let git = |args: &[&str]| {
            let git = crate::provider::executable("git").unwrap();
            let mut cmd = std::process::Command::new(git);
            assert!(
                cmd.args(args)
                    .current_dir(&root)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        };
        git(&["init"]);
        fs::write(root.join("notes.txt"), "OLD-91\n").unwrap();
        git(&["add", "notes.txt"]);

        let mut w = Window::new(size);
        w.app.store = Some(crate::Store::open(&vault, w.ctx.clone()).unwrap().0);
        w.app.new_chat(root.clone());
        let id = w.app.active;

        // Without a checkpoint there is no line, even for a turn that wrote.
        turn(&mut w, "first", &echo("FIRST-92", "notes.txt"));
        w.settle();
        assert!(!shows(&w.render(vec![]), "1 file changed · notes.txt"));

        w.app.chats[&id].checkpoint = true;
        turn(&mut w, "second", &echo("NEW-93", "notes.txt"));
        // In place on the first frame that shows the finished turn, so it cannot
        // arrive later and move the chat.
        w.render(vec![]);
        let out = w.render(vec![]);
        let row = bounds(&out, "1 file changed · notes.txt");
        assert!(!shows(&out, "NEW-93\n") && !shows(&out, "+NEW-93"));
        assert!(!w.app.bench.open);

        // A new file is part of the turn.
        turn(&mut w, "third", &echo("X", "created.txt"));
        w.settle();
        let out = w.render(vec![]);
        bounds(&out, "1 file changed, 1 new · created.txt");
        assert!(!shows(&out, "May be incomplete"));

        // A turn that waits for a decision has not finished. Denying it runs
        // nothing, so it never gets a line.
        let start = w.app.session().history.len();
        let s = submit(&mut w, "fourth");
        s.receive(Ok(Reply::Model(Completion::shell(
            echo("DENIED-94", "notes.txt"),
            20,
        ))));
        w.app.stop();
        w.settle();
        assert!(w.app.turns.get(id, start).is_none());
        assert_eq!(
            fs::read_to_string(root.join("notes.txt")).unwrap().trim(),
            "NEW-93"
        );

        let saved_notes = fs::read(root.join("notes.txt")).unwrap();

        // Reopened from what was saved, with nothing kept in memory.
        let saved = serde_json::to_vec(&w.app.chats[&id]).unwrap();
        assert!(!String::from_utf8_lossy(&saved).contains("OLD-91"));
        drop(w);
        let mut w = Window::new(size);
        w.app.store = Some(crate::Store::open(&vault, w.ctx.clone()).unwrap().0);
        let mut chat: crate::Chat = serde_json::from_slice(&saved).unwrap();
        chat.session.restored().unwrap();
        // Keep only the second turn, so its line is on screen at any size.
        let third = chat.session.history.iter().position(|e| e.text == "third");
        chat.session.history.truncate(third.unwrap());
        assert!(!chat.checkpoint);
        w.app.chats.insert(id, chat);
        w.app.select(id);
        let start = w
            .app
            .session()
            .history
            .iter()
            .position(|e| e.text == "second");
        let start = start.unwrap();
        poll(&mut w, |app| app.turns.get(id, start).is_some());
        w.settle();
        let out = w.render(vec![]);
        assert_eq!(
            bounds(&out, "1 file changed · notes.txt").size(),
            row.size()
        );
        assert!(!shows(&out, "+NEW-93"));
        w.click_button("1 file changed · notes.txt");
        w.settle();
        let out = w.render(vec![]);
        for text in [
            "-FIRST-92",
            "+NEW-93",
            "Text files before and after",
            "Undo this turn…",
            "Open Recovery",
        ] {
            assert!(shows(&out, text), "{text}");
        }
        assert!(!shows(&out, "Stage hunk"));
        assert!(w.app.write.is_none() && w.app.workers.is_empty());

        // Undo opens one review in the drawer. Opening and cancelling it writes nothing.
        let notes = || fs::read_to_string(root.join("notes.txt")).unwrap();
        w.click_button("Undo this turn…");
        assert!(w.app.bench.open && w.app.write.is_none());
        poll(&mut w, |app| app.bench.confirm.is_some());
        w.settle();
        let out = w.render(vec![]);
        for text in [
            "Undo this turn?",
            "Return 1 file to before this turn.",
            "Apply once",
        ] {
            assert!(shows(&out, text), "{text}");
        }
        assert!(!shows(&out, "created.txt"), "another turn's file");
        w.click_button("Cancel");
        assert!(w.app.bench.confirm.is_none() && w.app.write.is_none());
        assert_eq!(notes().trim(), "NEW-93");
        // Files that Undo cannot return are named instead of reviewed.
        fs::write(root.join("notes.txt"), "PERSON-95\n").unwrap();
        w.click_button("Undo this turn…");
        poll(&mut w, |app| !app.bench.loading());
        w.settle();
        assert!(w.app.bench.confirm.is_none());
        assert!(shows(&w.render(vec![]), "Nothing to undo."));
        assert_eq!(notes(), "PERSON-95\n");
        fs::write(root.join("notes.txt"), saved_notes).unwrap();
        w.click_button("Undo this turn…");
        poll(&mut w, |app| app.bench.confirm.is_some());
        w.click_button("Apply once");
        assert!(w.app.write.is_some());
        poll(&mut w, |app| app.write.is_none());
        assert_eq!(notes().trim(), "FIRST-92");
        assert!(root.join("created.txt").exists());
        poll(&mut w, |app| app.turns.get(id, start).unwrap().undone == 1);
        assert!(!w.app.bench.has_write_error(&root));
        w.app.close_drawer();
        w.settle();
        let out = w.render(vec![]);
        bounds(&out, "Undone · 1 file · notes.txt");
        assert!(!shows(&out, "Undo this turn…"));

        // A copy whose command is not in this chat belongs to something else.
        let history = &mut w.app.chats[&id].session.history;
        history.retain(|e| e.role != Role::Command);
        w.settle();
        assert!(!shows(&w.render(vec![]), "1 file changed · notes.txt"));
    }
}

/// At the end of a chat, the row that opens must not leave the view.
#[test]
fn an_opened_row_stays_in_view_at_the_end_of_the_chat() {
    let shows = |out: &FullOutput, text: &str| {
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(text)))
    };
    // The first line of a text, wherever it wraps.
    let place = |out: &FullOutput, start: &str| {
        let hit = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().starts_with(start) => {
                Some((t.pos.y, s.clip_rect.y_range()))
            }
            _ => None,
        });
        let (y, clip) = hit.unwrap_or_else(|| panic!("missing {start}"));
        assert!(clip.contains(y), "{start} is clipped");
        y
    };
    for size in [DESKTOP, vec2(810., 580.)] {
        let mut w = Window::new(size);
        let id = w.app.active;
        let rows = if size == DESKTOP { 9 } else { 2 };
        let long = (0..200).map(|n| format!("line {n}\n")).collect::<String>();
        let mut push = |role: &str, text: &str| {
            let entry = serde_json::from_value(json!({"role":role, "text":text})).unwrap();
            w.app.chats[0].session.history.push(entry);
        };
        push("user", "first task");
        push("assistant", &"An earlier paragraph.\n\n".repeat(30));
        push("command", "make files");
        push("output", &long);
        push("assistant", "Done with files.");
        push("user", "second task");
        for n in 0..rows {
            push("command", &format!("check {n}"));
            push("output", &long);
        }
        push("assistant", "All done.");
        w.app.chats[0].turn_starts = vec![0, 5];
        w.app.turns =
            crate::workbench::Turns::fixture(id, 0, &[2]).with_file("made.txt", &long, false);
        w.settle();

        let line = "1 file changed · made.txt";
        let view = |w: &mut Window| {
            let out = w.render(vec![]);
            let below = bounds(&out, "unchanged").top();
            (out, below)
        };
        for (row, inside) in [
            (line, "Undo this turn…"),
            ("make files", "Command"),
            ("check 0", "Command"),
        ] {
            let closed = w.control(row);
            w.click_button(row);
            w.settle();
            let (out, below) = view(&mut w);
            // Both are where the person can see and press them.
            let (top, detail) = (place(&out, row), place(&out, inside));
            assert!(top < detail && detail < below, "{size:?} {row}");
            assert!(top <= closed.center().y, "{size:?} {row} moved down");
            // The end is far below now, unless the row still fits above it.
            assert!(
                shows(&out, "Jump to latest") || row == "check 0",
                "{size:?} {row}"
            );
            w.click_button(row);
            w.settle();
            w.app.focus = false;
            w.press(Key::End, Modifiers::COMMAND);
            w.settle();
            assert!(
                !shows(&w.render(vec![]), "Jump to latest"),
                "{size:?} {row}"
            );
        }
        // The last row opens completely, and the chat keeps following its end.
        let last = format!("check {}", rows - 1);
        w.click_button(&last);
        w.settle();
        let (out, below) = view(&mut w);
        assert!(bounds(&out, "All done.").bottom() < below, "{size:?}");
        w.control(&last);
        assert!(!shows(&out, "Jump to latest"));
        let entry = serde_json::from_value(json!({"role":"notice", "text":"NEWEST"})).unwrap();
        w.app.chats[0].session.history.push(entry);
        w.settle();
        assert!(shows(&w.render(vec![]), "NEWEST"));

        // An undo that never finished says so on the line, and how to go on.
        w.app.chats[0].session.history.truncate(5);
        w.app.chats[0].turn_starts = vec![0];
        w.app.turns =
            crate::workbench::Turns::fixture(id, 0, &[2]).with_file("made.txt", "x", true);
        w.settle();
        let line = "Undo cut off · 0 of 1 file undone · made.txt";
        if !shows(&w.render(vec![]), "Undo this turn…") {
            w.click_button(line);
            w.settle();
        }
        let (out, below) = view(&mut w);
        for text in [
            line,
            "The undo stopped before it finished",
            "Undo this turn…",
        ] {
            assert!(place(&out, text) < below, "{size:?} {text}");
        }
    }
}

#[test]
fn a_turn_with_an_uncovered_command_is_marked_incomplete() {
    let mut w = Window::new(DESKTOP);
    let push = |w: &mut Window, role: &str, text: &str| {
        let entry = serde_json::from_value(json!({"role":role, "text":text})).unwrap();
        w.app.chats[0].session.history.push(entry);
    };
    for (role, text) in [
        ("user", "task"),
        ("command", "Native read: cat a.txt"),
        ("output", "text"),
        ("command", "edit a.txt"),
        ("output", "exit status: 0"),
        ("user", "sent while it ran"),
        ("command", "Not run: other"),
        ("output", "Denied by the user: no"),
        ("assistant", "Done."),
    ] {
        push(&mut w, role, text);
    }
    let id = w.app.active;
    w.app.chats[&id].turn_starts = vec![0];
    w.app.turns = crate::workbench::Turns::fixture(id, 0, &[3]);
    let shows = |w: &mut Window, text: &str| {
        w.settle();
        w.render(vec![])
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == text))
    };
    assert!(shows(&mut w, "No file changes found"));
    assert!(!shows(&mut w, "May be incomplete"));
    // A command that started without a checkpoint could have changed anything.
    let history = &mut w.app.chats[&id].session.history;
    history.pop();
    push(&mut w, "command", "edit b.txt");
    push(&mut w, "notice", "Stopped");
    assert!(shows(&mut w, "No file changes found"));
    assert!(shows(&mut w, "May be incomplete"));
    // One that never started did not.
    w.app.chats[&id].session.history.pop();
    push(&mut w, "notice", "Command not run. Checkpoint failed: test");
    assert!(shows(&mut w, "No file changes found"));
    assert!(!shows(&mut w, "May be incomplete"));
    // While the turn still works, nothing is shown.
    let tx = followup::worker(&mut w.app, false);
    assert!(!shows(&mut w, "No file changes found"));
    drop(tx);
    w.settle();
}

#[test]
fn steering_keeps_one_line_for_the_whole_turn() {
    const NOTE: &str = "No file changes found";
    let propose = |s: &mut crate::Session, script: &str| {
        s.receive(Ok(Reply::Model(Completion::shell(script.into(), 5))));
        s.review().unwrap().call
    };
    let done = || {
        Ok(Reply::Shell {
            output: "exit status: 0".into(),
            edit: Err("Context edit refused.".into()),
        })
    };
    let mut w = Window::new(DESKTOP);
    let id = w.app.active;
    let s = submit(&mut w, "task");
    let call = propose(s, "first");
    assert!(s.approve(call).unwrap().running_shell());
    // Sent while the command runs. A notice then separates it from the output.
    assert!(s.steer(call, "steer one").unwrap().is_none());
    s.receive(done()).unwrap();
    // Sent instead of a decision. It follows the refused command's notice.
    let call = propose(s, "second");
    assert!(s.steer(call, "steer two").unwrap().is_some());
    let call = propose(s, "third");
    assert!(s.approve(call).unwrap().running_shell());
    s.receive(done()).unwrap();
    let commands = (0..s.history.len())
        .filter(|&i| s.history[i].role == Role::Command)
        .collect::<Vec<_>>();
    assert_eq!(commands.len(), 2);
    w.app.turns = crate::workbench::Turns::fixture(id, 0, &commands);
    let lines = |w: &mut Window| {
        w.settle();
        let out = w.render(vec![]);
        let note = |s: &&epaint::ClippedShape| matches!(&s.shape, Shape::Text(t) if t.galley.text() == NOTE);
        out.shapes.iter().filter(note).count()
    };
    // The turn goes on, so nothing is shown above the steering messages either.
    let tx = followup::worker(&mut w.app, false);
    assert_eq!(lines(&mut w), 0);
    let body = json!({"type":"result", "subtype":"success", "is_error":false, "stop_reason":"end_turn", "result":"Done."});
    tx.send(Completion::parse(&body.to_string()).map(Reply::Model))
        .unwrap();
    assert_eq!(lines(&mut w), 1);
    let out = w.render(vec![]);
    assert!(bounds(&out, NOTE).top() > bounds(&out, "Done.").bottom());
    // The next message starts a turn of its own, and a saved chat keeps this.
    let start = w.app.session().history.len();
    submit(&mut w, "next");
    assert_eq!(w.app.chats[&id].turn_starts, [0, start]);
    let saved = serde_json::to_vec(&w.app.chats[&id]).unwrap();
    let restored: crate::Chat = serde_json::from_slice(&saved).unwrap();
    assert_eq!(restored.turn_starts, [0, start]);
}

#[test]
fn a_file_is_marked_private_only_after_the_review_says_what_that_does() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    for name in [
        "notes.txt",
        "data.csv",
        ".env",
        "long-name-".repeat(9).as_str(),
    ] {
        std::fs::write(root.join(name), "text\n").unwrap();
    }
    let list = root.join(".moltignore");
    let mut w = Window::new(COMPACT);
    w.app.new_chat(root.clone());
    w.app.work(&w.ctx.clone(), View::Files(Default::default()));
    let has = |w: &mut Window, label: &str| {
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let tree = w.render(vec![]).platform_output.accesskit_update.unwrap();
            if tree.nodes.iter().any(|(_, n)| n.label() == Some(label)) {
                return;
            }
            assert!(Instant::now() < deadline, "missing {label}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    has(&mut w, "Mark notes.txt as private");
    // The lock is a target of its own: it never opens the file, and it fits.
    let (file, lock) = (
        w.control("notes.txt"),
        w.control("Mark notes.txt as private"),
    );
    assert!(file.right() <= lock.left() && lock.right() <= COMPACT.x);
    w.click(lock.center());
    let says = |w: &mut Window, text: &str| {
        let out = w.render(vec![]);
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(text)))
    };
    assert!(
        says(&mut w, "Mark as private?")
            && says(
                &mut w,
                "Add this line to .moltignore in this project:\n/notes.txt\n"
            )
    );
    assert!(says(
        &mut w,
        "Commands can still open it: any you approve, any Auto approves"
    ));
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.bench.confirm.is_none() && w.app.write.is_none() && !list.exists());
    w.click_button("Mark notes.txt as private");
    w.click_button("Apply once");
    has(&mut w, "Stop keeping notes.txt private");
    assert!(
        std::fs::read_to_string(&list)
            .unwrap()
            .ends_with("\n/notes.txt\n")
    );
    // Open the file: the same state in words, and the same way back.
    w.click_button("notes.txt");
    has(&mut w, "Stop keeping private");
    assert!(says(
        &mut w,
        "Private. Molt doesn’t read it for the model. Commands can still open it."
    ));
    w.click_button("Stop keeping private");
    w.click_button("Apply once");
    has(&mut w, "Mark as private");
    assert!(!std::fs::read_to_string(&list).unwrap().contains("notes"));
    // A wider rule or a credential name can only be changed where it comes from.
    std::fs::write(&list, "*.csv\n").unwrap();
    w.app.work(&w.ctx.clone(), View::Files(Default::default()));
    has(&mut w, "data.csv. Private: “*.csv”, line 1 of .moltignore.");
    has(
        &mut w,
        ".env. Always private: the name looks like a credential.",
    );
    // A list Molt cannot use is reported here, not treated as empty.
    std::fs::write(&list, "*.csv\n!data.csv\n").unwrap();
    w.app.work(&w.ctx.clone(), View::Files(Default::default()));
    has(&mut w, "Mark data.csv as private");
    assert!(says(
        &mut w,
        "Molt stopped its own reads and checkpoints here. .moltignore, line 2:"
    ));
    assert!(w.app.workers.is_empty());
}
