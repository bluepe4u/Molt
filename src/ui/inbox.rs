use super::*;
use crate::{
    Policy,
    inbox::{Attention, IdleNote},
};
use indexmap::IndexMap;
use std::path::PathBuf;

#[derive(Default)]
struct Sections {
    needs: Vec<ChatId>,
    working: Vec<ChatId>,
    pinned: Vec<ChatId>,
    projects: IndexMap<PathBuf, Vec<ChatId>>,
}

impl Molt {
    fn sections(&self) -> Sections {
        let mut sections = Sections::default();
        for chat in self.chats.values().filter(|c| c.in_inbox()) {
            let id = chat.id;
            // A project can have no quiet rows and still offer “New in …”.
            let project = (!chat.retired && (chat.session.has_project() || chat.has_content()))
                .then(|| {
                    sections
                        .projects
                        .entry(chat.session.cwd().to_owned())
                        .or_default()
                });
            if chat.attention().is_some() {
                sections.needs.push(id);
            } else if chat.pinned {
                sections.pinned.push(id);
            } else if self.running(id) {
                sections.working.push(id);
            } else if (chat.has_content() || chat.session.policy == Policy::FullAccess)
                && let Some(rows) = project
            {
                rows.push(id);
            }
        }
        sections.needs.sort_by_key(|id| self.chats[id].attention());
        sections
    }

    pub(super) fn inbox_list(&mut self, ui: &mut Ui, bar: f32) {
        let c = self.palette();
        let Sections {
            needs,
            working,
            pinned,
            projects,
        } = self.sections();
        // Shift selection follows the painted order, never storage or time order.
        let order: Vec<_> = needs
            .iter()
            .chain(working.iter().filter(|_| !self.inbox.working_collapsed))
            .chain(&pinned)
            .chain(
                projects
                    .iter()
                    .filter(|(path, _)| !self.collapsed.contains(*path))
                    .flat_map(|(_, rows)| rows),
            )
            .copied()
            .collect();
        self.inbox.selected.retain(|id| order.contains(id));
        let (r, _) = ui.allocate_exact_size(vec2(bar - 20., 28.), Sense::hover());
        text(
            ui.painter(),
            r.left_center() + vec2(10., 0.),
            "Needs you",
            13.,
            if needs.is_empty() { c.muted } else { c.ink },
        );
        ui.painter().text(
            r.right_center() - vec2(9., 0.),
            Align2::RIGHT_CENTER,
            if needs.is_empty() {
                "All clear".into()
            } else {
                needs.len().to_string()
            },
            FontId::proportional(12.),
            if needs.is_empty() { c.faint } else { c.accent },
        );
        for id in needs {
            self.chat_row(ui, id, bar, &order);
        }
        ui.add_space(5.);
        let (r, hit) = ui.allocate_exact_size(vec2(bar - 20., 29.), Sense::click());
        let folded = self.inbox.working_collapsed;
        let hidden = folded && self.any_full_access(&working);
        named_button(
            ui,
            &hit,
            match (folded, hidden) {
                (false, _) => "Collapse Working",
                (true, false) => "Expand Working",
                (true, true) => "Expand Working, Full access inside",
            },
        );
        row_fill(ui, &hit, false);
        icon(
            ui.painter(),
            r.left_center() + vec2(15., 0.),
            if folded { Icon::Right } else { Icon::Down },
            c.muted,
        );
        text(
            ui.painter(),
            r.left_center() + vec2(31., 0.),
            "Working",
            13.,
            c.muted,
        );
        if hidden {
            access_tag(
                ui.painter(),
                r.left_center() + vec2(88., 0.),
                Align2::LEFT_CENTER,
                c,
            );
        }
        ui.painter().text(
            r.right_center() - vec2(9., 0.),
            Align2::RIGHT_CENTER,
            working.len(),
            FontId::proportional(12.),
            c.faint,
        );
        if hit.clicked() {
            self.inbox.working_collapsed = !folded;
        }
        if !folded {
            for id in working {
                self.chat_row(ui, id, bar, &order);
            }
        }
        if !pinned.is_empty() {
            ui.add_space(8.);
            ui.label(RichText::new("  Pinned").size(12.).color(c.faint));
            for id in pinned {
                self.chat_row(ui, id, bar, &order);
            }
        }
        ui.add_space(9.);
        let (r, _) = ui.allocate_exact_size(vec2(bar - 20., 27.), Sense::hover());
        text(
            ui.painter(),
            r.left_center() + vec2(10., 0.),
            "Projects",
            12.,
            c.faint,
        );
        if glyph(
            ui,
            r.right_center() - vec2(14., 0.),
            "Add project",
            Icon::Plus,
            c,
        ) {
            self.pick_folder()
        }
        for (i, (path, sessions)) in projects.into_iter().enumerate() {
            if i > 0 {
                ui.add_space(6.);
            }
            let (r, _) = ui.allocate_exact_size(vec2(bar - 20., 30.), Sense::hover());
            let mut hit = r;
            hit.max.x -= 30.;
            let no_folder = path.as_os_str().is_empty();
            let label = if no_folder {
                "No folder".into()
            } else {
                path.display().to_string()
            };
            let res = layout::disclose(row(ui, &path, hit, true), &label);
            row_fill(ui, &res, false);
            let folded = self.collapsed.contains(&path);
            let hidden = folded && self.any_full_access(&sessions);
            named_button(
                ui,
                &res,
                &format!(
                    "{} {label}{}",
                    if folded { "Expand" } else { "Collapse" },
                    if hidden { ", Full access inside" } else { "" }
                ),
            );
            let color = if res.hovered() || res.has_focus() {
                c.ink
            } else if self.session().cwd() == path {
                c.label
            } else {
                c.muted
            };
            icon(
                ui.painter(),
                r.left_center() + vec2(16., 0.),
                if res.hovered() || folded {
                    if folded { Icon::Right } else { Icon::Down }
                } else if no_folder {
                    Icon::Chat
                } else {
                    Icon::Folder
                },
                color,
            );
            let mut width = hit.width() - 36.;
            if hidden {
                let tag = access_tag(ui.painter(), hit.right_center(), Align2::RIGHT_CENTER, c);
                width -= tag.width() + 2.;
            }
            name_line(
                ui.painter(),
                r.left_center() + vec2(32., 0.),
                width,
                &folder(&path),
                FontId::proportional(13.),
                color,
            );
            if res.clicked() {
                if folded {
                    self.collapsed.remove(&path);
                } else {
                    self.collapsed.insert(path.clone());
                }
            }
            if glyph(
                ui,
                r.right_center() - vec2(14., 0.),
                &format!("New in {label}"),
                Icon::Plus,
                c,
            ) {
                self.collapsed.remove(&path);
                self.new_chat(path.clone());
            }
            if !folded {
                for id in sessions {
                    self.chat_row(ui, id, bar, &order);
                }
            }
        }
    }
    fn any_full_access(&self, ids: &[ChatId]) -> bool {
        ids.iter()
            .any(|id| self.chats[id].session.policy == Policy::FullAccess)
    }
    fn chat_row(&mut self, ui: &mut Ui, id: ChatId, bar: f32, order: &[ChatId]) {
        let c = self.palette();
        let chat = &self.chats[&id];
        let status = match chat.attention() {
            Some(Attention::Review) if chat.queue_ready() => "Confirm",
            Some(Attention::Review) => "Review",
            Some(Attention::Failed) => "Failed",
            Some(Attention::Unread) => "Unread",
            None if self.running(id) => "Running",
            None => "",
        };
        let selected = self.inbox.selected.contains(&id);
        let full_access = chat.session.policy == Policy::FullAccess;
        let show_project = chat.pinned || !status.is_empty() || full_access;
        let height = if show_project { 42. } else { 28. };
        let (r, _) = ui.allocate_exact_size(vec2(bar - 20., height), Sense::hover());
        let show_more = ui.rect_contains_pointer(r)
            || ui.memory(|m| {
                m.has_focus(ui.id().with(("chat", id))) || m.has_focus(ui.id().with(("menu", id)))
            })
            || (self.dialog == Some(Dialog::Session) && self.overlay.session == Some(id));
        let mut target = r;
        if show_more {
            target.max.x -= 29.;
        }
        let access = if full_access {
            "Full access: commands run without asking\n"
        } else {
            ""
        };
        let response = row(ui, ("chat", id), target, true).on_hover_text(format!(
            "{}\n{} · {}\n{access}Shift-click to select a range",
            chat.title(),
            chat.session.model.provider.name(),
            chat.session.cwd().display()
        ));
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, chat.title())
        });
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_description(format!(
                "{status} {}{}",
                if full_access { "Full access " } else { "" },
                chat.session.cwd().display()
            ))
        });
        focus_ring(ui, &response);
        let p = ui.painter();
        row_fill(ui, &response, id == self.active || selected || show_more);
        if id == self.active {
            p.rect_filled(
                Rect::from_center_size(r.left_center() + vec2(2., 0.), vec2(2., 12.)),
                2.,
                c.accent,
            );
        }
        let dot = r.left_center() + vec2(16., 0.);
        if selected {
            icon(p, dot, Icon::Check, c.accent);
        } else if chat.pinned {
            icon(p, dot, Icon::Pin, c.muted);
        } else if !status.is_empty() {
            p.circle_filled(dot, 3.5, c.accent);
        }
        let right = r.right_center() - vec2(15., 0.);
        let menu = if show_more {
            let hit = row(
                ui,
                ("menu", id),
                Rect::from_center_size(right, Vec2::splat(27.)),
                true,
            );
            named_button(ui, &hit, "Conversation actions");
            row_fill(ui, &hit, false);
            icon(
                p,
                right,
                Icon::More,
                if hit.hovered() { c.ink } else { c.muted },
            );
            hit.on_hover_text("Conversation actions").clicked()
        } else {
            p.text(
                r.right_center() - vec2(7., 0.),
                Align2::RIGHT_CENTER,
                status,
                FontId::proportional(11.),
                if chat.attention().is_some() {
                    c.accent
                } else {
                    c.muted
                },
            );
            false
        };
        let mut title = r.left_center() + vec2(31., 0.);
        if show_project {
            let mut at = title + vec2(0., 8.);
            if full_access {
                at.x = access_tag(p, at, Align2::LEFT_CENTER, c).right() + 6.;
            }
            name_line(
                p,
                at,
                r.right() - 57. - at.x,
                &folder(chat.session.cwd()),
                FontId::proportional(11.),
                c.faint,
            );
            title.y -= 7.;
        }
        line(
            p,
            title,
            r.width()
                - if show_more || status.is_empty() {
                    64.
                } else {
                    88.
                },
            chat.title(),
            FontId::proportional(12.5),
            if id == self.active || selected || chat.attention().is_some() {
                c.ink
            } else {
                c.muted
            },
        );
        if menu || response.secondary_clicked() {
            self.popup(Dialog::Session, r);
            self.overlay.session = Some(id);
        } else if response.clicked() {
            if ui.input(|i| i.modifiers.shift) {
                let anchor = order.iter().position(|i| *i == self.active).or_else(|| {
                    order
                        .iter()
                        .position(|i| self.inbox.selected.first() == Some(i))
                });
                let end = order.iter().position(|i| *i == id).unwrap();
                let start = anchor.unwrap_or(end);
                self.inbox.selected = order[start.min(end)..=start.max(end)].to_vec();
            } else if id != self.active {
                self.select(id);
            } else {
                self.inbox.selected.clear();
            }
        }
    }
    pub(super) fn bulk_actions(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(format!("{} selected", self.inbox.selected.len()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if panels::tool(ui, Icon::Close, "Clear selection") {
                    self.inbox.selected.clear();
                }
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let enabled = self.can_defer(&self.inbox.selected);
            let hint = "Unpin and finish active tasks or reviews first.";
            if ui
                .add_enabled(enabled, Button::new("Settle"))
                .on_disabled_hover_text(hint)
                .clicked()
            {
                self.defer_chats(self.inbox.selected.clone(), None);
                ui.ctx().request_repaint();
            }
            if ui
                .add_enabled(enabled, Button::new("Snooze"))
                .on_disabled_hover_text(hint)
                .clicked()
            {
                self.open(Dialog::Snooze);
                self.overlay.targets = self.inbox.selected.clone();
            }
            if ui.button("Rename").clicked() {
                self.open(Dialog::Rename);
                self.overlay.targets = self.inbox.selected.clone();
            }
        });
    }

    /// Sits where the chats went missing, above Settings. Returns the height it took.
    pub(super) fn idle_note(&mut self, ui: &mut Ui, bar: f32, bottom: f32) -> f32 {
        let days = self.prefs.settle_days;
        if self.prefs.idle_note != IdleNote::Show || days == 0 {
            return 0.;
        }
        let c = self.palette();
        let width = bar - 20.;
        let note = format!(
            "Chats idle for {days} {} leave this list. Search still finds them.",
            if days == 1 { "day" } else { "days" }
        );
        let galley = ui
            .painter()
            .layout(note, FontId::proportional(12.), c.muted, width - 24.);
        let height = galley.size().y + 84.;
        let r = Rect::from_min_max(
            pos2(10., bottom - height + 6.),
            pos2(10. + width, bottom - 4.),
        );
        ui.painter().rect_filled(r, 8., c.raised);
        let mut card = space(ui, r.shrink2(vec2(12., 9.)));
        card.spacing_mut().item_spacing.y = 5.;
        card.label(RichText::new("Idle chats moved").size(13.).color(c.ink));
        card.label(galley);
        card.horizontal(|ui| {
            let read = ui.button("Got it").clicked();
            let change = ui.button("Change days").clicked();
            if read || change {
                self.prefs.idle_note = IdleNote::Seen;
                self.focus = true;
                self.dirty();
                ui.ctx().request_repaint();
            }
            if change {
                self.open(Dialog::Settings);
                self.page = Page::General;
            }
        });
        height
    }

    pub(super) fn settle_toast(&mut self, ui: &Ui, center: Pos2, width: f32) {
        let Some(undo) = &self.inbox.undo else { return };
        let c = self.palette();
        let n = undo.ids.len();
        let title = if n == 1 {
            "Chat settled".into()
        } else {
            format!("{n} chats settled")
        };
        let r = Rect::from_center_size(center, vec2(width.min(248.), 30.));
        ui.painter().rect_filled(r, 8., c.raised);
        text(
            ui.painter(),
            r.left_center() + vec2(12., 0.),
            &title,
            13.,
            c.ink,
        );
        let hit = row(
            ui,
            "undo-settlement",
            Rect::from_min_max(r.right_top() - vec2(94., 0.), r.max),
            true,
        );
        named_button(ui, &hit, "Undo settle");
        row_fill(ui, &hit, false);
        let label = if cfg!(target_os = "macos") {
            "Undo  ⌘Z"
        } else {
            "Undo  Ctrl+Z"
        };
        ui.painter().text(
            r.right_center() - vec2(12., 0.),
            Align2::RIGHT_CENTER,
            label,
            FontId::proportional(12.),
            c.accent,
        );
        if hit.clicked() {
            self.undo_settle();
            ui.ctx().request_repaint();
        }
    }
}
