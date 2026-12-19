//! Local installation hints only. No execution, account probes or network on scan.
use super::*;
use crate::provider::{self, Model, Provider};
use std::{path::PathBuf, sync::mpsc};

#[derive(Default)]
struct Tools {
    claude: Option<PathBuf>,
    codex: Option<PathBuf>,
    ollama: Option<PathBuf>,
    curl: Option<PathBuf>,
    git: Option<PathBuf>,
}
impl Tools {
    fn detect() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        let find = |tool| provider::executable(tool).ok();
        Self {
            claude: find("claude"),
            codex: find("codex"),
            ollama: find("ollama"),
            curl: find("curl"),
            git: find("git"),
        }
    }
}

#[derive(Default)]
pub(crate) struct Setup {
    pub(crate) first_run: bool,
    tools: Option<Tools>,
    scan: Option<mpsc::Receiver<Tools>>,
    failed: bool,
}
impl Setup {
    fn poll(&mut self, ctx: &Context) {
        if let Some(rx) = &self.scan {
            match rx.try_recv() {
                Ok(found) => self.tools = Some(found),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => self.failed = true,
            }
            self.scan = None;
        } else if self.tools.is_none() && !self.failed {
            let (tx, rx) = mpsc::channel();
            self.scan = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                if tx.send(Tools::detect()).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
    }
    #[cfg(test)]
    pub(super) fn fixture(&mut self) {
        self.first_run = true;
        self.tools = Some(Tools {
            codex: Some("fixture/codex".into()),
            curl: Some("fixture/curl".into()),
            ..Default::default()
        });
    }
}

impl Molt {
    pub(super) fn welcome_strip(&mut self, ui: &mut Ui, dock: Rect) {
        let c = self.palette();
        let rect = Rect::from_center_size(
            dock.center_bottom() + vec2(0., 84.),
            vec2(dock.width().min(512.), 96.),
        );
        let mut body = space(ui, rect);
        Frame::new()
            .fill(c.side)
            .stroke(Stroke::new(1_f32, c.edge))
            .corner_radius(13.)
            .inner_margin(Margin::symmetric(14, 10))
            .show(&mut body, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Welcome to Molt").font(bold(14.)));
                    ui.weak("No account needed to browse.");
                });
                ui.add_space(3.);
                ui.horizontal(|ui| {
                    if ui
                        .add_sized(
                            [126., 28.],
                            panels::primary("Set up models", self.prefs.light),
                        )
                        .clicked()
                    {
                        self.open(Dialog::Setup);
                    }
                    if ui
                        .add_sized([108., 28.], Button::new("Explore files"))
                        .clicked()
                    {
                        self.setup.first_run = false;
                        self.work(ui.ctx(), View::Files(Default::default()));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(Button::new("Not now").frame(false)).clicked() {
                            self.setup.first_run = false;
                            self.focus = true;
                        }
                    });
                });
            });
    }

    fn blank_welcome_chat(&self) -> bool {
        self.setup.first_run
            && self.active == 0
            && self.chats.len() == 1
            && self.session().history.is_empty()
            && self.chats[0].draft.is_empty()
            && !self.running(0)
            && self.bench.confirm.is_none()
    }

    fn setup_default(&mut self, model: Model) {
        if !self.prefs.enabled(&model) {
            return;
        }
        if self.blank_welcome_chat() {
            let session = &mut self.chats[0].session;
            if session.model.provider != model.provider && session.policy == crate::Policy::Inspect
            {
                session.policy = crate::Policy::Ask;
            }
            session.model = model.clone();
        }
        self.prefs.remember(&model);
        self.prefs.model = model;
        self.setup.first_run = false;
        self.focus = true;
        self.dialog = None;
        self.picker = Default::default();
        self.dirty();
    }

    pub(super) fn setup_guide(&mut self, ui: &mut Ui) {
        self.setup.poll(ui.ctx());
        ui.spacing_mut().item_spacing.y = 7.;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(50., 38.), Sense::hover());
            pip(ui.painter(), r.center(), 0.51, 0.65, 0., Vec2::ZERO);
            ui.label(RichText::new("Choose a connection").font(bold(18.)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(self.setup.scan.is_none(), Button::new("Rescan"))
                    .clicked()
                {
                    self.setup.tools = None;
                    self.setup.failed = false;
                    self.picker = Default::default();
                    self.setup.poll(ui.ctx());
                }
            });
        });
        ui.weak("Checks for local tools only. No sign-in checks or prompts sent.");
        ui.label(if self.blank_welcome_chat() {
            "Use a model for this empty chat and new conversations."
        } else {
            "Choose a default for new conversations only. This chat will not change."
        });
        let mut choice = None;
        let mut chatgpt = false;
        if let Some(tools) = &self.setup.tools {
            for (provider, title, path, install) in [
                (
                    Provider::Claude,
                    "Claude Code",
                    &tools.claude,
                    "https://code.claude.com/docs/en/setup",
                ),
                (
                    Provider::OpenAI,
                    "Codex / ChatGPT",
                    &tools.codex,
                    "https://developers.openai.com/codex/cli/",
                ),
            ] {
                service(
                    ui,
                    provider,
                    title,
                    if path.is_some() {
                        "CLI found"
                    } else {
                        "CLI not found"
                    },
                    path.as_deref(),
                    |ui| {
                        if path.is_some() {
                            let model = Model::new(provider);
                            if ui.button(format!("Use {}", model.label())).clicked() {
                                choice = Some(model);
                            }
                            if provider == Provider::OpenAI {
                                chatgpt = ui.button("Sign-in settings").clicked();
                            }
                        } else {
                            ui.hyperlink_to("Install guide", install);
                        }
                    },
                );
            }
            let (loading, tags) = self.picker.poll_local();
            let mut list = false;
            let status = if tools.curl.is_none() {
                "Install curl to list models"
            } else if tools.ollama.is_some() {
                "CLI found · Server unchecked"
            } else {
                "Local · 127.0.0.1:11434"
            };
            service(
                ui,
                Provider::Ollama,
                "Ollama",
                status,
                tools.ollama.as_deref(),
                |ui| {
                    list = ui
                        .add_enabled(
                            !loading && tools.curl.is_some(),
                            Button::new(if loading { "Listing…" } else { "List models" }),
                        )
                        .on_hover_text("Check 127.0.0.1:11434 only. No downloads.")
                        .clicked();
                    if tools.ollama.is_none() {
                        ui.hyperlink_to("Install guide", "https://ollama.com/download");
                    }
                },
            );
            if let Some(result) = tags {
                match result {
                    Ok(tags) => {
                        ScrollArea::vertical()
                            .id_salt("setup-tags")
                            .max_height(90.)
                            .show(ui, |ui| {
                                for tag in tags {
                                    if ui
                                        .add(Button::new(format!("Use {tag}")).truncate())
                                        .clicked()
                                    {
                                        choice = Some(Model::new(Provider::Ollama).with_id(tag));
                                    }
                                }
                            });
                    }
                    Err(_) => {
                        ui.weak(
                            "No local models available. Start Ollama, load a model and try again.",
                        );
                    }
                }
            }
            if list {
                self.picker.list_local(ui.ctx());
            }
            if tools.claude.is_some() {
                ui.weak("Claude Code: run claude auth login in your terminal to sign in.");
            }
            ui.weak(if tools.git.is_some() {
                "Git found · Review changes offline in the Git panel."
            } else {
                "Git not found · Install Git for branches and diffs."
            });
        } else {
            ui.weak(if self.setup.failed {
                "Scan interrupted. Select Rescan to try again."
            } else {
                "Looking for local tools…"
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.strong("Anthropic, OpenAI or Gemini API");
                ui.weak("OS credential store · Separate API billing");
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Direct API").clicked() {
                    self.open(Dialog::Settings);
                    self.page = Page::Models;
                    self.overlay.direct = Some(Default::default());
                }
            });
        });
        ui.add_space(4.);
        ui.horizontal(|ui| {
            if ui.button("Model settings").clicked() || chatgpt {
                self.open(Dialog::Settings);
                self.page = Page::Models;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    ui.close();
                }
            });
        });
        if let Some(model) = choice {
            self.setup_default(model);
        }
    }
}

fn service(
    ui: &mut Ui,
    provider: Provider,
    name: &str,
    status: &str,
    path: Option<&Path>,
    actions: impl FnOnce(&mut Ui),
) {
    let c = colors(!ui.visuals().dark_mode);
    Frame::new()
        .fill(c.side)
        .corner_radius(10.)
        .inner_margin(10.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(24., 34.), Sense::hover());
                provider_icon(ui.painter(), r.center(), provider, c);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.label(RichText::new(name).font(bold(13.)));
                    let hint = ui.label(RichText::new(status).size(12.).color(c.muted));
                    if let Some(path) = path {
                        hint.on_hover_text(path.display().to_string());
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), actions);
            });
        });
}
