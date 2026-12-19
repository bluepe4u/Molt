//! Only the official CLI handles authentication. The UI receives a status enum.
use super::setup::ModelPage;
use super::{controls::back_header, *};
use crate::provider::{self, CodexStatus, Model, Provider};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

#[derive(Default)]
pub(super) struct Panel {
    status: Option<CodexStatus>,
    pending: Option<Check>,
}
struct Check {
    stop: Arc<AtomicBool>,
    result: mpsc::Receiver<CodexStatus>,
    login: bool,
}
impl Drop for Check {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Panel {
    fn start(&mut self, ctx: &Context, login: bool) {
        if self.pending.is_some() || (login && self.status != Some(CodexStatus::SignedOut)) {
            return;
        }
        if cfg!(test) {
            self.status = Some(if login {
                CodexStatus::Connected
            } else {
                CodexStatus::SignedOut
            });
            return;
        }
        self.status = None;
        let (tx, result) = mpsc::channel();
        let ctx = ctx.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        self.pending = Some(Check {
            stop,
            result,
            login,
        });
        std::thread::spawn(move || {
            if tx.send(provider::codex_connection(login, &signal)).is_ok() {
                ctx.request_repaint();
            }
        });
    }
    fn show(&mut self, ui: &mut Ui) {
        use CodexStatus::*;
        if let Some(job) = &self.pending {
            match job.result.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ui.label(if job.login {
                        "Finish signing in with Codex in your browser."
                    } else {
                        "Checking Codex…"
                    });
                    if ui.button("Cancel").clicked() {
                        self.pending = None;
                    }
                    return;
                }
                result => self.status = Some(result.unwrap_or(CheckFailed)),
            }
            self.pending = None;
        }
        ui.label(match self.status {
            None => "Sign-in not checked. Only the official Codex CLI can open browser sign-in.",
            Some(Missing) => "Install Codex and rescan tools.",
            Some(SignedOut) => "Signed out. Codex opens your browser to sign in with ChatGPT.",
            Some(Connected) => "Signed in with ChatGPT via Codex · Model access unverified",
            Some(OtherLogin) => "Different login detected. Switch to ChatGPT in Codex first.",
            Some(CheckFailed) => "Couldn’t verify Codex. Check your CLI version and login status.",
            Some(LoginFailed) => "Sign-in didn’t finish. Check status and try again.",
        });
        ui.horizontal(|ui| {
            if ui.button("Check sign-in").clicked() {
                self.start(ui.ctx(), false);
            }
            if self.status == Some(SignedOut) && ui.button("Sign in with Codex").clicked() {
                self.start(ui.ctx(), true);
            }
        });
    }
}
impl Molt {
    pub(super) fn codex_settings(&mut self, ui: &mut Ui) {
        if back_header(ui, "Codex / ChatGPT") {
            self.overlay.models = ModelPage::Overview;
            return;
        }
        ui.weak("ChatGPT plan via the official Codex CLI · No API billing fallback");
        self.setup.tool_help(ui, Provider::OpenAI);
        if self.setup.blocked(Provider::OpenAI).is_none()
            && let ModelPage::Codex(panel) = &mut self.overlay.models
        {
            panel.show(ui);
        }
        if ui.button("Choose model").clicked() {
            let model = if self.prefs.model.provider == Provider::OpenAI {
                self.prefs.model.clone()
            } else {
                Model::new(Provider::OpenAI)
            };
            self.overlay.models = ModelPage::Choose {
                model,
                provider_only: true,
            };
        }
    }
}
