//! Text-only models.dev snapshot, 2026-12-18. No model discovery or billing lookup.
use super::*;
use std::sync::OnceLock;

// Standard USD per million uncached input, cache read, cache write, output.
#[derive(Deserialize)]
struct Rates(f64, Option<f64>, Option<f64>, f64);
#[derive(Deserialize)]
pub struct Profile {
    protocol: Protocol,
    pub id: &'static str,
    pub context: u64,
    pub output: u64,
    pub efforts: Vec<&'static str>,
    rates: Rates,
    over: Option<(u64, Rates)>,
}
impl Protocol {
    pub fn profiles(self) -> impl Iterator<Item = &'static Profile> {
        static PROFILES: OnceLock<Vec<Profile>> = OnceLock::new();
        PROFILES
            .get_or_init(|| {
                serde_json::from_str(include_str!("models.json")).expect("bundled API catalog")
            })
            .iter()
            .filter(move |p| p.protocol == self)
    }
    pub fn direct(self, id: &str) -> Result<Model, String> {
        if !valid_id(id) {
            return Err("Enter a plain provider model ID, not a URL or API key.".into());
        }
        Ok(Model {
            provider: Provider::Direct(self),
            id: id.into(),
            effort: "auto".into(),
            ultracode: false,
        })
    }
}
impl Model {
    pub(crate) fn context_window(&self) -> Option<u64> {
        let protocol = match self.provider {
            Provider::Claude | Provider::ClaudeCode => Protocol::Anthropic,
            Provider::OpenAI => Protocol::OpenAI,
            _ => self.provider.protocol()?,
        };
        protocol
            .profiles()
            .find(|p| p.id == self.id)
            .map(|p| p.context)
    }
    pub fn profile(&self) -> Option<&'static Profile> {
        self.provider
            .protocol()?
            .profiles()
            .find(|p| p.id == self.id)
    }
    pub fn estimate(&self, u: &Usage) -> Option<f64> {
        self.profile()?.estimate(u)
    }
}
impl Profile {
    fn estimate(&self, u: &Usage) -> Option<f64> {
        let p = self;
        let rates = p
            .over
            .as_ref()
            .filter(|(limit, _)| u.context() > *limit)
            .map_or(&p.rates, |(_, r)| r);
        let cached = |n: u64, rate: Option<f64>| {
            if n == 0 {
                Some(0.)
            } else {
                rate.map(|price| price * n as f64)
            }
        };
        let usd = (u.input_tokens as f64 * rates.0
            + cached(u.cache_read_input_tokens, rates.1)?
            + cached(u.cache_creation_input_tokens, rates.2)?
            + u.output_tokens as f64 * rates.3)
            / 1e6;
        Some(usd)
    }
}
// Auto always delegates to the provider; custom IDs have no effort override.
pub(super) fn configure(data: &mut Value, p: Protocol, model: &Model) {
    let effort = model.effort.as_str();
    if effort == "auto" {
        return;
    }
    match p {
        Protocol::Anthropic if effort == "none" => data["thinking"] = json!({"type":"disabled"}),
        Protocol::Anthropic => {
            data["thinking"] = json!({"type":"adaptive"});
            data["output_config"] = json!({"effort":effort});
        }
        Protocol::OpenAI => data["reasoning"] = json!({"effort":effort}),
        Protocol::Gemini => {
            let cfg = if model.id.starts_with("gemini-2.5-") {
                let budget = match effort {
                    "none" => 0,
                    "low" => 1024,
                    "medium" => 4096,
                    _ => 8192,
                };
                json!({"thinkingBudget":budget})
            } else {
                json!({"thinkingLevel":effort.to_ascii_uppercase()})
            };
            data["generationConfig"]["thinkingConfig"] = cfg;
        }
    }
}

impl Profile {
    pub fn rates_label(&self) -> String {
        format!("${} in / ${} out per 1M (base)", self.rates.0, self.rates.3)
    }
}

impl Completion {
    /// Price CLI activity at standard API rates for comparison only. Never use
    /// this value to authorize a turn, infer quota or add to actual API costs.
    pub(crate) fn equivalent(&self, model: &Model) -> Option<f64> {
        let protocol = match model.provider {
            Provider::Claude | Provider::ClaudeCode => Protocol::Anthropic,
            Provider::OpenAI => Protocol::OpenAI,
            _ => return None,
        };
        let price = |id: &str, u: &Usage| protocol.profiles().find(|p| p.id == id)?.estimate(u);
        // Claude includes per-model totals for subagents. Use only the final
        // cumulative frame. If any component is unpriced skip the entire call.
        if protocol == Protocol::Anthropic
            && let Some(data) = &self.model_usage
        {
            let models = data.as_object()?;
            if !models.is_empty() {
                let mut total = 0.;
                let mut any_usage = false;
                for (id, entry) in models {
                    let optional = |key: &str| entry.get(key).map_or(Some(0), Value::as_u64);
                    let usage = Usage {
                        input_tokens: entry.get("inputTokens")?.as_u64()?,
                        output_tokens: entry.get("outputTokens")?.as_u64()?,
                        cache_read_input_tokens: optional("cacheReadInputTokens")?,
                        cache_creation_input_tokens: optional("cacheCreationInputTokens")?,
                        reasoning_tokens: None,
                    };
                    if usage.context() > 0 || usage.output_tokens > 0 {
                        total += price(id, &usage)?;
                        any_usage = true;
                    }
                }
                return any_usage.then_some(total);
            }
        }
        if model.ultracode || (self.usage.context() == 0 && self.usage.output_tokens == 0) {
            return None;
        }
        price(&model.id, &self.usage)
    }
}
