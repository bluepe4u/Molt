//! Transient editor only. Preferences hold model references, never key material.
use super::controls::{Feedback, back_header, group, setting};
use super::setup::ModelPage;
use super::*;
use crate::provider::{self, KeyAction, Model, Protocol, Provider};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use zeroize::Zeroizing;

#[derive(Default, PartialEq)]
enum Confirm {
    #[default]
    None,
    Save,
    Delete,
    Verify,
}
struct Pending {
    stop: Arc<AtomicBool>,
    verify: bool,
    rx: mpsc::Receiver<Result<String, String>>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
#[derive(Default)]
pub(super) struct DirectForm {
    tab: usize,
    key: Zeroizing<String>,
    pub(super) id: String,
    pending: Option<Pending>,
    confirm: Confirm,
    message: Option<Result<String, String>>,
}
impl DirectForm {
    fn launch(
        &mut self,
        ctx: &Context,
        task: impl FnOnce(&AtomicBool) -> Result<String, String> + Send + 'static,
        verify: bool,
    ) {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let ctx = ctx.clone();
        self.pending = Some(Pending { rx, stop, verify });
        self.message = None;
        self.confirm = Confirm::None;
        std::thread::spawn(move || {
            let result = if cfg!(test) {
                Err("Native credentials and HTTP disabled in UI tests.".into())
            } else {
                task(&flag)
            };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    fn manage(&mut self, ctx: &Context, op: KeyAction) {
        let service = Protocol::ALL[self.tab];
        self.launch(
            ctx,
            move |_| service.manage_key(op).map(str::to_owned),
            false,
        );
    }
    fn poll(&mut self, ui: &mut Ui) -> bool {
        if let Some(job) = &self.pending {
            match job.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ui.horizontal(|ui| {
                        Feedback::Loading.show(
                            ui,
                            if job.verify {
                                "Checking the live API…"
                            } else {
                                "Waiting for the OS credential store…"
                            },
                        );
                        if job.verify && ui.button("Stop").clicked() {
                            job.stop.store(true, Ordering::Relaxed);
                        }
                    });
                    return true;
                }
                reply => {
                    self.message = Some(reply.unwrap_or_else(|_| Err("Worker interrupted".into())))
                }
            }
            self.pending = None;
        }
        false
    }
    fn edit(&mut self, ui: &mut Ui, busy: bool, profiles: &[Model]) -> Option<Model> {
        if self.poll(ui) {
            return None;
        }
        let mut busy = busy;
        if let Some(i) = super::panels::segments(ui, &["Anthropic", "OpenAI", "Gemini"], self.tab)
            && i != self.tab
        {
            *self = Self {
                tab: i,
                ..Default::default()
            };
            busy = true;
        }
        let service = Protocol::ALL[self.tab];
        ui.weak(format!(
            "https://{} · Separate API billing · No subscription fallback",
            service.host()
        ));
        group(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("API key");
                ui.weak("One per service · Check reads the OS store only");
            });
            ui.horizontal(|ui| {
                let edit = TextEdit::singleline(&mut *self.key)
                    .password(true)
                    .hint_text("New API key")
                    .char_limit(2048)
                    .id_salt(("hosted-key", service))
                    .desired_width((ui.available_width() - 156.).max(90.))
                    .show(ui);
                ui.ctx()
                    .accesskit_node_builder(edit.response.id, |node| node.set_label("New API key"));
                // An egui password widget masks rendering, not undo snapshots.
                let mut state = edit.state;
                state.clear_undoer();
                state.store(ui.ctx(), edit.response.id);
                if edit.response.changed() {
                    self.confirm = Confirm::None;
                    self.message = None;
                }
                if ui
                    .add_enabled(!busy && !self.key.is_empty(), Button::new("Save"))
                    .on_disabled_hover_text("Enter a key and finish active turns before saving.")
                    .clicked()
                {
                    self.confirm = Confirm::Save;
                }
                if ui
                    .button("Check")
                    .on_hover_text("Check local storage only")
                    .clicked()
                {
                    self.manage(ui.ctx(), KeyAction::Check);
                }
            });
        });
        if busy {
            Feedback::Unavailable.show(
                ui,
                "Finish active turns before replacing or deleting a key.",
            );
        }
        let mut add = None;
        let mut model = None;
        group(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Model ID");
                ui.weak("Choose a preset or type an ID");
            });
            let prior = self.id.clone();
            ui.horizontal(|ui| {
                let presets = ComboBox::from_id_salt(("preset", service))
                    .selected_text("Presets")
                    .width(98.)
                    .show_ui(ui, |ui| {
                        for profile in service.profiles() {
                            ui.selectable_value(&mut self.id, profile.id.into(), profile.id);
                        }
                    });
                let preset = named_input(presets.response, "Model presets");
                if presets.inner.is_some() && !ComboBox::is_open(ui.ctx(), preset.id) {
                    preset.request_focus();
                }
                named_input(
                    ui.add(
                        TextEdit::singleline(&mut self.id)
                            .id_salt(("hosted-model", service))
                            .hint_text("Model ID · never a key")
                            .char_limit(128)
                            .desired_width((ui.available_width() - 160.).max(90.)),
                    ),
                    "Direct model ID",
                );
                model = service.direct(self.id.trim()).ok();
                let configured = model
                    .as_ref()
                    .is_some_and(|m| profiles.iter().any(|v| m.same_route_model(v)));
                if ui
                    .add_enabled(
                        model.is_some() && !configured,
                        Button::new(if configured {
                            "Added"
                        } else {
                            "Add direct model"
                        }),
                    )
                    .clicked()
                {
                    add = model.clone();
                }
            });
            if prior != self.id {
                self.confirm = Confirm::None;
                self.message = None;
            }
            if let Some(profile) = model.as_ref().and_then(Model::profile) {
                ui.weak(format!(
                    "{} context · {} max output · {}",
                    profile.context,
                    profile.output,
                    profile.rates_label()
                ));
            } else if model.is_none() && !self.id.is_empty() {
                Feedback::Error.show(
                    ui,
                    "Choose a preset or enter a valid model ID, not a URL or key.",
                );
            } else {
                ui.weak("Custom IDs use provider defaults. No rate or effort assumptions.");
            }
        });
        if busy && matches!(self.confirm, Confirm::Save | Confirm::Delete) {
            self.confirm = Confirm::None;
        }
        if self.confirm == Confirm::None {
            group(ui, |ui| {
                setting(
                    ui,
                    "Live verification",
                    "Optional paid request using the saved key. No chat or files.",
                    |ui| {
                        let can_verify = model.is_some() && self.key.is_empty();
                        if ui
                            .add_enabled(can_verify, Button::new("Verify live…"))
                            .on_disabled_hover_text("Choose a model and clear the key field first.")
                            .on_hover_text("Uses the saved key, not the edit field")
                            .clicked()
                        {
                            self.confirm = Confirm::Verify;
                        }
                    },
                );
            });
            ui.horizontal(|ui| {
                ui.weak("Remove this service’s key from the OS store");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = RichText::new("Delete").color(ui.visuals().error_fg_color);
                    if ui.add_enabled(!busy, Button::new(label)).clicked() {
                        self.confirm = Confirm::Delete;
                    }
                });
            });
        }
        let action = match self.confirm {
            Confirm::Save if !busy => Some((
                "Save this key? This replaces the key for all direct chats on this service.",
                "Save to OS",
            )),
            Confirm::Delete if !busy => Some((
                "Remove the saved key for this service? This does not revoke it online.",
                "Delete key",
            )),
            Confirm::Verify => Some((
                "One potentially billable request with the saved key and selected model. Prompt: “Reply with exactly MOLT_OK”. No tools, files or history. Output limit: 512 tokens.",
                "Send paid check",
            )),
            _ => None,
        };
        if let Some((note, label)) = action {
            ui.label(note);
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    self.confirm = Confirm::None;
                    self.key = Default::default();
                }
                if ui.button(label).clicked() {
                    match self.confirm {
                        Confirm::Save => {
                            let key = std::mem::take(&mut self.key);
                            self.manage(ui.ctx(), KeyAction::Save(key));
                        }
                        Confirm::Delete => {
                            self.key = Default::default();
                            self.manage(ui.ctx(), KeyAction::Delete);
                        }
                        Confirm::Verify => {
                            if let Some(model) = model {
                                self.launch(
                                    ui.ctx(),
                                    move |stop| provider::verify(&model, stop),
                                    true,
                                );
                            }
                        }
                        Confirm::None => (),
                    }
                }
            });
        } else if let Some(result) = &self.message {
            Feedback::result(ui, result);
        }
        add
    }
}
impl Molt {
    pub(super) fn direct_settings(&mut self, ui: &mut Ui) {
        if back_header(ui, "Direct API") {
            self.overlay.models = ModelPage::Overview;
        }
        let ModelPage::Direct(form) = &self.overlay.models else {
            return;
        };
        let route = Provider::Direct(Protocol::ALL[form.tab]);
        let busy = self
            .chats
            .values()
            .any(|c| c.session.model.provider == route && self.running(c.id));
        if let ModelPage::Direct(form) = &mut self.overlay.models
            && let Some(model) = form.edit(ui, busy, &self.prefs.gateways)
            && !self.prefs.enabled(&model)
        {
            self.prefs.gateways.push(model);
        }
        self.api_profiles(ui, |p| matches!(p, Provider::Direct(_)));
    }
}
