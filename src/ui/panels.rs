use super::*;
use std::path::PathBuf;

pub(crate) fn item(ui: &mut Ui, title: &str, detail: &str, selected: bool) -> Response {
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
    row_fill(ui, &hit, selected);
    let inset = 11.;
    let width = r.width() - 2. * inset - if selected { 22. } else { 0. };
    let at = r.left_center() + vec2(inset, 0.);
    name_line(
        p,
        at - vec2(0., if detail.is_empty() { 0. } else { 9. }),
        width,
        title,
        FontId::proportional(type_scale::BODY),
        c.ink,
    );
    if !detail.is_empty() {
        name_line(
            p,
            at + vec2(0., 9.),
            width,
            detail,
            FontId::proportional(type_scale::CAPTION),
            c.muted,
        );
    }
    if selected {
        icon(p, r.right_center() - vec2(16., 0.), Icon::Check, c.accent);
    }
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

/// A shared, non-interactive empty-state header for the native drawers.
pub(crate) fn empty_state(ui: &mut Ui, glyph: Icon, title: &str, hint: &str) {
    let c = colors(!ui.visuals().dark_mode);
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = gap::SM;
        let (tile, _) = ui.allocate_exact_size(Vec2::splat(42.), Sense::hover());
        ui.painter().rect_filled(tile, 12., c.hover);
        icon(ui.painter(), tile.center(), glyph, c.muted);
        ui.add_space(3.);
        ui.label(RichText::new(title).font(bold(type_scale::LABEL)));
        ui.label(RichText::new(hint).size(type_scale::BODY).color(c.muted));
    });
}

pub(crate) fn primary(label: &str, light: bool) -> Button<'_> {
    let c = colors(light);
    Button::new(
        RichText::new(label)
            .font(bold(type_scale::BODY))
            .color(c.bg),
    )
    .fill(c.ink)
    .stroke(Stroke::NONE)
    .corner_radius(8.)
}

pub(crate) fn tool(ui: &mut Ui, kind: Icon, tip: &str) -> bool {
    let c = colors(!ui.visuals().dark_mode);
    let (r, hit) = ui.allocate_exact_size(Vec2::splat(28.), Sense::click());
    named_button(ui, &hit, tip);
    row_fill(ui, &hit, false);
    icon(
        ui.painter(),
        r.center(),
        kind,
        if hit.hovered() || hit.has_focus() {
            c.ink
        } else {
            c.muted
        },
    );
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
}

pub(crate) fn segments(ui: &mut Ui, labels: &[&str], active: usize) -> Option<usize> {
    segment_bar(ui, labels, active, None)
}

pub(crate) fn segment_bar(
    ui: &mut Ui,
    labels: &[&str],
    active: usize,
    disabled: Option<(usize, &str)>,
) -> Option<usize> {
    let c = colors(!ui.visuals().dark_mode);
    let mut pick = None;
    let n = labels.len() as f32;
    let available = ui.available_width();
    let font = FontId::proportional(if available < 332. && labels.len() > 4 {
        11.5
    } else {
        type_scale::BODY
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
    let (r, group) = ui.allocate_exact_size(vec2(width, gap::CONTROL), Sense::hover());
    ui.painter().rect_filled(r, 9., c.hover);
    let mut x = r.left() + 2.;
    for (i, (label, w)) in labels.iter().zip(widths).enumerate() {
        let width = (w + padding) * (width - 4.) / (total + n * padding);
        let segment = Rect::from_min_size(pos2(x, r.top() + 2.), vec2(width, r.height() - gap::XS));
        x += width;
        let reason = disabled.filter(|(index, _)| i == *index);
        let live = ui.is_enabled() && reason.is_none();
        let res = ui.interact(
            segment,
            group.id.with(i),
            if live { Sense::click() } else { Sense::hover() },
        );
        let res = if live {
            res.on_hover_cursor(CursorIcon::PointingHand)
        } else if let Some((_, reason)) = reason {
            res.on_hover_text(reason)
        } else {
            res
        };
        res.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, live, i == active, *label)
        });
        if res.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(segment, 7., c.hover.lerp_to_gamma(c.ink, 0.1));
        } else if i == active || (live && res.hovered()) {
            ui.painter()
                .rect_filled(segment, 7., if i == active { c.raised } else { c.edge });
        }
        if live {
            focus_ring(ui, &res);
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
    Chat(ChatId),
    Project(PathBuf),
    New,
    Drawer(View),
    Activity,
    Settings,
    Models,
}
impl Molt {
    pub(super) fn activity_panel(&mut self, ui: &mut Ui, r: Rect, filter: usize) {
        let c = self.palette();
        let mut panel = space(ui, r.shrink2(vec2(14., 14.)));
        let ui = &mut panel;
        ui.spacing_mut().item_spacing = vec2(5., 7.);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Activity").font(bold(15.)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Close, "Close Activity") {
                    self.close_drawer();
                }
            });
        });
        ui.separator();
        ui.add_space(4.);
        if let Some(tab) = segments(
            ui,
            &["Running", "Failed", "Needs you", "All", "Blocked"],
            filter,
        ) {
            self.activity = Some(tab);
        }
        ui.add_space(gap::XS);
        let mut ids: Vec<_> = self
            .chats
            .keys()
            .copied()
            .filter(|&id| {
                let chat = &self.chats[&id];
                chat.in_inbox()
                    && (!chat.session.history.is_empty() || chat.tree.is_some())
                    && match filter {
                        0 => self.running(id),
                        1 => chat.failed(),
                        2 => chat.needs_review(),
                        4 => chat.session.blocked(),
                        _ => true,
                    }
            })
            .collect();
        ids.sort_by_key(|&i| std::cmp::Reverse(self.chats[&i].updated));
        let terminals: Vec<_> = self
            .bench
            .terminals
            .running()
            .filter(|_| matches!(filter, 0 | 3))
            .map(PathBuf::from)
            .collect();
        if ids.is_empty() && terminals.is_empty() {
            let (title, hint) = [
                (
                    "No conversations running",
                    "Active conversations and terminals appear here.",
                ),
                (
                    "No failures",
                    "Conversations that ended with an error appear here.",
                ),
                (
                    "Nothing needs you",
                    "Command reviews and queued turns awaiting confirmation appear here.",
                ),
                ("No activity yet", "Start a conversation to see it here."),
                ("No auto review blocks", "Blocked commands appear here."),
            ][filter];
            ui.add_space(44.);
            empty_state(ui, Icon::Activity, title, hint);
            return;
        }
        ScrollArea::vertical()
            .id_salt(("activity", filter))
            .show_named(ui, "activity", |ui| {
                for root in terminals {
                    let name = format!("Terminal · {}", folder(&root));
                    if item(ui, &name, &root.display().to_string(), false)
                        .on_hover_text(root.display().to_string())
                        .clicked()
                    {
                        if let Some(chat) = self
                            .chats
                            .values()
                            .find(|c| c.in_inbox() && !c.retired && c.session.cwd() == root)
                        {
                            self.select(chat.id);
                        } else {
                            self.new_chat(root);
                        }
                        self.work(ui.ctx(), View::Terminal);
                        return;
                    }
                }
                for id in ids {
                    let chat = &self.chats[&id];
                    let session = &chat.session;
                    let (_, r) = ui.allocate_space(vec2(ui.available_width(), 84.));
                    let hit = row(ui, ("activity", id), r, true);
                    named_button(ui, &hit, chat.title());
                    let p = ui.painter();
                    row_fill(ui, &hit, id == self.active);
                    let review = chat.needs_review();
                    p.circle_filled(
                        r.min + vec2(13., 19.),
                        4.,
                        if review {
                            c.accent
                        } else if self.running(id) {
                            ui.visuals().hyperlink_color
                        } else {
                            c.muted
                        },
                    );
                    let elapsed = session.meter.elapsed_s;
                    let duration = p.text(
                        r.right_top() + vec2(-10., 19.),
                        Align2::RIGHT_CENTER,
                        format!("{}:{:02}", elapsed / 60, elapsed % 60),
                        FontId::proportional(12.),
                        c.muted,
                    );
                    line(
                        p,
                        r.min + vec2(28., 19.),
                        duration.left() - r.left() - 40.,
                        chat.title(),
                        bold(13.),
                        c.ink,
                    );
                    let project = chat
                        .tree
                        .as_ref()
                        .map(|tree| tree.branch())
                        .unwrap_or_else(|| folder(session.cwd()));
                    let calls = session.meter.calls;
                    let count = p.text(
                        r.right_top() + vec2(-10., 41.),
                        Align2::RIGHT_CENTER,
                        format!("{calls} call{}", if calls == 1 { "" } else { "s" }),
                        FontId::proportional(12.),
                        c.muted,
                    );
                    let width = count.left() - r.left() - 40.;
                    let model = name_galley(
                        p,
                        session.model.label(),
                        width * 0.53,
                        FontId::proportional(12.),
                        c.muted,
                    );
                    let at = r.min + vec2(28., 41.);
                    let project = name_galley(
                        p,
                        &project,
                        width - model.size().x - 16.,
                        FontId::proportional(12.),
                        c.muted,
                    );
                    let divider = at + vec2(project.size().x + 8., 0.);
                    p.galley(at - vec2(0., project.size().y / 2.), project, c.muted);
                    p.circle_filled(divider, 1., c.faint);
                    p.galley(divider + vec2(8., -model.size().y / 2.), model, c.muted);
                    let note = if session.review().is_some() {
                        "Waiting for your approval"
                    } else if review {
                        "Queued message needs confirmation"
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
                        .on_hover_text(format!(
                            "{}\n{} · {}\n{}",
                            chat.title(),
                            session.model.provider.name(),
                            session.model.label(),
                            session.cwd().display()
                        ));
                    if hit.clicked() {
                        self.select(id);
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
        ui.horizontal(|ui| {
            ui.label(RichText::new("Go anywhere").font(bold(15.)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Close, "Close Search") {
                    ui.close();
                }
            });
        });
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
        let query = self.search.trim().to_lowercase();
        let matches = |s: &str| s.to_lowercase().contains(&query);
        let mut rows = vec![];
        let mut ids: Vec<_> = self.chats.keys().copied().collect();
        ids.sort_by_key(|&i| std::cmp::Reverse(self.chats[&i].updated));
        for i in ids {
            let chat = &self.chats[&i];
            let path = folder(chat.session.cwd());
            if chat.trashed || (!chat.has_content() && chat.in_inbox() && !chat.pinned) {
                continue;
            }
            if matches(chat.title())
                || matches(&path)
                || chat.session.history.iter().any(|e| matches(&e.text))
            {
                let detail = if chat.settled {
                    format!("{path}  ·  Settled, open to restore")
                } else if chat.snoozed_until.is_some() {
                    format!("{path}  ·  Snoozed, open to wake")
                } else {
                    path
                };
                rows.push(("Sessions", chat.title().to_owned(), detail, Target::Chat(i)));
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
            ("Manage models", "Connections and defaults", Target::Models),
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
        if enter && rows.is_empty() {
            res.request_focus();
        }
        let n = rows.len().max(1);
        self.overlay.cursor = (self.overlay.cursor + usize::from(down) + n - usize::from(up)) % n;
        let mut chosen = None;
        let c = self.palette();
        ScrollArea::vertical()
            .id_salt("search-results")
            .max_height((ui.ctx().content_rect().height() - 184.).min(474.))
            .auto_shrink([false, false])
            .show_named(ui, "search results", |ui| {
                if rows.is_empty() {
                    ui.add_space(40.);
                    empty_state(
                        ui,
                        Icon::Search,
                        "No matches",
                        "Try another session, project or action.",
                    );
                }
                let mut section = "";
                for (i, (group, title, note, action)) in rows.into_iter().enumerate() {
                    if section != group {
                        section = group;
                        ui.add_space(gap::SM);
                        ui.label(
                            RichText::new(group)
                                .font(bold(type_scale::CAPTION))
                                .color(c.muted),
                        );
                    }

                    let (auto, r) = ui.allocate_space(vec2(ui.available_width(), 32.));
                    let hit = match action {
                        Target::Chat(id) => row(ui, ("search-chat", id), r, true),
                        _ => ui.interact(r, auto, Sense::click()),
                    };
                    let label = format!("{title} · {note}");
                    named_button(ui, &hit, &label);
                    let p = ui.painter();
                    if hit.gained_focus()
                        || hit.hovered() && !up && !down && ui.input(|i| i.pointer.is_moving())
                    {
                        self.overlay.cursor = i;
                    }
                    let selected = self.overlay.cursor == i;
                    if selected {
                        p.rect_filled(
                            r,
                            7.,
                            if hit.is_pointer_button_down_on() {
                                c.edge
                            } else {
                                c.hover
                            },
                        );
                    }
                    let kind = match action {
                        Target::Chat(_) => Icon::Chat,
                        Target::Project(_) => Icon::Folder,
                        Target::New => Icon::Plus,
                        Target::Settings | Target::Models => Icon::Settings,
                        Target::Activity => Icon::Activity,
                        Target::Drawer(View::Web) => Icon::Globe,
                        Target::Drawer(View::Terminal) => Icon::Terminal,
                        Target::Drawer(View::History) => Icon::Branch,
                        Target::Drawer(_) => Icon::Work,
                    };
                    icon(p, r.left_center() + vec2(16., 0.), kind, c.muted);
                    let detail = name_galley(
                        p,
                        &note,
                        r.width() * 0.36,
                        FontId::proportional(12.),
                        c.muted,
                    );
                    let at = r.right_center() - vec2(detail.size().x + 10., detail.size().y * 0.5);
                    let draw = if matches!(action, Target::Project(_)) {
                        name_line
                    } else {
                        line
                    };
                    draw(
                        p,
                        r.left_center() + vec2(32., 0.),
                        at.x - r.left() - 48.,
                        &title,
                        FontId::proportional(13.),
                        c.ink,
                    );
                    p.galley(at, detail, c.muted);
                    let hit = hit
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(label);
                    if selected && (up || down || res.changed()) {
                        hit.scroll_to_me(None);
                    }
                    if hit.clicked() || (enter && selected) {
                        chosen = Some(action);
                    }
                }
            });
        ui.separator();
        ui.label(
            RichText::new("↑ ↓  to choose      Enter  to open      Esc  to close")
                .size(type_scale::CAPTION)
                .color(c.muted),
        );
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
                Target::Models => self.open_models(),
            }
        }
    }
}
