//! Only status and safe model metadata cross the worker boundary.
use super::{controls::back_header, setup::ModelPage, *};
use crate::provider::{self, Model, PlanAction, PlanStatus, Provider};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

#[derive(Default)]
pub(super) struct Panel {
    connected: Option<bool>,
    notice: String,
    pending: Option<Pending>,
}
struct Pending {
    action: PlanAction,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<PlanStatus, String>>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Panel {
    fn start(&mut self, ctx: &Context, action: PlanAction) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let stop = Arc::new(AtomicBool::new(false));
        self.pending = Some(Pending {
            action,
            stop: stop.clone(),
            rx,
        });
        if cfg!(test) {
            let _ = tx.send(Ok(PlanStatus {
                connected: matches!(action, PlanAction::SignIn | PlanAction::Models),
                notice: "Offline fixture",
                models: None,
            }));
            ctx.request_repaint();
            return;
        }
        std::thread::spawn(move || {
            let result = provider::plan_connection(action, &stop, |url| {
                webbrowser::open(url).map_err(|_| "Could not open your browser.".into())
            });
            if tx.send(result).is_ok() {
                ctx.request_repaint();
            }
        });
    }
}
impl Molt {
    pub(super) fn chatgpt_settings(&mut self, ui: &mut Ui) {
        if back_header(ui, "ChatGPT plan") {
            self.back_from_models();
            return;
        }
        ui.label("Use your ChatGPT plan and credits with Molt’s native shell proposals. No Codex installation, API key or billing fallback.");
        ui.weak("Sign-in opens OpenAI in your browser. Molt stores this connection separately in your OS credential store.");
        ui.hyperlink_to(
            "Manage usage and access",
            "https://chatgpt.com/settings/usage",
        );
        let ModelPage::ChatGPT(panel) = &mut self.overlay.models else {
            return;
        };
        if let Some(pending) = &panel.pending {
            match pending.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ui.label(match pending.action {
                        PlanAction::SignIn => "Waiting for browser sign-in and verification…",
                        PlanAction::Check => "Checking saved connection…",
                        PlanAction::SignOut => "Signing out…",
                        PlanAction::Models => "Listing plan models…",
                    });
                    if pending.action != PlanAction::SignOut && ui.button("Cancel").clicked() {
                        panel.pending = None;
                        panel.connected = None;
                        panel.notice.clear();
                    }
                    return;
                }
                Ok(Ok(status)) => {
                    panel.connected = Some(status.connected);
                    panel.notice = status.notice.into();
                    if !status.connected || status.models.is_some() {
                        self.picker.plan = status.models;
                    }
                }
                Ok(Err(e)) => {
                    panel.notice = e;
                    panel.connected = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    panel.notice = "Connection worker interrupted.".into();
                    panel.connected = None;
                }
            }
            if pending.action == PlanAction::SignIn && !ui.input(|i| i.focused) {
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::Minimized(false));
                ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
                #[cfg(target_os = "linux")]
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::RequestUserAttention(
                        UserAttentionType::Informational,
                    ));
            }
            panel.pending = None;
        }
        if !panel.notice.is_empty() {
            if panel.connected.is_none() {
                ui.colored_label(ui.visuals().error_fg_color, &panel.notice);
            } else {
                ui.label(&panel.notice);
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Check sign-in").clicked() {
                panel.start(ui.ctx(), PlanAction::Check);
            }
            if panel.connected == Some(true) {
                if ui.button("List plan models").clicked() {
                    panel.start(ui.ctx(), PlanAction::Models);
                }
                if ui
                    .add_enabled(self.workers.is_empty(), Button::new("Sign out"))
                    .on_disabled_hover_text("Wait for active turns to finish.")
                    .clicked()
                {
                    panel.start(ui.ctx(), PlanAction::SignOut);
                }
            } else if panel.connected == Some(false) && ui.button("Continue with ChatGPT").clicked()
            {
                panel.start(ui.ctx(), PlanAction::SignIn);
            }
        });
        if panel.pending.is_none() && self.overlay.model_choice_button(ui, "Choose model") {
            let mut model = if self.prefs.model.provider == Provider::OpenAI {
                self.prefs.model.clone()
            } else {
                Model::new(Provider::OpenAI)
            };
            if let Some(list) = &self.picker.plan
                && !list.iter().any(|(id, _)| *id == model.id)
                && let Some((id, _)) = list.first()
            {
                model = model.with_id(id);
            }
            self.overlay.models.choose(model);
        }
    }
}
