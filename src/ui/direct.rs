//! Transient editor only. Preferences hold model references, never key material.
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
    pub(super) fn new(tab: usize) -> Self {
        Self {
            tab,
            ..Default::default()
        }
    }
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
                        ui.label(if job.verify {
                            "Checking the live API…"
                        } else {
                            "Waiting for the OS credential store…"
                        });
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
        ui.add_space(5.);
        ui.label("One API key per service · OS credential store");
        ui.horizontal(|ui| {
            let edit = TextEdit::singleline(&mut *self.key)
                .password(true)
                .hint_text("New API key")
                .char_limit(2048)
                .id_salt(("hosted-key", service))
                .desired_width((ui.available_width() - 174.).max(90.))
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
            if ui.add_enabled(!busy, Button::new("Delete")).clicked() {
                self.confirm = Confirm::Delete;
            }
        });
        if busy {
            ui.weak("Finish active turns before replacing or deleting a key.");
        }
        ui.add_space(6.);
        ui.label("Model · choose a preset or enter a model ID");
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
                        .desired_width(f32::INFINITY),
                ),
                "Direct model ID",
            );
        });
        if prior != self.id {
            self.confirm = Confirm::None;
            self.message = None;
        }
        let model = service.direct(self.id.trim()).ok();
        if let Some(profile) = model.as_ref().and_then(Model::profile) {
            ui.weak(format!(
                "{} context · {} max output · {}",
                profile.context,
                profile.output,
                profile.rates_label()
            ));
        } else {
            ui.weak("Custom IDs use provider defaults. No rate or effort assumptions.");
        }
        let mut add = None;
        ui.horizontal(|ui| {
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
            if ui
                .add_enabled(
                    model.is_some() && self.key.is_empty(),
                    Button::new("Verify live…"),
                )
                .on_hover_text("Uses the saved key, not the edit field")
                .clicked()
            {
                self.confirm = Confirm::Verify;
            }
        });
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
            match result {
                Ok(text) => ui.label(text),
                Err(text) => ui.colored_label(CORAL, text),
            };
        }
        add
    }
}
impl Molt {
    pub(super) fn direct_settings(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Direct API").font(bold(15.)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Back").clicked() {
                    self.overlay.direct = None;
                }
            });
        });
        let Some(form) = &self.overlay.direct else {
            return;
        };
        let route = Provider::Direct(Protocol::ALL[form.tab]);
        let busy = self
            .chats
            .iter()
            .enumerate()
            .any(|(i, c)| c.session.model.provider == route && self.running(i));
        if let Some(model) =
            self.overlay
                .direct
                .as_mut()
                .unwrap()
                .edit(ui, busy, &self.prefs.gateways)
            && !self.prefs.enabled(&model)
        {
            self.prefs.gateways.push(model);
        }
        ui.add_space(8.);
        let mut remove = None;
        for m in self
            .prefs
            .gateways
            .iter()
            .filter(|m| matches!(m.provider, Provider::Direct(_)))
        {
            ui.horizontal(|ui| {
                let active = self
                    .chats
                    .iter()
                    .enumerate()
                    .any(|(i, c)| c.session.model.same_route_model(m) && self.running(i));
                if ui
                    .add_enabled(!active, Button::new("Remove"))
                    .on_hover_text("Remove the profile only. Keys and history are unchanged.")
                    .clicked()
                {
                    remove = Some(m.clone());
                }
                ui.add(Label::new(format!("{} · {}", m.provider.name(), m.id)).truncate());
            });
        }
        if let Some(model) = remove {
            self.prefs.forget_gateway(&model);
        }
    }
}
