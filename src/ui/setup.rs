//! Shared Models page. Scans look for files only, never accounts or live services.
use super::controls::{Feedback, back_header, group, palette, setting};
use super::*;
use crate::provider::{self, Model, Provider};
use std::{path::PathBuf, sync::mpsc};

#[derive(Default)]
struct Tools {
    claude: Option<PathBuf>,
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
    pub(super) fn poll(&mut self, ctx: &Context) {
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
    // This is local prerequisite evidence, not authentication or model access.
    pub(crate) fn blocked(&self, provider: Provider) -> Option<&'static str> {
        if !matches!(provider, Provider::Ollama | Provider::ClaudeCode) {
            return None;
        }
        let Some(tools) = &self.tools else {
            return Some(if self.failed {
                "Tool scan interrupted · Rescan in Models"
            } else {
                "Tools not checked yet · Models"
            });
        };
        match provider {
            Provider::ClaudeCode if tools.claude.is_none() => {
                Some("Claude Code not found · Set up models")
            }
            Provider::Ollama if tools.curl.is_none() => Some("curl not found · Set up models"),
            _ => None,
        }
    }
    fn rescan(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(self.scan.is_none(), Button::new("Rescan tools"))
            .on_hover_text(
                "Look for local executables only. No sign-in checks or network requests.",
            )
            .clicked()
        {
            self.tools = None;
            self.failed = false;
            self.poll(ui.ctx());
        }
    }
    pub(super) fn tool_help(&mut self, ui: &mut Ui, provider: Provider) {
        if self.blocked(provider).is_none() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if self.tools.is_none() {
                ui.label(if self.failed {
                    "Tool scan interrupted"
                } else {
                    "Checking local tools…"
                });
            } else {
                let (name, url) = match provider {
                    Provider::ClaudeCode => {
                        ("Claude Code", "https://code.claude.com/docs/en/setup")
                    }
                    Provider::Ollama => ("curl", "https://curl.se/download.html"),
                    _ => return,
                };
                ui.label(format!("{name} not found."));
                ui.hyperlink_to(format!("Install {name}"), url);
            }
            self.rescan(ui);
        });
    }
    #[cfg(test)]
    pub(super) fn missing_tools(&mut self) {
        self.scan = None;
        self.failed = false;
        self.first_run = true;
        self.tools = Some(Tools::default());
    }
    #[cfg(test)]
    pub(super) fn fixture(&mut self) {
        self.scan = None;
        self.failed = false;
        self.first_run = true;
        self.tools = Some(Tools {
            curl: Some("fixture/curl".into()),
            claude: Some("fixture/claude".into()),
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
                    ui.label(RichText::new("Welcome to Molt").size(14.));
                    ui.weak("Set up a model to chat, or browse files offline.");
                });
                ui.add_space(3.);
                ui.horizontal(|ui| {
                    if ui
                        .add_sized(
                            [110., 28.],
                            panels::primary("Set up models", self.prefs.light),
                        )
                        .clicked()
                    {
                        self.open_models();
                    }
                    if ui
                        .add_sized([96., 28.], Button::new("Explore files"))
                        .clicked()
                    {
                        self.work(ui.ctx(), View::Files(Default::default()));
                        if self.bench.open {
                            self.setup.first_run = false;
                        }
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

    pub(super) fn blank_welcome_chat(&self) -> bool {
        self.setup.first_run
            && self.chats.len() == 1
            && self.session().history.is_empty()
            && !self.chats[&self.active].has_draft()
            && !self.running(self.active)
            && self.warning.is_none()
            && self.bench.confirm.is_none()
    }

    pub(super) fn open_models(&mut self) {
        self.open(Dialog::Settings);
        self.page = Page::Models;
    }

    pub(super) fn default_action(&self) -> &'static str {
        if self.blank_welcome_chat() {
            "Use here and for new chats"
        } else {
            "Use for new conversations"
        }
    }

    pub(super) fn setup_default(&mut self, model: Model) {
        if !self.prefs.enabled(&model) {
            return;
        }
        let welcome = self.blank_welcome_chat() && self.setup.blocked(model.provider).is_none();
        if welcome {
            let session = &mut self.chats[&self.active].session;
            if (session.model.provider != model.provider && session.policy == crate::Policy::Auto)
                || (session.model != model && session.policy == crate::Policy::FullAccess)
            {
                session.policy = crate::Policy::Manual;
            }
            session.model = model.clone();
        }
        self.prefs.remember(&model);
        self.prefs.model = model;
        if welcome {
            self.setup.first_run = false;
            self.dismiss_dialog();
        } else {
            self.overlay.models = ModelPage::Overview;
            self.picker = Default::default();
        }
    }

    fn models_header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add_space(2.);
            ui.image((self.brand_id(), Vec2::splat(30.)));
            ui.label(RichText::new("Models").size(type_scale::TITLE));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.setup.rescan(ui);
            });
        });
        ui.weak(if self.blank_welcome_chat() {
            "Choose a connection below, then select a model for your first chat."
        } else {
            "Changing the default won’t switch an open chat."
        });
    }

    pub(super) fn models(&mut self, ui: &mut Ui) {
        match self.overlay.models {
            ModelPage::ChatGPT(_) => self.chatgpt_settings(ui),
            ModelPage::Claude(_) => self.claude_settings(ui),
            ModelPage::Direct(_) => self.direct_settings(ui),
            ModelPage::Gateway(_) => self.api_settings(ui),
            ModelPage::Choose { .. } => self.choose_default(ui),
            ModelPage::Ollama => self.ollama_settings(ui),
            ModelPage::Overview => self.connections(ui),
        }
    }

    fn connections(&mut self, ui: &mut Ui) {
        self.models_header(ui);
        group(ui, |ui| {
            let model = &self.prefs.model;
            let summary = if let Some(reason) = self.setup.blocked(model.provider) {
                format!("{} · {reason}", model.label())
            } else if self.prefs.enabled(model) {
                format!("{} · {}", model.label(), picker::route_name(model.provider))
            } else {
                format!("{} · Unavailable. Choose a replacement.", model.label())
            };
            setting(ui, "Default for new chats", &summary, |ui| {
                if self.overlay.model_choice_button(ui, "Change default") {
                    self.overlay.models.choose(model.clone());
                }
            });
        });

        let tools = self.setup.tools.as_ref();
        let cli = |found: bool| {
            if found {
                "CLI found · Unverified"
            } else {
                "CLI not found"
            }
        };
        let server = match tools {
            Some(t) if t.curl.is_none() => "Requires curl",
            Some(t) if t.ollama.is_some() => cli(true),
            Some(_) => "Server unverified",
            None if self.setup.failed => "Scan interrupted",
            None => "Scanning…",
        };
        let local = match self.picker.poll_local() {
            (true, _) => "Listing…".into(),
            (_, Some(Ok(tags))) => format!("{} listed · Unverified", tags.len()),
            (_, Some(Err(_))) => "Listing failed".into(),
            _ => server.to_owned(),
        };
        ui.label(RichText::new("Plans and local models").size(type_scale::LABEL));
        group(ui, |ui| {
            if connection(
                ui,
                "ChatGPT plan",
                "Native Responses · Sign in with ChatGPT",
                "No API key",
                Icon::Chat,
            ) {
                self.overlay.models = ModelPage::ChatGPT(Default::default());
            }
            if connection(
                ui,
                "Claude Code plan",
                "Subscription via the official CLI",
                tools.map_or(
                    if self.setup.failed {
                        "Scan interrupted"
                    } else {
                        "Scanning…"
                    },
                    |t| cli(t.claude.is_some()),
                ),
                Icon::Chat,
            ) {
                self.overlay.models = ModelPage::Claude(Default::default());
            }
            if connection(
                ui,
                "Ollama",
                "Local server · No API key",
                &local,
                Icon::Work,
            ) {
                self.overlay.models = ModelPage::Ollama;
            }
        });
        ui.label(
            RichText::new("API access · Billed separately from subscriptions")
                .size(type_scale::LABEL),
        );
        let profiles = &self.prefs.gateways;
        group(ui, |ui| {
            if api_connection(
                ui,
                profiles,
                |p| matches!(p, Provider::Direct(_)),
                "Direct API",
                "Anthropic, OpenAI or Gemini key",
                Icon::Globe,
            ) {
                self.overlay.models = ModelPage::Direct(Default::default());
            }
            if api_connection(
                ui,
                profiles,
                |p| matches!(p, Provider::Api(_)),
                "API gateways",
                "Trusted gateway · No key in Molt",
                Icon::Code,
            ) {
                self.overlay.models = ModelPage::Gateway(Default::default());
            }
        });
        ui.weak("Configured means model IDs are saved. Neither saved models nor detected tools confirm sign-in or live access.");
        if let Some(tools) = tools {
            ui.weak(if tools.git.is_some() {
                "Git found · Review changes offline in the Git panel."
            } else {
                "Git not found · Install Git for branches and diffs."
            });
        }
        self.reviewers(ui);
    }

    pub(super) fn back_from_models(&mut self) -> bool {
        if !matches!(
            self.overlay.models,
            ModelPage::Choose { .. } | ModelPage::ChatGPT(_) | ModelPage::Claude(_)
        ) {
            return false;
        }
        if let ModelPage::Choose { parent, .. } = std::mem::take(&mut self.overlay.models) {
            self.overlay.models = *parent;
            self.overlay.focus_model_choice = true;
        }
        let plan = self.picker.plan.take();
        self.picker = Default::default();
        if matches!(self.overlay.models, ModelPage::ChatGPT(_)) {
            self.picker.plan = plan;
        }
        true
    }

    fn choose_default(&mut self, ui: &mut Ui) {
        let ModelPage::Choose { model, parent } = &self.overlay.models else {
            return;
        };
        let mut model = model.clone();
        let provider_only = !matches!(**parent, ModelPage::Overview);
        if back_header(
            ui,
            if provider_only {
                model.provider.name()
            } else {
                "Choose a default model"
            },
        ) {
            self.back_from_models();
            return;
        }
        if self.setup.blocked(model.provider).is_some() {
            self.setup.tool_help(ui, model.provider);
            ui.weak("Saving a default won’t finish setup. Rescan after installation or choose another model.");
        } else {
            ui.weak("Select a model, then confirm below. Model access is unverified.");
        }
        let reduced = self.reduced();
        let used = ui.cursor().top() - ui.max_rect().top();
        let height = (ui.clip_rect().height() - used - 68.).clamp(200., 430.);
        if let Some(choice) = ui
            .scope(|ui| {
                self.picker
                    .controls(ui, &model, provider_only, &mut self.prefs, height, reduced)
            })
            .inner
        {
            model = choice;
        }
        let apply = ui
            .horizontal(|ui| {
                let save = ui
                    .add_enabled(
                        self.prefs.enabled(&model),
                        panels::primary(
                            if self.setup.blocked(model.provider).is_some() {
                                "Save preference only"
                            } else {
                                self.default_action()
                            },
                            self.prefs.light,
                        ),
                    )
                    .clicked();
                let route = picker::route_name(model.provider);
                ui.add(Label::new(format!("{route} · {}", model.label())).truncate())
                    .on_hover_text(format!("{route} · {}", model.id));
                save
            })
            .inner;
        if apply {
            self.setup_default(model);
        } else if let ModelPage::Choose { model: staged, .. } = &mut self.overlay.models {
            *staged = model;
        }
    }

    fn ollama_settings(&mut self, ui: &mut Ui) {
        if back_header(ui, "Ollama") {
            self.overlay.models = ModelPage::Overview;
            return;
        }
        ui.label(Provider::Ollama.instructions());
        let tools = self.setup.tools.as_ref();
        if tools.is_some_and(|t| t.ollama.is_none()) {
            ui.hyperlink_to("Install Ollama", "https://ollama.com/download");
        }
        let can_list = tools.is_some_and(|t| t.curl.is_some());
        if self.setup.scan.is_some() {
            Feedback::Loading.show(ui, "Looking for local tools…");
        } else if !can_list {
            Feedback::Unavailable.show(ui, "Install curl and rescan tools to list models.");
        }
        let label = self.default_action();
        let (loading, tags) = self.picker.poll_local();
        let list = ui
            .add_enabled(
                can_list && !loading,
                Button::new(if loading { "Listing…" } else { "List models" }),
            )
            .clicked();
        let mut choice = None;
        match tags {
            Some(Ok(tags)) => {
                ui.weak("Listed by the local server · Inference not tested");
                group(ui, |ui| {
                    for tag in tags {
                        setting(ui, tag, "", |ui| {
                            if ui.button(label).on_hover_text(tag).clicked() {
                                choice = Some(Model::new(Provider::Ollama).with_id(tag));
                            }
                        });
                    }
                });
            }
            Some(Err(_)) => Feedback::Error.show(
                ui,
                "No models listed. Start Ollama with an installed model and try again.",
            ),
            None => (),
        }
        if list {
            self.picker.list_local(ui.ctx());
        } else if let Some(model) = choice {
            self.setup_default(model);
        }
    }
}

// Only one editor can exist. Back drops any temporary key or account worker.
#[derive(Default)]
pub(super) enum ModelPage {
    #[default]
    Overview,
    Choose {
        model: Model,
        parent: Box<ModelPage>,
    },
    Ollama,
    ChatGPT(chatgpt::Panel),
    Claude(claude::Panel),
    Direct(direct::DirectForm),
    Gateway(settings::ApiForm),
}

impl Overlay {
    pub(super) fn model_choice_button(&mut self, ui: &mut Ui, label: &str) -> bool {
        let response = ui.button(label);
        if std::mem::take(&mut self.focus_model_choice) {
            response.request_focus();
        }
        response.clicked()
    }
}

impl ModelPage {
    // Keep the originating panel, including already checked subscription
    // status, without running another check or committing the staged model.
    pub(super) fn choose(&mut self, model: Model) {
        let parent = Box::new(std::mem::take(self));
        *self = Self::Choose { model, parent };
    }
}

fn api_connection(
    ui: &mut Ui,
    profiles: &[Model],
    include: impl Fn(Provider) -> bool,
    title: &str,
    hint: &str,
    glyph: Icon,
) -> bool {
    let mut services = Vec::new();
    let mut count = 0;
    for model in profiles.iter().filter(|m| include(m.provider)) {
        count += 1;
        let name = model.provider.name().trim_end_matches(" API");
        if !services.contains(&name) {
            services.push(name);
        }
    }
    let summary = services.join(" · ");
    connection(
        ui,
        title,
        if count == 0 { hint } else { &summary },
        &configured(count),
        glyph,
    )
}

fn configured(models: usize) -> String {
    if models == 0 {
        "Available to set up".into()
    } else {
        format!("{models} configured · Unverified")
    }
}

fn connection(ui: &mut Ui, title: &str, detail: &str, status: &str, glyph: Icon) -> bool {
    let c = palette(ui);
    let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 50.), Sense::click());
    named_button(ui, &hit, title);
    ui.ctx().accesskit_node_builder(hit.id, |node| {
        node.set_description(format!("{detail}. {status}"))
    });
    let p = ui.painter();
    if hit.hovered() {
        p.rect_filled(r, 8., c.hover);
    }
    icon(p, r.left_center() + vec2(14., 0.), glyph, c.muted);
    icon(p, r.right_center() - vec2(12., 0.), Icon::Right, c.muted);
    let note = p.text(
        r.right_center() - vec2(28., 0.),
        Align2::RIGHT_CENTER,
        status,
        FontId::proportional(type_scale::CAPTION),
        c.muted,
    );
    let width = note.left() - r.left() - 44.;
    line(
        p,
        r.left_center() + vec2(32., -9.),
        width,
        title,
        FontId::proportional(type_scale::BODY),
        c.ink,
    );
    line(
        p,
        r.left_center() + vec2(32., 9.),
        width,
        detail,
        FontId::proportional(type_scale::CAPTION),
        c.muted,
    );
    hit.on_hover_text(format!("{title} · {status}\n{detail}"))
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}
