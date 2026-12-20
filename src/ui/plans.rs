//! Only provider-reported Claude windows. Never infer a remaining allowance.
use super::*;
use crate::provider::{Limit, Provider};
use std::{collections::BTreeMap, time::Duration};
impl Molt {
    pub(super) fn plan_limits(&mut self, ui: &mut Ui) {
        let now = crate::now();

        let mut limits: BTreeMap<&str, &Limit> = BTreeMap::new();
        for info in self
            .chats
            .values()
            .filter(|c| {
                matches!(
                    c.session.model.provider,
                    Provider::Claude | Provider::ClaudeCode
                )
            })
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
        if limits.is_empty() && self.session().model.provider == Provider::ClaudeCode {
            ui.strong("Claude Code plan");
            ui.small("Limits not reported. Check /usage in Claude Code.");
        } else if !limits.is_empty() {
            ui.strong("Claude Code plan");
            ui.small("Last reported · May include other accounts. Check /usage in Claude Code for live limits.");
            for info in limits.values() {
                window(ui, info, now);
            }
        }
        ui.strong("ChatGPT plan");
        ui.small("Plan usage and limits are managed by ChatGPT. API keys are billed separately.");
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
