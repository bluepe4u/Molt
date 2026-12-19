use super::panels::{item, segments};
use super::*;
use crate::agent::{Details, Meter};

fn usage_details(ui: &mut Ui, d: &Details, calls: usize) {
    ui.horizontal_wrapped(|ui| {
        for (label, n) in [
            ("Uncached input", d.input),
            ("Cache read", d.read),
            ("Cache write", d.write),
            ("Output", d.output),
        ] {
            ui.weak(label);
            ui.strong(n.to_string());
            ui.add_space(8.);
        }
    });
    if d.review_calls > 0 {
        ui.weak(format!(
            "Includes {} auto-review calls · {} input (with cache) · {} output",
            d.review_calls, d.review_input, d.review_output
        ));
    }
    ui.weak(if d.reasoning_calls == 0 {
        "Reasoning tokens not reported".into()
    } else {
        format!(
            "Reasoning: {} included in output · reported for {} of {calls} calls",
            d.reasoning, d.reasoning_calls
        )
    });
    if d.calls < calls {
        ui.weak(format!(
            "Token breakdown available for {} of {calls} calls. Earlier history has totals only.",
            d.calls
        ));
    }
    let missing = d
        .calls
        .saturating_sub(d.reported_calls.saturating_add(d.estimated_calls));
    if missing > 0 {
        ui.weak(format!(
            "{missing} calls without a reported price or API bill estimate."
        ));
    }
}
fn equivalent_label(d: &Details) -> String {
    if d.equivalent_calls == 0 {
        "Not priced".into()
    } else {
        format!("~${:.6}", d.equivalent_usd)
    }
}
fn comparison(ui: &mut Ui, d: &Details) {
    if d.cli_calls == 0 {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.strong("API equivalent");
        ui.label(RichText::new(equivalent_label(d)).strong());
        ui.weak(format!(
            "{} of {} CLI calls",
            d.equivalent_calls, d.cli_calls
        ));
    });
    ui.weak("Claude Code and Codex at API rates · Not a charge or plan limit");
}
fn estimate_label(d: &Details) -> String {
    if d.estimated_calls > 0 {
        format!("~${:.6}", d.estimated_usd)
    } else {
        "Not priced".into()
    }
}

use crate::provider::{CodexStatus, Gateway, Model, Protocol, Provider};
use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::AtomicBool, mpsc},
};
#[derive(Default)]
pub(super) struct ApiForm {
    pub(super) protocol: usize,
    pub(super) port: String,
    pub(super) id: String,
}
#[derive(Default)]
pub(super) struct CodexPanel {
    status: Option<CodexStatus>,
    worker: Option<ConnectionJob>,
}
struct ConnectionJob {
    sign_in: bool,
    stop: Arc<AtomicBool>,
    result: mpsc::Receiver<CodexStatus>,
    handle: std::thread::JoinHandle<()>,
}
impl Drop for CodexPanel {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl CodexPanel {
    fn cancel(&mut self) {
        if let Some(job) = self.worker.take() {
            job.stop.store(true, Ordering::Relaxed);
        }
    }
    fn start(&mut self, ctx: &eframe::egui::Context, sign_in: bool) {
        if self.worker.is_some() || (sign_in && self.status != Some(CodexStatus::SignedOut)) {
            return;
        }
        let ctx = ctx.clone();
        let (tx, result) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let handle = std::thread::spawn(move || {
            let status = if cfg!(test) {
                CodexStatus::SignedOut
            } else {
                crate::provider::codex_connection(sign_in, &signal)
            };
            let _ = tx.send(status);
            ctx.request_repaint();
        });
        self.worker = Some(ConnectionJob {
            sign_in,
            stop,
            result,
            handle,
        });
        self.status = None;
    }
    // Shutdown only. Normal dismissal signals the worker without blocking a UI frame.
    pub(super) fn shutdown(&mut self) {
        if let Some(job) = self.worker.take() {
            job.stop.store(true, Ordering::Relaxed);
            let _ = job.handle.join();
        }
    }
    #[cfg(test)]
    pub(super) fn simulate(&mut self, status: CodexStatus) {
        self.cancel();
        self.status = Some(status);
    }
    fn poll(&mut self, ctx: &eframe::egui::Context) {
        if let Some(job) = &self.worker {
            match job.result.try_recv() {
                Err(mpsc::TryRecvError::Empty) => (),
                result => {
                    self.status = Some(result.unwrap_or(CodexStatus::CheckFailed));
                    self.worker = None;
                }
            }
        } else if self.status.is_none() {
            self.start(ctx, false);
        }
    }
    fn show(&mut self, ui: &mut Ui, choose: bool) -> bool {
        use CodexStatus::*;
        let signing_in = self.worker.as_ref().is_some_and(|job| job.sign_in);
        let note = match self.status {
            None if signing_in => "Finish signing in in your browser. Keep this page open.",
            None => "Checking Codex…",
            Some(Missing) => "Install the official Codex CLI, then check again.",
            Some(SignedOut) => "Codex opens your browser to sign in with ChatGPT.",
            Some(Connected) => "Connected via Codex",
            Some(OtherLogin) => "Different login detected. Switch to ChatGPT in Codex first.",
            Some(CheckFailed) => "Couldn’t verify Codex. Run codex login status and retry.",
            Some(LoginFailed) => {
                "Sign-in didn’t finish. Try codex login in a terminal, then refresh."
            }
        };
        let mut open = false;
        let color = palette(ui);
        let mut row = |ui: &mut Ui| {
            setting(ui, "OpenAI · ChatGPT", note, |ui| match self.status {
                None if signing_in => {
                    if ui.button("Cancel").clicked() {
                        self.cancel();
                        self.status = Some(SignedOut);
                    }
                }
                None => (),
                Some(status) => {
                    if status == SignedOut
                        && ui
                            .button("Sign in")
                            .on_hover_text("Open the official Codex browser sign-in")
                            .clicked()
                    {
                        self.start(ui.ctx(), true);
                    }
                    if status == Missing {
                        ui.hyperlink_to(
                            "Install Codex",
                            "https://developers.openai.com/codex/cli/",
                        );
                    }
                    if status == Connected && choose {
                        open = ui.button("Choose model").clicked();
                    }
                    if ui.button("Refresh").clicked() {
                        self.start(ui.ctx(), false);
                    }
                }
            })
        };
        if choose {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(22., 71.), Sense::hover());
                provider_icon(ui.painter(), r.center(), Provider::OpenAI, color);
                ui.vertical(row);
            });
        } else {
            row(ui);
        }
        open
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Page {
    #[default]
    General,
    Appearance,
    Shortcuts,
    Models,
    Context,
    Mcp,
    Skills,
    Usage,
    Workspaces,
    Trash,
    About,
}
use Page::*;
const PAGES: [(Page, &str, &str, &str); 11] = [
    (
        General,
        "Settings",
        "General",
        "How conversations behave, and when Molt asks for your attention.",
    ),
    (
        Appearance,
        "",
        "Appearance",
        "Theme, type and spacing. Changes apply to every window.",
    ),
    (Shortcuts, "", "Shortcuts", "Keys for what you do most."),
    (
        Models,
        "",
        "Models",
        "The model new conversations use, and how Molt reaches it. Open conversations keep theirs.",
    ),
    (
        Context,
        "",
        "Context",
        "Inspect what the next request will include and compare it with the full history.",
    ),
    (
        Mcp,
        "Tools",
        "MCP servers",
        "Preview only. No MCP servers can be started or connected in this build.",
    ),
    (
        Skills,
        "",
        "Skills",
        "Reusable instructions for particular kinds of tasks. Preview only.",
    ),
    (
        Usage,
        "Data",
        "Usage",
        "Reported model usage and list-price estimates, separate from subscription limits.",
    ),
    (
        Workspaces,
        "",
        "Workspaces",
        "Project folders, conversation exports and local backups.",
    ),
    (
        Trash,
        "",
        "Trash",
        "Restore conversations or permanently empty Trash.",
    ),
    (About, "Molt", "About", ""),
];
// Catalog entries are presentation, not dispatchable provider or credential types.
const CONNECTIONS: [(&str, &str, Option<Provider>); 4] = [
    ("Claude Code", "Anthropic", Some(Provider::Claude)),
    ("Codex / ChatGPT", "OpenAI", Some(Provider::OpenAI)),
    ("Gemini / Antigravity", "Google", None),
    ("Ollama", "Local server", Some(Provider::Ollama)),
];
fn palette(ui: &Ui) -> Palette {
    colors(!ui.visuals().dark_mode)
}
fn section(ui: &mut Ui, title: &str) {
    ui.add_space(23.);
    ui.label(RichText::new(title).font(bold(14.)));
    ui.add_space(4.);
}
fn group(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let c = palette(ui);
    Frame::new()
        .fill(c.side)
        .corner_radius(14.)
        .stroke(Stroke::new(1_f32, c.edge))
        .inner_margin(Margin::symmetric(18, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.;
            body(ui);
        });
}
fn setting(ui: &mut Ui, title: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
    let c = palette(ui);
    let w = ui.available_width();
    let (r, hit) = ui.allocate_exact_size(
        vec2(w, if desc.is_empty() { 60. } else { 71. }),
        Sense::hover(),
    );
    let mut options = ui.new_child(
        UiBuilder::new()
            .max_rect(r)
            .layout(Layout::right_to_left(Align::Center)),
    );
    control(&mut options);
    let width = (options.min_rect().left() - r.left() - 14.).max(12.);
    let p = ui.painter();
    let mut heading =
        text::LayoutJob::simple_singleline(title.into(), FontId::proportional(14.), c.ink);
    heading.wrap = text::TextWrapping::truncate_at_width(width);
    let heading = p.layout_job(heading);
    let mut note = text::LayoutJob::simple(desc.into(), FontId::proportional(12.5), c.muted, width);
    note.wrap.max_rows = 2;
    let note = p.layout_job(note);
    let height = heading.size().y
        + if desc.is_empty() {
            0.
        } else {
            note.size().y + 4.
        };
    let at = r.left_center() - vec2(0., height * 0.5);
    if heading.elided || note.elided {
        hit.on_hover_text(format!("{title}\n{desc}"));
    }
    if !desc.is_empty() {
        p.galley(at + vec2(0., heading.size().y + 4.), note, c.muted);
    }
    p.galley(at, heading, c.ink);
    if r.top() > ui.max_rect().top() + 1. {
        p.hline(r.x_range(), r.top(), Stroke::new(1_f32, c.edge));
    }
}
fn switch(ui: &mut Ui, title: &str, on: &mut bool) {
    let (r, hit) = ui.allocate_exact_size(vec2(40., 23.), Sense::click());
    if hit.clicked() {
        *on = !*on;
    }
    hit.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, hit.enabled(), *on, title));
    focus_ring(ui, &hit);
    hit.on_hover_cursor(CursorIcon::PointingHand);
    ui.painter().rect_filled(
        r,
        12.,
        if *on {
            Color32::from_rgb(43, 112, 241)
        } else {
            palette(ui).hover
        },
    );
    ui.painter().circle_filled(
        pos2(
            if *on {
                r.right() - 11.5
            } else {
                r.left() + 11.5
            },
            r.center().y,
        ),
        9.,
        Color32::WHITE,
    );
}
fn preview_toggle(ui: &mut Ui, title: &str, note: &str) {
    setting(ui, title, note, |ui| {
        ui.add_enabled_ui(false, |ui| switch(ui, title, &mut false));
        ui.weak("Preview");
    });
}
fn preview(ui: &mut Ui, title: &str, note: &str, value: &str) {
    setting(ui, title, note, |ui| {
        ui.add_enabled(false, Button::new(value).min_size(vec2(106., 30.)))
            .on_disabled_hover_text("Preview only");
    });
}
fn empty(ui: &mut Ui, label: &str) {
    group(ui, |ui| {
        ui.add_space(30.);
        ui.vertical_centered(|ui| {
            ui.weak(label);
        });
        ui.add_space(30.);
    });
}
fn card(ui: &mut Ui, idx: usize, title: &str, sub: &str, selected: bool) -> Response {
    let c = palette(ui);
    let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 78.), Sense::click());
    hit.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, hit.enabled(), selected, title)
    });
    focus_ring(ui, &hit);
    let col = [
        CORAL,
        Color32::from_rgb(80, 201, 165),
        Color32::from_rgb(104, 151, 255),
        c.ink,
    ][idx];
    let p = ui.painter();
    p.rect(
        r,
        13.,
        if hit.hovered() { c.hover } else { c.side },
        Stroke::new(1_f32, if selected { col } else { c.edge }),
        StrokeKind::Inside,
    );
    let at = r.left_center() + vec2(28., 0.);
    match idx {
        0 => {
            for i in 0..7 {
                let v = Vec2::angled(i as f32 * std::f32::consts::PI / 7.) * 10.;
                p.line_segment([at - v, at + v], Stroke::new(2_f32, col));
            }
        }
        1 => {
            for i in 0..6 {
                p.circle_stroke(
                    at + Vec2::angled(i as f32 * std::f32::consts::PI / 3.) * 5.,
                    5.,
                    Stroke::new(1.3_f32, col),
                );
            }
        }
        2 => {
            for s in [-1., 1.] {
                p.add(Shape::convex_polygon(
                    vec![
                        at + vec2(0., -11.),
                        at + vec2(s * 11., 0.),
                        at + vec2(0., 11.),
                    ],
                    col,
                    Stroke::NONE,
                ));
            }
        }
        _ => {
            icon(p, at, Icon::Chat, col);
        }
    }
    let w = r.width() - 61.;
    line(
        p,
        r.left_center() + vec2(50., -10.),
        w,
        title,
        bold(14.),
        c.ink,
    );
    line(
        p,
        r.left_center() + vec2(50., 11.),
        w,
        sub,
        FontId::proportional(12.),
        c.muted,
    );
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!("{title}\n{sub}"))
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum DataAction {
    Export,
    Backup,
    Recover,
    Forget,
    Empty,
}

impl DataAction {
    fn confirmation(self, count: usize) -> String {
        match self {
            Self::Export => "Export the open chat as plaintext JSON, including its draft, working context, project path and command output?".into(),
            Self::Backup => "Replace sessions.manual.json with all current chats (including Trash), drafts and preferences?".into(),
            Self::Recover => "Add all manual backup chats to Trash as new copies? Current chats and preferences stay intact. Duplicate usage totals are excluded.".into(),
            Self::Forget => "Permanently remove sessions.manual.json? Current sessions and migration backups are unaffected.".into(),
            Self::Empty => format!("Permanently remove {count} trashed conversations? Backups and exports are not erased."),
        }
    }
}
impl Molt {
    fn local_data(&mut self, ui: &mut Ui, trash: bool) {
        use crate::store::Task;
        use DataAction::*;
        section(ui, "Local data");
        ui.weak("Plaintext in ~/.molt · One manual backup, kept until you replace or delete it. Migration backups are separate.");
        let idle = self.write.is_none()
            && self.workers.is_empty()
            && self
                .chats
                .iter()
                .all(|chat| chat.session.review().is_none());
        let count = self.chats.iter().filter(|chat| chat.trashed).count();
        let enabled = idle && self.store.is_some() && !self.data_busy;
        if self.store.is_none() {
            ui.weak("Unavailable in a temporary window.");
        } else if !idle {
            ui.weak("Finish all active turns and reviews first.");
        } else if self.data_busy {
            ui.weak("Working…");
        }
        if let Some(note) = &self.data_note {
            ui.add(Label::new(note).selectable(true).wrap());
        }
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (action, label) in [
                    (Export, "Export chat…"),
                    (Backup, "Save backup…"),
                    (Recover, "Recover…"),
                    (Forget, "Delete backup…"),
                    (Empty, "Empty Trash…"),
                ] {
                    if (trash && action != Empty) || (!trash && action == Empty) {
                        continue;
                    }
                    if ui
                        .add_enabled(action != Empty || count > 0, Button::new(label))
                        .clicked()
                    {
                        self.overlay.data = Some(action);
                    }
                }
            });
            if let Some(action) = self.overlay.data {
                ui.label(action.confirmation(count));
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        self.overlay.data = None;
                    }
                    let yes = if matches!(action, Empty | Forget) {
                        "Delete permanently"
                    } else {
                        "Confirm"
                    };
                    if ui.button(yes).clicked() && enabled {
                        self.overlay.data = None;
                        let task = match action {
                            Export => Task::Export(Box::new(self.chats[self.active].clone())),
                            Backup => Task::Backup(self.snapshot()),
                            Recover => Task::Recover,
                            Forget => Task::Forget,
                            Empty => {
                                self.empty_trash();
                                return;
                            }
                        };
                        self.data_busy = self.store.as_ref().is_some_and(|store| store.queue(task));
                        self.data_note =
                            (!self.data_busy).then(|| "Storage busy. Please try again.".into());
                    }
                });
            }
        });
    }
    pub(crate) fn empty_trash(&mut self) {
        if self.data_busy
            || self.write.is_some()
            || !self.workers.is_empty()
            || self.chats[self.active].trashed
            || self.chats.iter().any(|c| c.session.review().is_some())
        {
            return;
        }
        self.active -= self.chats[..self.active]
            .iter()
            .filter(|c| c.trashed)
            .count();
        self.chats.retain(|c| !c.trashed);
        self.acknowledged = None;
        self.interrupted.clear();
        self.summaries.clear();
        self.shell_times.clear();
        self.data_note = None;
        self.dirty();
    }
}

impl Molt {
    pub(super) fn settings(&mut self, ui: &mut Ui, height: f32) {
        let c = self.palette();
        let size = vec2(ui.available_width(), height);
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut rail = r;
        rail.set_width((size.x * 0.222).max(170.));
        ui.painter().rect_filled(
            rail,
            CornerRadius {
                nw: 19,
                sw: 19,
                ..Default::default()
            },
            c.side,
        );
        ui.painter()
            .vline(rail.right(), rail.y_range(), Stroke::new(1_f32, c.edge));
        // Register Close first for Tab. Keep its whole column out of the scroll
        // viewport (including its drag surface and floating scrollbar).
        let close = Rect::from_center_size(r.right_top() + vec2(-34., 34.), Vec2::splat(34.));
        if glyph_in(ui, close, "Close settings", Icon::Close, c) {
            ui.close();
            return;
        }
        let mut menu = space(ui, rail.shrink2(vec2(14., 20.)));
        ScrollArea::vertical().id_salt("settings-rail").show_named(
            &mut menu,
            "settings pages",
            |ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                for (page, group, title, _) in PAGES {
                    if !group.is_empty() {
                        if page != General {
                            ui.add_space(17.);
                        }
                        let (r, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::hover());
                        text(
                            ui.painter(),
                            r.left_center() + vec2(11., 0.),
                            group,
                            12.,
                            c.faint,
                        );
                    }
                    let (r, hit) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 35.), Sense::click());
                    hit.widget_info(|| {
                        WidgetInfo::selected(
                            WidgetType::SelectableLabel,
                            hit.enabled(),
                            self.page == page,
                            title,
                        )
                    });
                    focus_ring(ui, &hit);
                    if self.page == page || hit.hovered() {
                        ui.painter().rect_filled(
                            r,
                            8.,
                            if self.page == page {
                                c.faint.gamma_multiply(0.33)
                            } else {
                                c.hover
                            },
                        );
                    }
                    text(
                        ui.painter(),
                        r.left_center() + vec2(12., 0.),
                        title,
                        14.,
                        if self.page == page { c.ink } else { c.muted },
                    );
                    if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.page = page;
                        self.picker = Default::default();
                        self.overlay = Default::default();
                    }
                }
            },
        );
        let inset = ((r.width() - rail.width() - 720.) * 0.5).max(30.);
        let gutter = r.right() - close.left() + 8.;
        let mut area = space(
            ui,
            Rect::from_min_max(rail.right_top() + vec2(inset, 6.), r.max - vec2(gutter, 6.)),
        );
        ScrollArea::vertical()
            .id_salt((
                "preferences",
                self.page as u8,
                self.overlay.connections,
                self.overlay.api.is_some(),
                self.overlay.direct.is_some(),
                self.overlay.connection,
            ))
            .auto_shrink([false, false])
            .show_named(&mut area, "settings content", |ui| {
                ui.set_width(ui.available_width() - (inset - gutter).max(8.));
                ui.add_space(if height > 600. { 56. } else { 32. });
                ui.spacing_mut().item_spacing.y = 6.;
                let (_, _, title, note) = PAGES[self.page as usize];
                ui.label(RichText::new(title).font(bold(26.)));
                if !note.is_empty() {
                    ui.add(Label::new(RichText::new(note).color(c.muted).size(13.)).wrap());
                }
                ui.add_space(8.);
                self.settings_page(ui);
                ui.add_space(52.);
            });
    }
    fn settings_page(&mut self, ui: &mut Ui) {
        match self.page {
            General => {
                section(ui, "Conversation");
                group(ui, |ui| {
                    setting(
                        ui,
                        "Start in Plan mode",
                        "New conversations answer without running commands.",
                        |ui| switch(ui, "Start in Plan mode", &mut self.prefs.plan),
                    );
                    preview_toggle(
                        ui,
                        "Progress updates",
                        "Brief updates before tools, at key findings and when work goes quiet.",
                    );
                    preview(
                        ui,
                        "Apply progress updates to",
                        "",
                        "New conversations  ·  Preview",
                    );
                    preview_toggle(
                        ui,
                        "Next question",
                        "A suggested next message after a reply. Nothing is sent automatically.",
                    );
                    preview(
                        ui,
                        "Apply next-question suggestions to",
                        "",
                        "New conversations  ·  Preview",
                    );
                    preview(
                        ui,
                        "Open files in",
                        "The editor used by Open in editor.",
                        "System  ·  Preview",
                    );
                });
                section(ui, "Notifications");
                group(ui, |ui| {
                    preview_toggle(
                        ui,
                        "When a reply is ready",
                        "Background conversations show an unread indicator.",
                    )
                });
                section(ui, "Commands and network");
                group(ui, |ui| {
                    if item(
                        ui,
                        if self.overlay.network {
                            "Hide details   ↑"
                        } else {
                            "Show limits and policies   ↓"
                        },
                        "",
                        false,
                    )
                    .clicked()
                    {
                        self.overlay.network = !self.overlay.network;
                    }
                    if self.overlay.network {
                        for (title, desc, value) in [
                            (
                                "Command timeout",
                                "Chosen per proposal, shown before you approve.",
                                "1–600 s",
                            ),
                            ("Model timeout", "Per inference.", "300 s"),
                            ("Request retries", "No automatic retries or fallback.", "0"),
                            (
                                "Shell environment",
                                "Commands inherit the local environment.",
                                "System",
                            ),
                        ] {
                            setting(ui, title, desc, |ui| {
                                ui.weak(value);
                            });
                        }
                    }
                });
                ui.weak("Every shell script requires a new decision. Auto inspect is opt-in for one conversation and resets on restart.");
            }
            Appearance => {
                section(ui, "Appearance");
                group(ui, |ui| {
                    setting(ui, "Theme", "Choose the window colors.", |ui| {
                        if let Some(i) =
                            segments(ui, &["Dark", "Light"], usize::from(self.prefs.light))
                        {
                            self.prefs.light = i == 1;
                        }
                    });
                    setting(ui, "Density", "Room between messages.", |ui| {
                        if let Some(i) = segments(
                            ui,
                            &["Comfortable", "Compact"],
                            usize::from(self.prefs.compact),
                        ) {
                            self.prefs.compact = i == 1;
                        }
                    });
                });
                section(ui, "Text");
                group(ui, |ui| {
                    setting(ui, "Font", "Conversations and the message box.", |ui| {
                        ui.weak("DM Sans");
                    });
                    setting(ui, "Font size", "", |ui| {
                        named_input(
                            ui.add(
                                DragValue::new(&mut self.prefs.font)
                                    .range(12..=18)
                                    .suffix(" px"),
                            ),
                            "Font size",
                        );
                    });
                });
                section(ui, "Language");
                group(ui, |ui| {
                    setting(ui, "Language", "Molt’s interface language.", |ui| {
                        ui.weak("English");
                    })
                });
                section(ui, "Pip");
                group(ui, |ui| {
                    setting(ui, "Reduce motion", "Skip the welcome animation.", |ui| {
                        switch(ui, "Reduce motion", &mut self.prefs.reduced)
                    });
                    setting(ui, "Opening animation", "", |ui| {
                        if ui
                            .add_enabled(
                                !self.reduced() && self.workers.is_empty(),
                                Button::new("Replay intro"),
                            )
                            .clicked()
                        {
                            self.splash = Some(Instant::now());
                            ui.close();
                            self.sidebar = true;
                            ui.ctx().request_repaint();
                        }
                    });
                });
            }
            Shortcuts => {
                let modifier = if cfg!(target_os = "macos") {
                    "⌘"
                } else {
                    "Ctrl + "
                };
                group(ui, |ui| {
                    for (label, key) in [
                        ("New conversation", "N"),
                        ("Go anywhere", "K"),
                        ("Settings", ","),
                        ("Show or hide the sidebar", "B"),
                        ("Files", "1"),
                        ("Git", "2"),
                        ("Terminal", "3"),
                        ("Activity", "4"),
                        ("Send", "Enter"),
                        ("New line", "Shift + Enter"),
                        ("Jump to latest", "Ctrl / ⌘ + End"),
                        ("Close, stop or deny", "Esc"),
                    ] {
                        let k = if key.len() == 1 {
                            format!("{modifier}{key}")
                        } else {
                            key.to_owned()
                        };
                        setting(ui, label, "", |ui| {
                            ui.add(
                                Button::new(k)
                                    .corner_radius(14.)
                                    .min_size(vec2(76., 29.))
                                    .sense(Sense::hover()),
                            );
                        });
                    }
                });
            }
            Models => self.models(ui),
            Context => {
                section(ui, "Context management");
                group(ui, |ui| {
                    setting(
                        ui,
                        "Working context",
                        "The model can edit earlier messages through a reviewed shell command.",
                        |ui| {
                            ui.label(format!("{} entries", self.session().context_len()));
                        },
                    );
                    setting(
                        ui,
                        "Conversation history",
                        "Context edits do not change your original messages or command history.",
                        |ui| {
                            ui.label(format!("{} entries", self.session().history.len()));
                        },
                    );
                    setting(
                        ui,
                        "Last model input",
                        "Reported for this conversation.",
                        |ui| {
                            ui.label(format!("{} tokens", self.session().meter.context));
                        },
                    );
                });
                ui.weak(
                    "No automatic summarization. Molt keeps the last accepted context if an edit fails.",
                );
                section(ui, "Next model input");
                if self.running(self.active) {
                    ui.weak("Available when the current turn ends.");
                } else {
                    ui.weak("Working transcript, runtime metadata and draft including attached text. Provider wrappers and system instructions are separate. Nothing is sent.");
                    ui.collapsing("Inspect input", |ui| {
                        match self.session().preview(&self.chats[self.active].message()) {
                            Ok(body) => {
                                if ui.small_button("Copy input").clicked() {
                                    ui.ctx().copy_text(body.clone());
                                }
                                ui.add(
                                    Label::new(RichText::new(body).monospace().size(12.))
                                        .selectable(true)
                                        .wrap(),
                                );
                            }
                            Err(e) => {
                                ui.weak(e);
                            }
                        }
                    });
                }
            }
            Mcp => {
                section(ui, "Servers");
                empty(ui, "No MCP servers yet.");
                section(ui, "Add a server");
                group(ui, |ui| {
                    preview(ui, "Name", "How the model refers to it.", "Server name");
                    preview(
                        ui,
                        "Command or address",
                        "What starts it, or its HTTPS address.",
                        "Not available",
                    );
                    preview(
                        ui,
                        "Environment",
                        "No credentials are collected.",
                        "Not available",
                    );
                });
                ui.add_enabled(false, Button::new("Add server"));
            }
            Skills => {
                section(ui, "Your skills");
                ui.horizontal(|ui| {
                    ui.add_enabled(false, Button::new("Import…"));
                    ui.add_enabled(false, Button::new("New skill"));
                });
                empty(ui, "No skills yet. Importing SKILL.md is not available.");
                section(ui, "Instructions for every conversation");
                group(ui, |ui| {
                    preview(
                        ui,
                        "AGENTS.md",
                        "Project instructions are not automatically loaded.",
                        "Preview",
                    )
                });
            }
            Usage => self.usage(ui),
            Workspaces => {
                self.local_data(ui, false);
                section(ui, "Folders");
                group(ui, |ui| {
                    for path in self.projects() {
                        let count = self
                            .chats
                            .iter()
                            .filter(|c| c.session.cwd() == path && !c.archived)
                            .count();
                        if item(
                            ui,
                            &format!("{}  ·  {count} sessions", folder(&path)),
                            &path.display().to_string(),
                            false,
                        )
                        .clicked()
                        {
                            self.new_chat(path);
                        }
                    }
                    if item(ui, "+    Add a project…", "", false).clicked() {
                        self.pick_folder();
                    }
                });
                ui.weak("A project is a folder you choose. Molt does not create a separate worktree or delete your project files.");
            }
            Trash => {
                self.local_data(ui, true);
                let mut any = false;
                for i in 0..self.chats.len() {
                    let chat = &self.chats[i];
                    if chat.trashed {
                        any = true;
                        if item(ui, &shorten(chat.title(), 60), "Open to restore", false).clicked()
                        {
                            self.select(i);
                        }
                    }
                }
                if !any {
                    empty(ui, "Trash is empty.");
                }
                ui.weak("Archived conversations are separate. Find them in Go anywhere.");
            }
            About => self.about(ui),
        }
    }
    fn api_settings(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("API gateways").font(bold(15.)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Back").clicked() {
                    self.overlay.api = None;
                }
            });
        });
        let Some(form) = &mut self.overlay.api else {
            return;
        };
        ui.weak("Use your own trusted local gateway. It handles authentication and API charges. Never enter keys here. Saving sends no request.");
        ui.add_space(6.);
        if let Some(i) = segments(ui, &["Anthropic", "OpenAI", "Gemini"], form.protocol)
            && i != form.protocol
        {
            form.protocol = i;
            form.id.clear();
        }
        let protocol = Protocol::ALL[form.protocol];
        ui.add_space(6.);
        ui.horizontal(|ui| {
            ui.monospace("127.0.0.1:");
            named_input(
                ui.add(
                    TextEdit::singleline(&mut form.port)
                        .hint_text("Port")
                        .desired_width(68.)
                        .char_limit(5),
                ),
                "Gateway port",
            );
            named_input(
                ui.add(
                    TextEdit::singleline(&mut form.id)
                        .hint_text("Model ID")
                        .desired_width(f32::INFINITY)
                        .char_limit(128),
                ),
                "Gateway model ID",
            );
        });
        let gateway = Gateway {
            protocol,
            port: form.port.parse().unwrap_or_default(),
        };
        let model = gateway.model(form.id.trim()).ok();
        let duplicate = model
            .as_ref()
            .is_some_and(|m| self.prefs.gateways.contains(m));
        if duplicate {
            ui.weak("This gateway and model are already listed.");
        } else if !form.port.is_empty() && gateway.port == 0 {
            ui.weak("Enter a port between 1 and 65535.");
        } else if !form.id.is_empty() && gateway.port != 0 && model.is_none() {
            ui.weak(
                "Use a model ID (letters, numbers, dots, dashes or underscores), not a URL or key.",
            );
        } else {
            ui.weak(format!("POST {}", protocol.stream_path("{model}")));
        }
        let can_add = model.is_some() && !duplicate;
        if ui
            .add_enabled(can_add, Button::new("Add API model"))
            .clicked()
            && let Some(model) = model
        {
            self.prefs.gateways.push(model);
            form.id.clear();
        }
        if !self
            .prefs
            .gateways
            .iter()
            .any(|m| matches!(m.provider, Provider::Api(_)))
        {
            return;
        }
        section(ui, "Available in new chats");
        let mut remove = None;
        group(ui, |ui| {
            for model in &self.prefs.gateways {
                let Provider::Api(g) = model.provider else {
                    continue;
                };
                setting(
                    ui,
                    &model.id,
                    &format!("{} · 127.0.0.1:{}", g.protocol.name(), g.port),
                    |ui| {
                        ui.push_id((g, &model.id), |ui| {
                            let busy = self.chats.iter().enumerate().any(|(i, c)| {
                                c.session.model.same_route_model(model) && self.running(i)
                            });
                            if ui
                                .add_enabled(!busy, Button::new("Remove"))
                                .on_hover_text(
                                    "Keep chat history. Re-add the same endpoint and ID to resume.",
                                )
                                .clicked()
                            {
                                remove = Some(model.clone());
                            }
                        })
                        .inner
                    },
                );
            }
        });
        if let Some(model) = remove {
            self.prefs.forget_gateway(&model);
        }
    }
    fn reviewers(&mut self, ui: &mut Ui) {
        ui.add_space(16.);
        ui.strong("Auto reviewers");
        ui.weak("One model per connection. Review calls use the same billing route as the chat. Small local models are weak reviewers. Unavailable models require your decision.");
        let mut routes = Provider::ACTIVE.to_vec();
        for m in &self.prefs.gateways {
            if !routes.contains(&m.provider) {
                routes.push(m.provider);
            }
        }
        for route in routes {
            let Some(default) = route.reviewer(None) else {
                continue;
            };
            let current = self.prefs.reviewer_id(route).map(str::to_owned);
            let mut selected = current.clone();
            let name = match route {
                Provider::Api(g) => format!("{} :{}", route.name(), g.port),
                Provider::Direct(_) => format!("{} direct", route.name()),
                _ => route.name().to_owned(),
            };
            let default_label = format!("Default · {}", default.id);
            ui.horizontal_wrapped(|ui| {
                ui.label(name);
                ComboBox::from_id_salt(("reviewer", route))
                    .selected_text(current.as_ref().unwrap_or(&default_label))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut selected, None, &default_label);
                        let ids: std::collections::BTreeSet<_> = route
                            .catalog()
                            .map(str::to_owned)
                            .chain(
                                self.prefs
                                    .gateways
                                    .iter()
                                    .chain(&self.prefs.recent)
                                    .chain(&self.prefs.favorites)
                                    .filter(|m| m.provider == route)
                                    .map(|m| m.id.clone()),
                            )
                            .collect();
                        for id in ids {
                            if id != default.id && route.reviewer(Some(&id)).is_some() {
                                ui.selectable_value(&mut selected, Some(id.to_owned()), id);
                            }
                        }
                    });
            });
            if selected != current {
                self.prefs.reviewers.retain(|m| m.provider != route);
                if let Some(model) = selected.as_deref().and_then(|id| route.reviewer(Some(id))) {
                    self.prefs.reviewers.push(model);
                }
            }
        }
    }
    fn models(&mut self, ui: &mut Ui) {
        if self.overlay.direct.is_some() {
            self.direct_settings(ui);
            return;
        }
        if self.overlay.api.is_some() {
            self.api_settings(ui);
            return;
        }
        self.overlay.codex.poll(ui.ctx());
        let provider = self.prefs.model.provider;
        let index = CONNECTIONS
            .iter()
            .position(|(_, _, p)| *p == Some(provider));
        let openai_ready = self
            .overlay
            .connection
            .is_some_and(|i| CONNECTIONS[i].2 == Some(Provider::OpenAI))
            && self.overlay.codex.status == Some(CodexStatus::Connected);
        if self.overlay.connection.is_none() {
            ui.add_space(18.);
            if let Some(index) = index {
                if card(
                    ui,
                    index,
                    self.prefs.model.label(),
                    &format!("{}  ·  New conversations", provider.name()),
                    false,
                )
                .clicked()
                {
                    self.overlay.connection = Some(index);
                    self.overlay.connections = true;
                    self.picker = Default::default();
                }
            } else {
                ui.weak("Legacy default unavailable. Choose a supported default before sending.");
            }
            ui.add_space(24.);
        }
        ui.horizontal(|ui| {
            let adding = self.overlay.connections;
            ui.label(
                RichText::new(if openai_ready {
                    "OpenAI · ChatGPT"
                } else if adding {
                    "Add a connection"
                } else {
                    "Your connections"
                })
                .font(bold(14.)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        Button::new(if adding { "Back" } else { "+   Add connection" })
                            .frame(false),
                    )
                    .clicked()
                {
                    self.overlay.connections = !adding;
                    self.overlay.connection = None;
                    self.picker = Default::default();
                }
                if ui.button("Direct API").clicked() {
                    self.overlay.direct = Some(Default::default());
                }
                if ui.button("API gateways").clicked() {
                    self.overlay.api = Some(ApiForm::default());
                }
            });
        });
        if !self.overlay.connections {
            for (i, (name, _, route)) in CONNECTIONS.iter().enumerate() {
                let Some(p) = route else {
                    continue;
                };
                if *p == Provider::OpenAI {
                    group(ui, |ui| {
                        if self.overlay.codex.show(ui, true) {
                            self.overlay.connections = true;
                            self.overlay.connection = Some(i);
                            self.picker = Default::default();
                        }
                    });
                    continue;
                }
                let source = if *p != Provider::Ollama {
                    "Official CLI"
                } else {
                    "127.0.0.1:11434"
                };
                let status = if provider == *p {
                    "Default"
                } else {
                    "Choose model"
                };
                if card(ui, i, name, &format!("{source}  ·  {status}"), false).clicked() {
                    self.overlay.connections = true;
                    self.overlay.connection = Some(i);
                }
            }
            if !self.prefs.gateways.is_empty() {
                ui.weak(format!(
                    "{} API models configured · Separate billing",
                    self.prefs.gateways.len()
                ));
            }
            ui.weak("Connections are rechecked before sending. Model availability depends on your plan.");
            self.reviewers(ui);
            return;
        }
        if !openai_ready {
            ui.weak("Choose a service. API gateways are separate from subscription access.");
            for pair in [0, 2] {
                ui.columns(2, |cols| {
                    for (offset, col) in cols.iter_mut().enumerate() {
                        let i = pair + offset;
                        let (name, _, route) = CONNECTIONS[i];
                        let desc = match route {
                            Some(Provider::Ollama) => "Local server",
                            Some(_) => "CLI  ·  API",
                            None => "Direct API · Gateway",
                        };
                        if card(col, i, name, desc, self.overlay.connection == Some(i)).clicked() {
                            self.overlay.connection = Some(i);
                            self.picker = Default::default();
                        }
                    }
                });
            }
        }
        if let Some(i) = self.overlay.connection {
            let (name, api, route) = CONNECTIONS[i];
            if openai_ready {
                ui.weak("Connected via Codex. Choose a default for new conversations.");
            } else {
                section(ui, name);
            }
            if !openai_ready && route != Some(Provider::Ollama) {
                group(ui, |ui| {
                    if route == Some(Provider::OpenAI) {
                        self.overlay.codex.show(ui, false);
                    } else if route.is_some() {
                        setting(
                            ui,
                            "Subscription via Claude Code",
                            "Fable: Max subscription or Pro usage credits. Checked before sending.",
                            |ui| {
                                ui.label("Official CLI");
                            },
                        );
                    } else {
                        preview(
                            ui,
                            "Subscription",
                            "Provider sign-in is not implemented.",
                            "Preview",
                        );
                    }
                    setting(
                        ui,
                        &format!("{api} · Direct API"),
                        "OS credential store · Separate billing",
                        |ui| {
                            if ui.button("Direct HTTPS").clicked() {
                                self.overlay.direct = Some(super::direct::DirectForm::new(i));
                            }
                        },
                    );
                    setting(
                        ui,
                        &format!("{api} API"),
                        "Local gateway · Separate billing",
                        |ui| {
                            if ui.button("Configure API").clicked() {
                                self.overlay.api = Some(ApiForm {
                                    protocol: i,
                                    ..Default::default()
                                });
                            }
                        },
                    );
                });
            }
            if let Some(provider) = route {
                ui.add_space(10.);
                if provider != Provider::OpenAI {
                    ui.weak(provider.instructions());
                } else if self.overlay.codex.status != Some(CodexStatus::Connected) {
                    return;
                }
                let model = self.picker.default_choice.clone().unwrap_or_else(|| {
                    if self.prefs.model.provider == provider {
                        self.prefs.model.clone()
                    } else {
                        Model::new(provider)
                    }
                });
                let reduced = self.reduced();
                let choice = ui
                    .scope(|ui| {
                        self.picker.controls(
                            ui,
                            &model,
                            true,
                            &mut self.prefs,
                            if openai_ready && ui.ctx().content_rect().height() < 700. {
                                240.
                            } else {
                                320.
                            },
                            reduced,
                        )
                    })
                    .inner;
                let model = choice.unwrap_or(model);
                self.picker.default_choice = Some(model.clone());
                if ui.button("Use for new conversations").clicked() {
                    self.prefs.remember(&model);
                    self.prefs.model = model;
                    self.overlay = Default::default();
                    self.picker = Default::default();
                }
            }
        }
    }
    fn usage(&mut self, ui: &mut Ui) {
        section(ui, "Plan limits");
        group(ui, |ui| {
            ui.add_space(13.);
            self.plan_limits(ui);
            ui.add_space(13.);
        });
        let mut totals: BTreeMap<&str, Meter> = BTreeMap::new();
        let mut details = Details::default();
        let mut tokens = 0_u64;
        let mut calls = 0_usize;
        let mut cost = None;
        let mut conversations = 0;
        for chat in &self.chats {
            if !chat.session.usage.is_empty() {
                conversations += 1;
            }
            for (key, m) in &chat.session.usage {
                let row = totals.entry(key).or_default();
                row.tokens = row.tokens.saturating_add(m.tokens);
                row.calls = row.calls.saturating_add(m.calls);
                row.details.add(&m.details);
                details.add(&m.details);
                if let Some(price) = m.list_usd {
                    *row.list_usd.get_or_insert(0.) += price;
                    *cost.get_or_insert(0.) += price;
                }
                tokens = tokens.saturating_add(m.tokens);
                calls = calls.saturating_add(m.calls);
            }
        }
        section(ui, "All saved conversations");
        group(ui, |ui| {
            ui.add_space(14.);
            ui.columns(2, |cols| {
                cols[0].weak("Reported list price");
                cols[0].label(
                    RichText::new(
                        cost.map_or_else(|| "Not reported".into(), |v| format!("${v:.6}")),
                    )
                    .font(bold(19.)),
                );
                cols[1].weak("Estimated API cost");
                cols[1].label(RichText::new(estimate_label(&details)).font(bold(19.)));
            });
            if details.cli_calls > 0 {
                ui.add_space(12.);
                comparison(ui, &details);
            }
            ui.add_space(16.);
            ui.columns(3, |columns| {
                for (col, (title, value)) in columns.iter_mut().zip([
                    ("Conversations", conversations.to_string()),
                    ("Model calls", calls.to_string()),
                    ("Tokens", tokens.to_string()),
                ]) {
                    col.weak(title);
                    col.label(RichText::new(value).font(bold(17.)));
                }
            });
            ui.add_space(12.);
            if calls > 0 {
                usage_details(ui, &details, calls);
                ui.add_space(10.);
            }
            ui.separator();
            setting(
                ui,
                "Local token goal",
                "For tracking only. Not a billing limit.",
                |ui| {
                    named_input(
                        ui.add(
                            DragValue::new(&mut self.prefs.budget)
                                .range(0..=1_000_000_000)
                                .speed(1000),
                        ),
                        "Local token goal",
                    );
                },
            );
            if self.prefs.budget > 0 {
                ui.add(
                    ProgressBar::new(tokens as f32 / self.prefs.budget as f32).show_percentage(),
                );
            }
        });
        section(ui, "By model");
        if totals.is_empty() {
            empty(ui, "No usage reported yet.");
        } else {
            group(ui, |ui| {
                let c = palette(ui);
                let colors = [
                    CORAL,
                    Color32::from_rgb(104, 151, 255),
                    Color32::from_rgb(59, 184, 144),
                    Color32::from_rgb(170, 121, 226),
                ];
                ui.horizontal_top(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(168., 180.), Sense::hover());
                    let p = ui.painter();
                    let at = r.center();
                    p.circle_stroke(at, 67., Stroke::new(17_f32, c.hover));
                    let mut angle = -std::f32::consts::FRAC_PI_2;
                    for (idx, m) in totals.values().enumerate() {
                        let arc = std::f32::consts::TAU * (m.tokens as f32 / tokens.max(1) as f32);
                        if arc > 0. {
                            let steps = (arc * 23.).ceil() as usize;
                            p.add(Shape::line(
                                (0..=steps)
                                    .map(|n| {
                                        at + Vec2::angled(angle + arc * n as f32 / steps as f32)
                                            * 67.
                                    })
                                    .collect(),
                                Stroke::new(17_f32, colors[idx % colors.len()]),
                            ));
                        }
                        angle += arc;
                    }
                    p.text(
                        at - vec2(0., 8.),
                        Align2::CENTER_CENTER,
                        format!("{}", totals.len()),
                        bold(22.),
                        c.ink,
                    );
                    p.text(
                        at + vec2(0., 13.),
                        Align2::CENTER_CENTER,
                        "Models",
                        FontId::proportional(12.),
                        c.muted,
                    );
                    ui.vertical(|ui| {
                        ui.add_space(if totals.len() == 1 { 52. } else { 10. });
                        for (idx, (label, m)) in totals.iter().enumerate() {
                            let calls = m.calls;
                            let count = m.tokens;
                            let cost = m
                                .list_usd
                                .map_or_else(|| estimate_label(&m.details), |v| format!("${v:.6}"));
                            let pos = ui.cursor().min;
                            ui.painter().circle_filled(
                                pos + vec2(5., 35.),
                                4.,
                                if tokens == 0 {
                                    c.faint
                                } else {
                                    colors[idx % colors.len()]
                                },
                            );
                            ui.indent(idx, |ui| {
                                setting(
                                    ui,
                                    label,
                                    &format!(
                                        "{calls} call{}  ·  {count} tokens",
                                        if calls == 1 { "" } else { "s" }
                                    ),
                                    |ui| {
                                        ui.label(cost);
                                    },
                                )
                            });
                        }
                    });
                });
            });
        }
        for (label, m) in totals {
            ui.collapsing(label, |ui| {
                usage_details(ui, &m.details, m.calls);
                comparison(ui, &m.details);
                if m.details.estimated_calls > 0 {
                    ui.weak(format!(
                        "{} · {} calls at catalog rates",
                        estimate_label(&m.details),
                        m.details.estimated_calls
                    ));
                }
            });
        }
        ui.weak("Reported prices and API estimates are separate. Text rates from models.dev (2026-12-18), not invoices. Credits, discounts, gateway fees and verification requests are excluded.");
    }
    fn about(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(64., 60.), Sense::hover());
            pip(ui.painter(), r.center(), 0.64, 0.3, 0., Vec2::ZERO);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(format!("Molt {}", env!("CARGO_PKG_VERSION"))).font(bold(15.)),
                );
                ui.weak("One loop, one shell. Inspired by Microsoft Freehand.");
            });
        });
        section(ui, "Where things are");
        group(ui, |ui| {
            setting(
                ui,
                "Settings and conversations",
                "~/.molt/sessions.json  ·  local plaintext",
                |ui| {
                    if ui.button("Copy path").clicked()
                        && let Some(home) = std::env::home_dir()
                    {
                        ui.ctx()
                            .copy_text(home.join(".molt/sessions.json").display().to_string());
                    }
                },
            );
            setting(
                ui,
                "Project",
                &self.session().cwd().display().to_string(),
                |ui| {
                    if ui.button("Copy path").clicked() {
                        ui.ctx()
                            .copy_text(self.session().cwd().display().to_string());
                    }
                },
            );
        });
        section(ui, "Local process");
        group(ui, |ui| {
            for (title, value) in [
                ("Status", format!("{} workers", self.workers.len())),
                ("Process", format!("PID {}", std::process::id())),
                (
                    "Platform",
                    format!("{} · {}", std::env::consts::OS, std::env::consts::ARCH),
                ),
                (
                    "Persistence",
                    if self.store.is_some() {
                        "Local"
                    } else {
                        "Temporary"
                    }
                    .into(),
                ),
            ] {
                setting(ui, title, "", |ui| {
                    ui.weak(value);
                });
            }
        });
        section(ui, "Help");
        group(ui, |ui| {
            setting(
                ui,
                "Diagnostics",
                "Version, platform and worker count only.",
                |ui| {
                    if ui.button("Copy diagnostics").clicked() {
                        ui.ctx().copy_text(format!(
                            "Molt {} / {} {} / {} workers",
                            env!("CARGO_PKG_VERSION"),
                            std::env::consts::OS,
                            std::env::consts::ARCH,
                            self.workers.len()
                        ));
                    }
                },
            );
            setting(
                ui,
                "Message box",
                "Copy this draft to the clipboard.",
                |ui| {
                    if ui.button("Copy draft").clicked() {
                        ui.ctx().copy_text(self.chats[self.active].message());
                    }
                },
            );
        });
        ui.hyperlink_to(
            "Project, licenses and documentation",
            "https://github.com/bluepe4u/Molt",
        );
    }
}

#[cfg(test)]
mod connection_tests {
    use super::*;
    #[test]
    fn leaving_settings_cancels_the_login_worker() {
        let ctx = eframe::egui::Context::default();
        let mut panel = CodexPanel::default();
        panel.start(&ctx, true);
        assert!(panel.worker.is_none());
        panel.simulate(CodexStatus::SignedOut);
        panel.start(&ctx, true);
        let stop = panel.worker.as_ref().unwrap().stop.clone();
        assert!(!stop.load(Ordering::Relaxed));
        drop(panel);
        assert!(stop.load(Ordering::Relaxed));
    }
}
