//! Host-owned maxima. Only the remaining meter and command range go to the model.
use super::{Model, Policy};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub max_calls: usize,
    pub max_usd: Option<f64>,
    pub command_timeout_max_s: u64,
    pub inference_idle_s: u64,
    pub inference_total_s: u64,
    pub max_input_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_calls: 32,
            max_usd: None,
            command_timeout_max_s: 86_400,
            inference_idle_s: 120,
            inference_total_s: 1800,
            max_input_bytes: 2_000_000,
        }
    }
}

impl Limits {
    pub const CALL_CEILING: usize = 1000;
    pub const AUTO_CALLS: usize = 200;

    pub fn for_turn(model: &Model, policy: Policy) -> Self {
        let mut limits = Self::default();
        if policy.runs_unattended() {
            limits.max_calls = Self::AUTO_CALLS;
        }
        // Approximate four bytes/token with a quarter of the window in reserve.
        // This bounds encoded bytes, not the provider's actual tokenizer.
        if let Some(tokens) = model.context_window() {
            limits.max_input_bytes = (tokens * 3) as usize;
        }
        limits
    }

    /// Compatibility settings for the original terminal example.
    pub fn legacy() -> Self {
        Self {
            command_timeout_max_s: 600,
            inference_idle_s: 300,
            inference_total_s: 300,
            ..Self::default()
        }
    }

    pub fn valid(self) -> bool {
        (1..=Self::CALL_CEILING).contains(&self.max_calls)
            && self.max_usd.is_none_or(|usd| usd.is_finite() && usd > 0.)
            && [
                self.command_timeout_max_s,
                self.inference_idle_s,
                self.inference_total_s,
            ]
            .into_iter()
            .all(|s| (1..=86_400).contains(&s))
            && (1..=16 * 1024 * 1024).contains(&self.max_input_bytes)
    }

    fn call_count(self) -> String {
        let unit = if self.max_calls == 1 { "call" } else { "calls" };
        format!("{} {unit}", self.max_calls)
    }

    pub fn confirmation(self) -> String {
        let price = match self.max_usd {
            Some(usd) => format!(
                "about ${usd} estimated. Checked after each call; actual charges can exceed this amount"
            ),
            None => "no dollar cap".into(),
        };
        format!(
            "This message and follow-ups only: up to {}, {price}.",
            self.call_count()
        )
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Budget {
    pub limits: Limits,
    pub calls: usize,
    spent: f64,
    unpriced: bool,
}

impl Budget {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }
    pub fn calls_left(self) -> usize {
        self.limits.max_calls.saturating_sub(self.calls)
    }
    pub fn usd_left(self) -> Option<f64> {
        self.limits.max_usd.map(|cap| (cap - self.spent).max(0.))
    }
    pub fn charge(&mut self, usd: Option<f64>) {
        if let Some(cost) = usd.filter(|v| v.is_finite() && *v >= 0.) {
            self.spent += cost;
        } else {
            self.unpriced = true;
        }
    }
    pub fn reached(self) -> Option<String> {
        if let Some(cap) = self.limits.max_usd {
            if self.unpriced {
                return Some(
                    "Cost unavailable. Stopped to respect the estimated dollar budget.".into(),
                );
            }
            // Do not dispatch another call for a rounding residue.
            if self.spent >= cap * (1. - f64::EPSILON * self.calls as f64) {
                return Some(format!(
                    "Estimated ${cap} budget reached. Send a new message to continue."
                ));
            }
        }
        (self.calls_left() == 0).then(|| {
            format!(
                "Step limit reached ({}). Send a new message to continue.",
                self.limits.call_count()
            )
        })
    }
}
