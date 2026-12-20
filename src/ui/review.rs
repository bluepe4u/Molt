//! Transient desktop drafts. Only the session can consume or replace a proposal.
use super::*;

#[derive(Clone, Default)]
pub(crate) struct ReviewDraft {
    call: usize,
    reason: String,
    script: Option<String>,
}

impl Molt {
    pub(super) fn approval(&mut self, ui: &mut Ui, hints: &[Risk], r: Rect) {
        let c = self.palette();
        let blocked = self.workspace_locked() || self.writer();
        let active = self.dialog.is_none() && self.bench.confirm.is_none();
        let chat = &mut self.chats[&self.active];
        let request = chat.session.review().unwrap();
        let call = request.call;
        let draft = &mut chat.review;
        if draft.call != call {
            *draft = ReviewDraft {
                call,
                ..Default::default()
            };
        }
        let editing = draft.script.is_some();
        let review_id = ("review", self.active, call, editing);
        let editor_id = Id::new(("edit-script", self.active, call));
        let cwd = chat.session.cwd().to_str().expect("validated review path");
        let p = ui.painter();
        p.rect(
            r,
            16.,
            c.raised,
            Stroke::new(1_f32, CORAL),
            StrokeKind::Inside,
        );
        icon(p, r.left_top() + vec2(24., 23.), Icon::Shield, c.accent);
        let heading = if editing {
            "Edit script"
        } else if request.edited {
            "Run edited script?"
        } else {
            "Run this command?"
        };
        let mut header = space(
            ui,
            Rect::from_min_max(r.min + vec2(42., 4.), r.right_top() + vec2(-16., 42.)),
        );
        header.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.label(RichText::new(heading).font(bold(14.)).color(c.ink));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    Label::new(
                        RichText::new(format!("{SHELL}   ·   {} s limit", request.timeout_s))
                            .font(bold(13.))
                            .color(if request.timeout_s > 1800 {
                                c.accent
                            } else {
                                c.ink
                            }),
                    )
                    .selectable(true),
                );
            });
        });
        let body = Rect::from_min_max(
            r.min + vec2(12., 40.),
            r.max - vec2(12., if editing { 76. } else { 98. }),
        );
        ui.painter().rect_filled(body, 9., c.side);
        let font = FontId::monospace(13.);
        let readable = ui.fonts_mut(|f| {
            cwd.chars()
                .chain(request.command.chars())
                .all(|c| matches!(c, '\t' | '\n') || f.has_glyph(&font, c))
        });
        let mut area = space(ui, body.shrink2(vec2(8., 5.)));
        ScrollArea::vertical()
            .id_salt(review_id)
            .show_named(&mut area, "command review", |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                if request.timeout_s > 1800 {
                    ui.label(
                        RichText::new("Long timeout · over 30 minutes")
                            .strong()
                            .color(c.accent),
                    );
                }
                if request.without_checkpoint {
                    ui.colored_label(
                        c.accent,
                        "This folder isn’t a Git root. No checkpoint will be saved.",
                    );
                }
                if let Some(reason) = chat.session.review_reason() {
                    ui.add(
                        Label::new(RichText::new(format!("Needs you · {reason}")).color(c.accent))
                            .wrap()
                            .selectable(true),
                    );
                }
                if let Some(script) = &mut draft.script {
                    let edit = ui.add(
                        TextEdit::multiline(script)
                            .id(editor_id)
                            .font(font)
                            .desired_width(f32::INFINITY)
                            .desired_rows(6),
                    );
                    named_input(edit, "Edit script");
                } else {
                    for (label, text) in [("Working directory", cwd), ("Script", &request.command)]
                    {
                        if label == "Script" {
                            risk_chips(ui, hints);
                        }
                        ui.label(RichText::new(label).font(bold(12.)).color(c.muted));
                        ui.add(
                            Label::new(RichText::new(text).font(font.clone()).color(c.ink))
                                .wrap()
                                .selectable(true),
                        );
                        ui.add_space(4.);
                    }
                }
            });
        let mut controls = space(
            ui,
            Rect::from_min_max(r.left_bottom() + vec2(14., -48.), r.max - vec2(12., 8.)),
        );
        let mut deny = false;
        let mut retry = false;
        let mut edit = false;
        let mut cancel = false;
        let mut save = false;
        let mut run = false;
        let mut actions = space(
            ui,
            Rect::from_min_max(
                body.left_bottom() + vec2(2., 3.),
                r.right_bottom() - vec2(12., 48.),
            ),
        );
        let valid = draft
            .script
            .as_deref()
            .is_some_and(crate::agent::reviewable_script);
        actions.push_id(review_id, |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if editing {
                    ui.weak(if valid {
                        "Saving returns to review. Nothing runs yet."
                    } else {
                        "Use 1–8192 bytes, no blank script or hidden controls."
                    });
                } else {
                    let width = ui.available_width() - 144. - ui.spacing().item_spacing.x;
                    let field = ui.add_sized(
                        [width, 30.],
                        TextEdit::singleline(&mut draft.reason)
                            .id(Id::new((review_id, "reason")))
                            .hint_text("Reason to send to the provider")
                            .return_key(None),
                    );
                    named_input(field, "Reason for denial");
                    let send = ui.add_enabled(
                        active && !draft.reason.trim().is_empty(),
                        Button::new("Deny and continue").min_size(vec2(144., 30.)),
                    );
                    focus_ring(ui, &send);
                    retry = send.clicked();
                }
            });
        });
        controls.push_id(("buttons", review_id), |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if !editing {
                    let width =
                        ui.available_width() - 62. - 56. - 96. - 3. * ui.spacing().item_spacing.x;
                    let (note_rect, _) = ui.allocate_exact_size(vec2(width, 34.), Sense::hover());
                    let note = if blocked {
                        "Folder busy · wait for writer."
                    } else if !readable {
                        "Unsupported characters. Run disabled."
                    } else if request.without_checkpoint {
                        "No checkpoint · output shared."
                    } else if chat.checkpoint {
                        "Checkpoint on · output shared."
                    } else {
                        "Output is sent to the provider."
                    };
                    space(ui, note_rect)
                        .add(Label::new(RichText::new(note).size(12.).color(c.muted)).wrap());
                }
                let reject = ui.add_sized(
                    [62., 34.],
                    Button::new(RichText::new("Deny").font(bold(14.)).color(c.ink))
                        .fill(c.side)
                        .corner_radius(9.),
                );
                if active
                    && (ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F6)) || self.focus)
                {
                    self.focus = false;
                    reject.request_focus();
                }
                focus_ring(ui, &reject);
                deny = reject.clicked();
                if editing {
                    let back = ui.add_sized([88., 34.], Button::new("Cancel edit"));
                    focus_ring(ui, &back);
                    cancel = back.clicked();
                    let submit = ui.add_enabled(
                        active && valid,
                        Button::new("Save for review").min_size(vec2(116., 34.)),
                    );
                    focus_ring(ui, &submit);
                    save = submit.clicked();
                } else {
                    let change = ui.add_sized([56., 34.], Button::new("Edit"));
                    focus_ring(ui, &change);
                    edit = change.clicked();
                    let allow = ui.add_enabled(
                        active && !blocked && readable,
                        Button::new(RichText::new("Run once").font(bold(14.)).color(COAL))
                            .fill(if self.prefs.light { CORAL } else { c.accent })
                            .corner_radius(9.)
                            .min_size(vec2(96., 34.)),
                    );
                    focus_ring(ui, &allow);
                    run = allow.clicked();
                }
            });
        });
        if !active {
            return;
        }
        if deny {
            self.stop();
        } else if retry {
            let next = chat.session.deny_with(call, &draft.reason);
            *draft = Default::default();
            if let Some(job) = next {
                self.launch(ui.ctx(), self.active, job);
            } else {
                self.focus = true;
                self.dirty();
            }
        } else if edit {
            draft.script = Some(request.command.clone());
            ui.memory_mut(|m| m.request_focus(editor_id));
            ui.ctx().request_repaint();
        } else if cancel {
            draft.script = None;
            self.focus = true;
            ui.ctx().request_repaint();
        } else if save && let Some(script) = draft.script.take() {
            if let Err(message) = chat.session.edit(call, script) {
                self.warning = Some(message);
            }
            self.focus = true;
            ui.ctx().request_repaint();
        } else if run
            && !blocked
            && readable
            && let Some(job) = chat.session.approve(call)
        {
            *draft = Default::default();
            self.launch(ui.ctx(), self.active, job);
        }
    }
}
