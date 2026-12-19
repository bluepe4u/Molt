//! Human-only terminal state. Never serialized or referenced by the harness.
mod process;
mod screen;
use crate::ui::scroll::{self, NamedScroll};
use crate::{
    art::{self, Icon},
    ui::panels::{empty_state, primary},
    workbench::{Action, overlaps},
};
use eframe::egui::*;
use portable_pty::PtySize;
use process::Process;
use screen::Display;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub(crate) struct Terminals(BTreeMap<PathBuf, Tab>);
#[derive(Default)]
struct Tab {
    command: String,
    reply: String,
    status: String,
    size: PtySize,
    display: Option<Arc<Mutex<Display>>>,
    lines: Vec<String>,
    process: Option<Process>,
    stopping: bool,
    busy: bool,
}

impl Terminals {
    pub fn focus(&self, ctx: &Context, root: &Path) {
        let live = self.0.get(root).is_some_and(|tab| tab.process.is_some());
        ctx.memory_mut(|m| m.request_focus(input_id(root, live)));
    }
    pub fn running(&self) -> impl Iterator<Item = &Path> {
        self.0
            .iter()
            .filter(|(_, tab)| tab.process.is_some())
            .map(|(root, _)| root.as_path())
    }
    pub fn active(&self, path: &Path) -> bool {
        self.running().any(|root| overlaps(root, path))
    }
    pub fn poll(&mut self) -> bool {
        let mut finished = false;
        for t in self.0.values_mut() {
            if let Some(status) = t.process.as_ref().and_then(Process::poll) {
                finished = true;
                t.process = None;
                t.status = status;
                t.reply.clear();
                t.busy = false;
                t.stopping = false;
            }
        }
        finished
    }
    pub fn start(&mut self, ctx: &Context, root: PathBuf, script: String) {
        let tab = self.0.entry(root.clone()).or_default();
        let display = Arc::new(Mutex::new(Display::new(tab.size)));
        tab.process = Some(Process::start(ctx, root, script, tab.size, display.clone()));
        tab.display = Some(display);
        tab.lines.clear();
        tab.status = "Running".into();
        tab.reply.clear();
    }
    pub fn panel(&mut self, ui: &mut Ui, root: &Path, blocked: bool) -> Option<Action> {
        let tab = self.0.entry(root.to_owned()).or_default();
        let mut action = None;
        let mut clear = false;
        ui.push_id(("terminal", root), |ui| {
            let c = art::colors(!ui.visuals().dark_mode);
            let running = tab.process.is_some();
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(20.), Sense::hover());
                art::icon(ui.painter(), r.center(), Icon::Terminal, c.muted);
                ui.label(RichText::new(crate::agent::SHELL).font(art::bold(13.)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !running && (tab.display.is_some() || !tab.command.is_empty()) {
                        clear = ui
                            .small_button("Clear")
                            .on_hover_text("Clear command and output")
                            .clicked();
                    }
                    if !running && tab.status.starts_with("Exit ") {
                        let color = if tab.status == "Exit 0" {
                            c.muted
                        } else {
                            c.accent
                        };
                        ui.label(RichText::new(&tab.status).size(12.).color(color));
                    }
                });
            });
            let path = root.display().to_string();
            let folder = root
                .file_name()
                .map(|s| s.to_string_lossy())
                .unwrap_or_else(|| path.as_str().into());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(20.), Sense::hover());
                art::icon(ui.painter(), r.center(), Icon::Folder, c.faint);
                ui.add(
                    Label::new(RichText::new(folder.as_ref()).size(12.5).color(c.muted)).truncate(),
                )
                .on_hover_text(&path);
            });
            if !running && !tab.status.is_empty() && !tab.status.starts_with("Exit ") {
                ui.add(Label::new(RichText::new(&tab.status).color(c.accent)).truncate())
                    .on_hover_text(&tab.status);
            }
            tab.output(ui);
            if tab.process.is_some() {
                tab.input(ui, root);
            } else if tab.review(ui, root, blocked) {
                action = Some(Action::Terminal(root.to_owned(), tab.command.clone()));
            }
        });
        if clear {
            self.0.remove(root);
        }
        action
    }
    pub fn forget(&mut self, root: &Path) {
        self.0
            .retain(|k, t| t.process.is_some() || !k.starts_with(root));
    }
    pub fn shutdown(&mut self) {
        for tab in self.0.values_mut() {
            if let Some(proc) = tab.process.take() {
                proc.shutdown();
            }
        }
    }
}
fn input_id(root: &Path, live: bool) -> Id {
    Id::new(("local-terminal", root, live))
}
impl Tab {
    fn input(&mut self, ui: &mut Ui, root: &Path) {
        let Some(proc) = &self.process else { return };
        ui.horizontal(|ui| {
            ui.label(if self.stopping {
                "Stopping…"
            } else {
                "Running"
            })
            .on_hover_text(format!(
                "{}\nHiding the terminal does not stop this command.",
                self.command
            ));
            if ui
                .button("Interrupt")
                .on_hover_text("Send Ctrl+C")
                .clicked()
            {
                self.busy = !proc.send(vec![3]);
            }
            if ui
                .button("Stop")
                .on_hover_text("End this terminal job")
                .clicked()
            {
                self.stopping = proc.stop();
                self.busy = !self.stopping;
            }
        });
        crate::ui::named_input(
            ui.add(
                TextEdit::singleline(&mut self.reply)
                    .id(input_id(root, true))
                    .margin(vec2(10., 7.))
                    .hint_text("Input for running process")
                    .font(TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .char_limit(4096),
            ),
            "Input for running process",
        );
        ui.horizontal(|ui| {
            let valid = self.reply.is_empty()
                || (!self.reply.contains(['\n', '\r'])
                    && molt::agent::reviewable_script(&self.reply));
            if ui
                .add_enabled(
                    valid && !self.stopping,
                    primary("Send line", !ui.visuals().dark_mode),
                )
                .clicked()
            {
                let mut bytes = self.reply.as_bytes().to_vec();
                bytes.push(b'\r');
                self.busy = !proc.send(bytes);
                if !self.busy {
                    self.reply.clear();
                }
            }
            ui.weak(if self.busy {
                "Busy · try again"
            } else {
                "Input may be echoed"
            });
        });
    }
    fn review(&mut self, ui: &mut Ui, root: &Path, blocked: bool) -> bool {
        ScrollArea::vertical()
            .id_salt("command")
            .max_height(65.)
            .show_named(ui, "terminal command", |ui| {
                crate::ui::named_input(
                    ui.add(
                        TextEdit::multiline(&mut self.command)
                            .id(input_id(root, false))
                            .font(TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .margin(vec2(10., 8.))
                            .desired_rows(2)
                            .char_limit(8193)
                            .hint_text("Enter a local command"),
                    ),
                    "Local command",
                );
            });
        let valid = molt::agent::reviewable_script(&self.command);
        ui.horizontal(|ui| {
            if !valid && !self.command.trim().is_empty() {
                ui.weak("Check length or controls");
            } else if blocked {
                ui.weak("Folder busy");
            } else {
                ui.label(RichText::new("Local only").weak().size(12.))
                    .on_hover_text("No chat sharing or recovery checkpoints");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled(
                    valid && !blocked,
                    primary("Review command…", !ui.visuals().dark_mode),
                )
                .clicked()
            })
            .inner
        })
        .inner
    }

    fn output(&mut self, ui: &mut Ui) {
        let running = self.process.is_some();
        let height = (ui.available_height() - if running { 120. } else { 114. }).max(50.);
        let c = art::colors(!ui.visuals().dark_mode);
        let font = FontId::monospace(12.);
        let (w, h) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
        let size = PtySize {
            rows: (((height - 16.) / h) as u16).clamp(3, 100),
            cols: (((ui.available_width() - 28.) / w) as u16).clamp(20, 240),
            ..Default::default()
        };
        if (self.size.rows, self.size.cols) != (size.rows, size.cols)
            && self.process.as_ref().is_none_or(|p| p.resize(size))
        {
            self.size = size;
        }
        if let Some(display) = &self.display {
            if let Ok(mut d) = display.try_lock() {
                d.refresh(&mut self.lines);
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(32));
            }
        }
        Frame::new()
            .fill(c.side)
            .stroke(Stroke::new(1_f32, c.edge))
            .corner_radius(8)
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_min_size(vec2(ui.available_width(), height - 16.));
                if self.lines.is_empty() {
                    if height > 144. {
                        ui.add_space((height - 134.) / 2.);
                        empty_state(
                            ui,
                            Icon::Terminal,
                            "Local terminal",
                            "Review a command below to start.\nOutput stays out of chat.",
                        );
                    } else {
                        ui.weak("Output stays out of chat.");
                    }
                    return;
                }
                ui.spacing_mut().item_spacing.y = 0.;
                let output = ScrollArea::both()
                    .scroll_source(scroll::sources(ui))
                    .id_salt("screen")
                    .max_height(height - 16.)
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show_rows(ui, h, self.lines.len(), |ui, range| {
                        for row in &self.lines[range] {
                            ui.add(
                                Label::new(RichText::new(row).font(font.clone()))
                                    .extend()
                                    .selectable(true),
                            );
                        }
                    });
                scroll::accessible(ui, "terminal output", output);
            });
    }
}

#[cfg(test)]
mod tests;
