//! The official CLI handles sign-in. Only a classified status enters the panel.
use super::{controls::back_header, setup::ModelPage, *};
use crate::provider::{self, ClaudeAction, Model, Provider};
use std::sync::{Arc, atomic::AtomicBool, mpsc};

type Status = Result<Option<&'static str>, String>;
#[derive(Default)]
pub(super) struct Panel {
    status: Option<Status>,
    pending: Option<Pending>,
}
struct Pending {
    action: ClaudeAction,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Status>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Panel {
    fn start(&mut self, ctx: &Context, action: ClaudeAction) {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.status = None;
        self.pending = Some(Pending {
            action,
            stop: stop.clone(),
            rx,
        });
        let ctx = ctx.clone();
        if cfg!(test) {
            let _ = tx.send(Ok((action == ClaudeAction::SignIn).then_some("Max")));
            ctx.request_repaint();
            return;
        }
        std::thread::spawn(move || {
            let result = provider::claude_connection(action, &stop);
            if tx.send(result).is_ok() {
                ctx.request_repaint();
            }
        });
    }
}
impl Molt {
    pub(super) fn claude_settings(&mut self, ui: &mut Ui) {
        if back_header(ui, "Claude Code plan") {
            self.back_from_models();
            return;
        }
        ui.label("Use a Claude subscription through the official Claude Code CLI. Claude Code handles sign-in, credentials and sign-out. Molt never imports them.");
        ui.weak("Check /usage in Claude Code for limits. Turn off usage credits there to stop at plan limits. No API-key fallback.");
        if self.setup.blocked(Provider::ClaudeCode).is_some() {
            self.setup.tool_help(ui, Provider::ClaudeCode);
            return;
        }
        let ModelPage::Claude(panel) = &mut self.overlay.models else {
            return;
        };
        if let Some(pending) = &panel.pending {
            let login = pending.action == ClaudeAction::SignIn;
            panel.status = Some(match pending.rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err("Claude Code check interrupted.".into())
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.label(if login {
                        "Finish Claude Code sign-in in your browser…"
                    } else {
                        "Checking Claude Code…"
                    });
                    if ui.button("Cancel").clicked() {
                        panel.pending = None;
                    }
                    return;
                }
            });
            panel.pending = None;
            if login && !ui.input(|i| i.focused) {
                ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
            }
        }
        match &panel.status {
            Some(Ok(Some(tier))) => {
                ui.strong(format!(
                    "Connected · Claude {tier} · Model access unverified"
                ));
            }
            Some(Ok(None)) => {
                ui.label("Signed out of Claude Code.");
            }
            Some(Err(message)) => {
                ui.colored_label(ui.visuals().error_fg_color, message);
            }
            None => {
                ui.label("Check the CLI subscription without sending a prompt.");
            }
        }
        if ui.button("Check subscription").clicked() {
            panel.start(ui.ctx(), ClaudeAction::Check);
        } else if matches!(panel.status, Some(Ok(None)))
            && ui
                .add_enabled(
                    self.workers.is_empty(),
                    Button::new("Sign in with Claude Code"),
                )
                .clicked()
        {
            panel.start(ui.ctx(), ClaudeAction::SignIn);
        } else if matches!(panel.status, Some(Ok(Some(_))))
            && self.overlay.model_choice_button(ui, "Choose model")
        {
            let model = if self.prefs.model.provider == Provider::ClaudeCode {
                self.prefs.model.clone()
            } else {
                Model::new(Provider::ClaudeCode)
            };
            self.overlay.models.choose(model);
        }
    }
}
