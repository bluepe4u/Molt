use super::*;
use std::path::PathBuf;

pub(super) fn item(ui: &mut Ui, title: &str, detail: &str, selected: bool) -> Response {
    let c = colors(!ui.visuals().dark_mode);
    let (r, hit) = ui.allocate_exact_size(
        vec2(
            ui.available_width(),
            if detail.is_empty() { 31. } else { 46. },
        ),
        Sense::click(),
    );
    hit.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, hit.enabled(), selected, title)
    });
    focus_ring(ui, &hit);
    let p = ui.painter();
    if selected || hit.hovered() {
        p.rect_filled(r, 7., c.hover);
    }
    let clip = p.with_clip_rect(r.shrink2(vec2(10., 0.)).intersect(ui.clip_rect()));
    text(
        &clip,
        r.left_center() + vec2(11., if detail.is_empty() { 0. } else { -8. }),
        title,
        13.,
        c.ink,
    );
    if !detail.is_empty() {
        text(
            &clip,
            r.left_center() + vec2(11., 9.),
            detail,
            11.5,
            c.muted,
        );
    }
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

/// A shared, non-interactive empty-state header for the native drawers.
pub(crate) fn empty_state(ui: &mut Ui, glyph: Icon, title: &str, hint: &str) {
    let c = colors(!ui.visuals().dark_mode);
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 7.;
        let (tile, _) = ui.allocate_exact_size(Vec2::splat(42.), Sense::hover());
        ui.painter().rect_filled(tile, 12., c.hover);
        icon(ui.painter(), tile.center(), glyph, c.muted);
        ui.add_space(3.);
        ui.label(RichText::new(title).font(bold(14.)));
        ui.label(RichText::new(hint).size(12.5).color(c.muted));
    });
}

pub(crate) fn primary(label: &str, light: bool) -> Button<'_> {
    let c = colors(light);
    Button::new(RichText::new(label).font(bold(12.5)).color(c.bg))
        .fill(c.ink)
        .stroke(Stroke::NONE)
        .corner_radius(8.)
}

pub(crate) fn tool(ui: &mut Ui, kind: Icon, tip: &str) -> bool {
    let c = colors(!ui.visuals().dark_mode);
    let (r, hit) = ui.allocate_exact_size(Vec2::splat(28.), Sense::click());
    named_button(ui, &hit, tip);
    if hit.hovered() || hit.has_focus() {
        ui.painter().rect_filled(r, 7., c.hover);
    }
    icon(
        ui.painter(),
        r.center(),
        kind,
        if hit.hovered() { c.ink } else { c.muted },
    );
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
}

pub(crate) fn segments(ui: &mut Ui, labels: &[&str], active: usize) -> Option<usize> {
    segment_bar(ui, labels, active, labels.len())
}

pub(crate) fn segment_bar(
    ui: &mut Ui,
    labels: &[&str],
    active: usize,
    enabled: usize,
) -> Option<usize> {
    let c = colors(!ui.visuals().dark_mode);
    let mut pick = None;
    let n = labels.len() as f32;
    let available = ui.available_width();
    let font = FontId::proportional(if available < 332. && labels.len() > 4 {
        11.5
    } else {
        12.5
    });
    let widths: Vec<_> = labels
        .iter()
        .map(|s| {
            ui.painter()
                .layout_no_wrap(s.to_string(), font.clone(), c.ink)
                .size()
                .x
        })
        .collect();
    let total = widths.iter().sum::<f32>();
    let padding = ((available - total - 4.) / n).clamp(6., 21.);
    let width = (total + n * padding + 4.).min(available);
    let (r, group) = ui.allocate_exact_size(vec2(width, 30.), Sense::hover());
    ui.painter().rect_filled(r, 9., c.hover);
    let mut x = r.left() + 2.;
    for (i, (label, w)) in labels.iter().zip(widths).enumerate() {
        let width = (w + padding) * (width - 4.) / (total + n * padding);
        let segment = Rect::from_min_size(pos2(x, r.top() + 2.), vec2(width, 26.));
        x += width;
        let live = i < enabled;
        let res = ui.interact(
            segment,
            group.id.with(i),
            if live { Sense::click() } else { Sense::hover() },
        );
        let res = if live {
            res.on_hover_cursor(CursorIcon::PointingHand)
        } else {
            res.on_hover_text("Preview only")
        };
        res.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, live, i == active, *label)
        });
        if live && res.has_focus() {
            ui.painter()
                .rect_stroke(segment, 7., Stroke::new(1_f32, c.muted), StrokeKind::Inside);
        }
        if i == active || (live && res.hovered()) {
            ui.painter().rect_filled(
                segment,
                7.,
                c.faint
                    .gamma_multiply(if i == active { 0.32 } else { 0.14 }),
            );
        }
        ui.painter().text(
            segment.center(),
            Align2::CENTER_CENTER,
            label,
            font.clone(),
            if !live {
                c.faint
            } else if i == active {
                c.ink
            } else {
                c.muted
            },
        );
        if live && res.clicked() {
            pick = Some(i);
        }
    }
    pick
}

enum Target {
    Chat(usize),
    Project(PathBuf),
    New,
    Drawer(View),
    Activity,
    Settings,
}
impl Molt {
    pub(super) fn activity_panel(&mut self, ui: &mut Ui, r: Rect, filter: usize) {
        let c = self.palette();
        let mut panel = space(ui, r.shrink2(vec2(18., 12.)));
        let ui = &mut panel;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Activity").font(bold(15.)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Close, "Close Activity") {
                    self.close_drawer();
                }
            });
        });
        ui.add_space(6.);
        ui.separator();
        ui.add_space(4.);
        if let Some(tab) = segments(
            ui,
            &["Running", "Failed", "Needs you", "All", "Blocked"],
            filter,
        ) {
            self.activity = Some(tab);
        }
        ui.add_space(16.);
        let mut ids: Vec<_> = (0..self.chats.len())
            .filter(|&idx| {
                let chat = &self.chats[idx];
                !chat.archived
                    && (!chat.session.history.is_empty() || chat.tree.is_some())
                    && match filter {
                        0 => self.running(idx),
                        1 => chat.session.history.last().is_some_and(|e| {
                            e.role == Role::Notice
                                && !matches!(e.text.as_str(), "Stopped" | "Command denied.")
                        }),
                        2 => chat.session.review().is_some(),
                        4 => chat.session.blocked(),
                        _ => true,
                    }
            })
            .collect();
        ids.sort_by_key(|&i| std::cmp::Reverse(self.chats[i].updated));
        let terminals: Vec<_> = self
            .bench
            .terminals
            .running()
            .filter(|_| matches!(filter, 0 | 3))
            .map(PathBuf::from)
            .collect();
        if ids.is_empty() && terminals.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(44.);
                ui.weak(
                    [
                        "No conversations running",
                        "No failures",
                        "No commands awaiting review",
                        "No activity yet",
                        "No auto review blocks",
                    ][filter],
                );
            });
        }
        ScrollArea::vertical()
            .id_salt("activity")
            .show_named(ui, "activity", |ui| {
                for root in terminals {
                    let name = format!("Terminal · {}", folder(&root));
                    if item(ui, &name, &root.display().to_string(), false)
                        .on_hover_text(root.display().to_string())
                        .clicked()
                    {
                        if let Some(i) = self.chats.iter().position(|c| {
                            !c.archived && !c.trashed && !c.retired && c.session.cwd() == root
                        }) {
                            self.select(i);
                        } else {
                            self.new_chat(root);
                        }
                        self.work(ui.ctx(), View::Terminal);
                        return;
                    }
                }
                for idx in ids {
                    let chat = &self.chats[idx];
                    let session = &chat.session;
                    let (r, hit) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 84.), Sense::click());
                    named_button(ui, &hit, chat.title());
                    let p = ui.painter();
                    if hit.hovered() {
                        p.rect_filled(r, 9., c.raised);
                    }
                    let review = session.review().is_some();
                    p.circle_filled(
                        r.min + vec2(13., 19.),
                        4.,
                        if review {
                            CORAL
                        } else if self.running(idx) {
                            Color32::from_rgb(198, 122, 248)
                        } else {
                            c.muted
                        },
                    );
                    let elapsed = session.meter.elapsed_s;
                    p.text(
                        r.right_top() + vec2(-10., 19.),
                        Align2::RIGHT_CENTER,
                        format!("{}:{:02}", elapsed / 60, elapsed % 60),
                        FontId::proportional(12.),
                        c.muted,
                    );
                    line(
                        p,
                        r.min + vec2(28., 19.),
                        r.width() - 91.,
                        chat.title(),
                        bold(13.),
                        c.ink,
                    );
                    let meta = format!(
                        "{}  ·  {}  ·  {} call{}",
                        chat.tree
                            .as_ref()
                            .map(|tree| tree.branch())
                            .unwrap_or_else(|| folder(session.cwd())),
                        session.model.label(),
                        session.meter.calls,
                        if session.meter.calls == 1 { "" } else { "s" }
                    );
                    line(
                        p,
                        r.min + vec2(28., 40.),
                        r.width() - 38.,
                        &meta,
                        FontId::proportional(12.),
                        c.muted,
                    );
                    let note = if review {
                        "Waiting for your approval"
                    } else {
                        session
                            .history
                            .last()
                            .map_or("Ready in isolated worktree", |e| e.text.as_str())
                    };
                    line(
                        p,
                        r.min + vec2(28., 63.),
                        r.width() - 38.,
                        note,
                        FontId::proportional(12.),
                        if review { c.accent } else { c.faint },
                    );
                    let hit = hit
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(chat.title());
                    if hit.clicked() {
                        self.select(idx);
                        break;
                    }
                }
            });
    }
    pub(super) fn turn_rail(&self, ui: &mut Ui, left: f32, r: Rect) -> Option<usize> {
        let turns: Vec<_> = self
            .session()
            .history
            .iter()
            .enumerate()
            .filter(|(_, e)| e.role == Role::User)
            .collect();
        let c = self.palette();
        let mut jump = None;
        let h = (turns.len() as f32 * 14.).min(r.height() - 12.);
        if turns.len() < 2 {
            return None;
        }
        let mut rail = space(
            ui,
            Rect::from_center_size(pos2(left + 16., r.center().y), vec2(25., h)),
        );
        rail.spacing_mut().item_spacing.y = 0.;
        ScrollArea::vertical()
            .id_salt(("turns", self.active))
            .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show_named(&mut rail, "turns", |ui| {
                for (i, (idx, entry)) in turns.iter().enumerate() {
                    let (r, hit) = ui.allocate_exact_size(vec2(24., 14.), Sense::click());
                    named_button(
                        ui,
                        &hit,
                        &format!("Go to turn {} of {}", i + 1, turns.len()),
                    );
                    let last = i + 1 == turns.len();
                    ui.painter().circle_filled(
                        r.center(),
                        if hit.hovered() || last { 3.5 } else { 2.5 },
                        if last || hit.hovered() {
                            c.ink
                        } else {
                            c.faint
                        },
                    );
                    if hit
                        .on_hover_text(format!(
                            "{}\n{} of {}",
                            shorten(&entry.text, 95),
                            i + 1,
                            turns.len()
                        ))
                        .clicked()
                    {
                        jump = Some(*idx);
                    }
                }
            });
        jump
    }
    pub(super) fn palette_dialog(&mut self, ui: &mut Ui) {
        ui.weak("Go anywhere");
        let res = ui.add(
            TextEdit::singleline(&mut self.search)
                .desired_width(f32::INFINITY)
                .margin(vec2(10., 10.))
                .hint_text("Search sessions, projects and actions…"),
        );
        let res = named_input(res, "Search sessions, projects and actions");
        let keyboard = res.has_focus() || res.lost_focus();
        if !std::mem::replace(&mut self.overlay.input_initialized, true) {
            res.request_focus();
        }
        if res.changed() {
            self.overlay.cursor = 0;
        }
        let query = self.search.to_lowercase();
        let matches = |s: &str| s.to_lowercase().contains(&query);
        let mut rows = vec![];
        let mut ids: Vec<_> = (0..self.chats.len()).collect();
        ids.sort_by_key(|&i| std::cmp::Reverse(self.chats[i].updated));
        for i in ids {
            let chat = &self.chats[i];
            let path = folder(chat.session.cwd());
            if chat.trashed
                || (chat.session.history.is_empty()
                    && chat.title.is_empty()
                    && chat.draft.is_empty()
                    && chat.attachments.is_empty()
                    && chat.session.boundaries.is_empty())
            {
                continue;
            }
            if matches(chat.title())
                || matches(&path)
                || chat.session.history.iter().any(|e| matches(&e.text))
            {
                let detail = if chat.archived {
                    format!("{path}  ·  Archived, open to restore")
                } else {
                    path
                };
                rows.push((
                    "Sessions",
                    shorten(chat.title(), 75),
                    detail,
                    Target::Chat(i),
                ));
            }
        }
        for path in self.projects() {
            let s = path.display().to_string();
            if matches(&s) {
                rows.push(("Projects", folder(&path), s, Target::Project(path)));
            }
        }
        for (title, note, action) in [
            ("New conversation", "Current folder", Target::New),
            (
                "Files",
                "Side panel",
                Target::Drawer(View::Files(Default::default())),
            ),
            ("Changes", "Side panel", Target::Drawer(View::Changes)),
            ("Git", "Side panel", Target::Drawer(View::History)),
            (
                "Terminal",
                "Run a local command",
                Target::Drawer(View::Terminal),
            ),
            (
                "Web preview",
                "Open a local port in your browser",
                Target::Drawer(View::Web),
            ),
            ("Activity", "Side panel", Target::Activity),
            ("Settings", "Preferences", Target::Settings),
        ] {
            if matches(title) {
                rows.push(("Actions", title.into(), note.into(), action));
            }
        }
        let (up, down, enter) = ui.input(|i| {
            (
                keyboard && i.key_pressed(Key::ArrowUp),
                keyboard && i.key_pressed(Key::ArrowDown),
                keyboard && i.key_pressed(Key::Enter),
            )
        });
        let n = rows.len().max(1);
        self.overlay.cursor = (self.overlay.cursor + usize::from(down) + n - usize::from(up)) % n;
        let mut chosen = None;
        let c = self.palette();
        ScrollArea::vertical()
            .max_height((ui.ctx().content_rect().height() - 180.).min(495.))
            .auto_shrink([false, true])
            .show_named(ui, "search results", |ui| {
                if rows.is_empty() {
                    ui.weak("No matches");
                }
                let mut section = "";
                for (i, (group, title, note, action)) in rows.into_iter().enumerate() {
                    if section != group {
                        section = group;
                        ui.add_space(6.);
                        ui.weak(group);
                    }

                    let (r, hit) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
                    named_button(ui, &hit, &format!("{title} · {note}"));
                    let p = ui.painter();
                    if hit.gained_focus()
                        || hit.hovered() && !up && !down && ui.input(|i| i.pointer.is_moving())
                    {
                        self.overlay.cursor = i;
                    }
                    let selected = self.overlay.cursor == i;
                    if selected {
                        p.rect_filled(r, 7., c.hover);
                    }
                    let kind = match action {
                        Target::Chat(_) => Icon::Chat,
                        Target::Project(_) => Icon::Folder,
                        Target::New => Icon::Plus,
                        Target::Settings => Icon::Settings,
                        Target::Activity => Icon::Activity,
                        Target::Drawer(View::Web) => Icon::Globe,
                        Target::Drawer(View::Terminal) => Icon::Terminal,
                        Target::Drawer(View::History) => Icon::Branch,
                        Target::Drawer(_) => Icon::Work,
                    };
                    icon(p, r.left_center() + vec2(16., 0.), kind, c.muted);
                    line(
                        p,
                        r.left_center() + vec2(32., 0.),
                        r.width() - 220.,
                        &title,
                        FontId::proportional(13.),
                        c.ink,
                    );
                    let mut detail = text::LayoutJob::simple_singleline(
                        note,
                        FontId::proportional(12.),
                        c.muted,
                    );
                    detail.wrap = text::TextWrapping::truncate_at_width(168.);
                    let detail = p.layout_job(detail);
                    p.galley(
                        r.right_center() - vec2(detail.size().x + 10., detail.size().y * 0.5),
                        detail,
                        c.muted,
                    );
                    let hit = hit.on_hover_cursor(CursorIcon::PointingHand);
                    if selected && (up || down || res.changed()) {
                        hit.scroll_to_me(None);
                    }
                    if hit.clicked() || (enter && selected) {
                        chosen = Some(action);
                    }
                }
            });
        ui.weak("↑ ↓  to choose      Enter  to open      Esc  to close");
        if let Some(target) = chosen {
            ui.close();
            match target {
                Target::Chat(i) => self.select(i),
                Target::Project(p) => self.new_chat(p),
                Target::New => self.new_chat(self.session().cwd().to_owned()),
                Target::Drawer(v) => self.work(ui.ctx(), v),
                Target::Activity => {
                    self.bench.hide();
                    self.activity = Some(0);
                }
                Target::Settings => self.open(Dialog::Settings),
            }
        }
    }
}
