//! Ephemeral snapshots: dismissing the panel drops the result and reply channel.
use super::controls::Feedback;
use super::*;
use crate::provider::{
    Limit, Provider,
    plans::{self, Status},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::AtomicBool, mpsc},
    time::Duration,
};

#[derive(Default)]
pub(super) struct Panel {
    job: Option<Job>,
    result: Option<(u64, Status)>,
}
struct Job {
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<(u64, Status)>,
    handle: std::thread::JoinHandle<()>,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl Panel {
    #[cfg(test)]
    pub(super) fn simulate(&mut self) {
        assert!(self.job.is_some() || self.result.is_some());
        self.cancel();
        self.result = Some((crate::now(), Ok("Max")));
    }
    pub(super) fn shutdown(&mut self) {
        if let Some(job) = self.cancel() {
            let _ = job.handle.join();
        }
    }
    fn cancel(&mut self) -> Option<Job> {
        let job = self.job.take()?;
        job.stop.store(true, Ordering::Relaxed);
        Some(job)
    }
    fn start(&mut self, ctx: &Context) {
        if self.job.is_some() {
            return;
        }
        self.result = None;
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let handle = std::thread::spawn(move || {
            let status = if cfg!(test) {
                Err("Offline fixture")
            } else {
                plans::refresh(&signal)
            };
            if tx.send((crate::now(), status)).is_ok() {
                ctx.request_repaint();
            }
        });
        self.job = Some(Job { stop, rx, handle });
    }
    fn show(&mut self, ui: &mut Ui, now: u64) {
        if let Some(job) = &self.job {
            match job.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => (),
                result => {
                    self.result = Some(result.unwrap_or((now, Err("Check interrupted."))));
                    self.job = None;
                }
            }
        }
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(20.), Sense::hover());
            provider_icon(
                ui.painter(),
                r.center(),
                Provider::Claude,
                colors(!ui.visuals().dark_mode),
            );
            ui.strong("Claude Code");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.job.is_some() {
                    if ui.button("Cancel").clicked() {
                        self.cancel();
                    }
                } else if ui
                    .button("Check account")
                    .on_hover_text("Check the Claude Code login and tier, not live quota.")
                    .clicked()
                {
                    self.start(ui.ctx());
                }
            });
        });
        let Some((at, result)) = &self.result else {
            if self.job.is_some() {
                Feedback::Loading.show(ui, "Checking sign-in and plan tier…");
            } else {
                ui.weak("Check sign-in and plan tier");
            }
            return;
        };
        let report = match result {
            Ok(report) => report,
            Err(note) => {
                Feedback::Error.show(ui, note);
                return;
            }
        };
        let Some(age) = now.checked_sub(*at).filter(|a| *a < 900) else {
            Feedback::Unavailable.show(ui, "Check expired. Select Check account to refresh.");
            return;
        };
        ui.ctx()
            .request_repaint_after(Duration::from_secs(60 - age % 60));
        let when = if age < 60 {
            "just now".to_owned()
        } else {
            format!("{}m ago", age / 60)
        };
        ui.label(format!("Signed in · {} · {when}", report));
    }
}

impl Molt {
    pub(super) fn plan_limits(&mut self, ui: &mut Ui) {
        let now = crate::now();
        self.overlay.plans.show(ui, now);
        let mut limits: BTreeMap<&str, &Limit> = BTreeMap::new();
        for info in self
            .chats
            .values()
            .filter(|c| c.session.model.provider == Provider::Claude)
            .flat_map(|c| &c.session.limits)
        {
            let key = info.rate_limit_type.as_deref().unwrap_or("Plan");
            if limits
                .get(key)
                .is_none_or(|last| last.observed_at <= info.observed_at)
            {
                limits.insert(key, info);
            }
        }
        if limits.is_empty() {
            ui.small("No Claude reports yet. Use /usage in Claude Code for live limits.");
        } else {
            ui.small(
                "Saved Claude reports · May include other accounts. Check /usage for live limits.",
            );
            for info in limits.values() {
                window(ui, info, now);
            }
        }
        ui.small("Snapshots only. Percentages expire at reset or after 15 minutes.");
        ui.separator();
        ui.hyperlink_to(
            "ChatGPT plan · Manage usage",
            "https://chatgpt.com/settings/usage",
        );
    }
}

fn window(ui: &mut Ui, info: &Limit, now: u64) {
    let label = match info.rate_limit_type.as_deref() {
        Some("five_hour") => "5-hour".to_owned(),
        Some("seven_day") => "Weekly".to_owned(),
        name => name.unwrap_or("Plan").replace('_', " "),
    };
    let status = if info.status.is_empty() {
        String::new()
    } else {
        format!(" · {}", info.status)
    };
    let ratio = info.recent_utilization(now);
    let mut note = if status.is_empty() && ratio.is_some() {
        label
    } else {
        format!("{label}{status} · {}", info.age_label(now))
    };
    if let Some(reset) = info.resets_at.filter(|r| *r > now) {
        let mins = (reset - now).div_ceil(60);
        note.push_str(&if mins >= 1440 {
            format!(" · Resets in {}d {}h", mins / 1440, (mins / 60) % 24)
        } else {
            format!(" · Resets in {}h {}m", mins / 60, mins % 60)
        });
    }
    ui.label(note);
    if let Some(value) = ratio {
        let fill = if value >= 0.9 {
            ui.visuals().error_fg_color
        } else if value >= 0.75 {
            ui.visuals().warn_fg_color
        } else {
            ui.visuals().selection.bg_fill
        };
        ui.add(
            ProgressBar::new(value as f32)
                .fill(fill)
                .text(format!("{:.0}% used", value * 100.)),
        );
    }
    if info.observed_at > 0 && info.observed_at <= now && info.resets_at.is_none_or(|r| r > now) {
        let age = now - info.observed_at;
        let unit = if age < 3600 { 60 } else { 3600 };
        let mut next = unit - age % unit;
        if let Some(reset) = info.resets_at {
            next = next.min(1 + (reset - now - 1) % 60);
        }
        ui.ctx().request_repaint_after(Duration::from_secs(next));
    }
}
