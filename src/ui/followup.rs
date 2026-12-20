//! Follow-ups belong to the current chat. These controls never approve a script.
use super::*;

impl Molt {
    pub(super) fn followups(&mut self, ui: &mut Ui, rect: Rect, enter: bool) {
        let id = self.active;
        let chat = &self.chats[&id];
        let call = chat.session.meter.calls;
        let review = chat.session.review().is_some();
        let confirm = chat.queue_ready();
        let queued = chat.queued.as_deref();
        let steering = chat.session.steering();
        let enabled = self.dialog.is_none()
            && self.bench.confirm.is_none()
            && !self
                .workers
                .get(&id)
                .is_some_and(|w| w.stop.load(Ordering::Relaxed));
        let ready = enabled
            && !self.workspace_locked()
            && self.prefs.enabled(&chat.session.model)
            && self.setup.blocked(chat.session.model.provider).is_none();
        let has_text = !chat.draft().trim().is_empty() && !chat.has_attachments();
        let can_queue = ready && has_text && queued.is_none();
        let can_steer = ready && has_text && chat.session.can_steer();
        let mut queue = false;
        let mut steer = false;
        let mut send = false;
        let mut bar = space(ui, rect);
        bar.push_id(
            (
                "followups",
                id,
                call,
                review,
                confirm,
                queued.is_some(),
                steering.is_some(),
            ),
            |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    let button = |ui: &mut Ui, enabled, label: &str| {
                        ui.add_enabled(
                            enabled,
                            Button::new(RichText::new(label).font(bold(13.)))
                                .corner_radius(8.)
                                .min_size(vec2(68., 28.)),
                        )
                    };
                    if confirm {
                        send = button(ui, ready, "Confirm queued…").clicked();
                    } else if let Some(text) = steering {
                        steer = button(ui, enabled, "Undo steer")
                            .on_hover_text(text)
                            .clicked();
                    } else {
                        let tip = if review {
                            "Mark this proposal Not run and send your message instead."
                        } else {
                            "Send after command output, before the next model call."
                        };
                        steer = button(ui, can_steer, "Steer").on_hover_text(tip).clicked();
                    }
                    if let Some(text) = queued {
                        // This action still targets the same queued message
                        // when a worker hands off to a personal review. Other
                        // controls must retain their per-call identities.
                        queue = ui
                            .scope_builder(UiBuilder::new().id(("undo-queue", id)), |ui| {
                                button(ui, enabled, "Undo queue")
                                    .on_hover_text(text)
                                    .clicked()
                            })
                            .inner;
                    } else {
                        queue = button(ui, can_queue, "Queue")
                            .on_hover_text("Send as a new turn after the final answer (Enter).")
                            .clicked()
                            || (enter && can_queue);
                    }
                    let note = if let Some(text) = queued {
                        format!("Queued: {}", shorten(text, 80))
                    } else if let Some(text) = steering {
                        format!("After output: {}", shorten(text, 80))
                    } else if chat.has_attachments() {
                        "Queue and Steer accept text only".into()
                    } else if review {
                        "Steer skips this command".into()
                    } else if chat.session.can_steer() {
                        "Steer after output".into()
                    } else {
                        "Enter queues after reply".into()
                    };
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            Label::new(RichText::new(note).size(12.).color(self.palette().muted))
                                .truncate(),
                        );
                    });
                });
            },
        );
        if !enabled {
            return;
        }
        if send {
            self.open(Dialog::ConfirmTurn);
            self.start_turn_check(ui.ctx(), Delivery::Queued);
            return;
        }
        let chat = &mut self.chats[&id];
        if steer {
            if chat.session.steering().is_some() {
                chat.cancel_steer();
            } else if can_steer && let Ok(next) = chat.session.steer(call, &chat.draft) {
                chat.review = Default::default();
                chat.draft.clear();
                if let Some(job) = next {
                    self.launch(ui.ctx(), id, job);
                }
            }
        } else if queue {
            if chat.queued.is_some() {
                chat.cancel_queue();
            } else if can_queue {
                chat.queued = Some(std::mem::take(chat.draft_mut()));
            }
        } else {
            return;
        }
        self.focus = !review || self.workers.contains_key(&id);
        self.dirty();
        ui.ctx().request_repaint();
    }
}
