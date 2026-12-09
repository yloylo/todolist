//! Optional on-device AI parser for To-Do Chat.
//!
//! [`LlmParser`] asks a small local model to turn a message into JSON, checks
//! the JSON, and falls back to the rule-based [`LiteParser`] when the model is
//! missing, slow or wrong. The model sits behind a [`LazyModel`], so it uses no
//! memory or battery while you are not sending messages.

mod lazy;
#[cfg(feature = "llama")]
pub mod llama;
mod prompt;

pub use lazy::{Engine, EngineLoader, LazyModel};
pub use prompt::{build_prompt, parse_model_json};

use chrono::NaiveDateTime;
use todo_core::{LiteParser, MessageParser, ParseOutput};

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("model file not found: {0}")]
    ModelMissing(String),
    #[error("model failed: {0}")]
    Inference(String),
    #[error("model output was not valid: {0}")]
    BadOutput(String),
}

/// Parses with the AI model, with the lite rules as a safety net.
pub struct LlmParser<L: EngineLoader> {
    model: LazyModel<L>,
    lite: LiteParser,
    max_tokens: usize,
}

impl<L: EngineLoader> LlmParser<L> {
    pub fn new(model: LazyModel<L>) -> Self {
        LlmParser { model, lite: LiteParser, max_tokens: 256 }
    }

    pub fn model(&self) -> &LazyModel<L> {
        &self.model
    }

    /// Like [`MessageParser::parse`], but tells you if the model was used.
    pub fn parse_detailed(&self, text: &str, now: NaiveDateTime) -> (ParseOutput, bool) {
        let prompt = build_prompt(text, now);
        let raw = self.model.with_engine(|e| e.complete(&prompt, self.max_tokens));
        match raw.and_then(|r| parse_model_json(&r, now)) {
            Ok(out) => (out, true),
            Err(e) => {
                tracing::warn!("AI parse failed, using lite rules: {e}");
                (self.lite.parse(text, now), false)
            }
        }
    }
}

impl<L: EngineLoader> MessageParser for LlmParser<L> {
    fn parse(&self, text: &str, now: NaiveDateTime) -> ParseOutput {
        self.parse_detailed(text, now).0
    }
}
