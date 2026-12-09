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
pub use prompt::{build_prompt, build_prompt_styled, parse_model_json};

use chrono::NaiveDateTime;
use todo_core::{apply_style, LiteParser, MessageParser, ParseOutput, Style};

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
        LlmParser { model, lite: LiteParser, max_tokens: 384 }
    }

    pub fn model(&self) -> &LazyModel<L> {
        &self.model
    }

    /// Like [`MessageParser::parse`], but tells you if the model was used.
    pub fn parse_detailed(&self, text: &str, now: NaiveDateTime) -> (ParseOutput, bool) {
        self.parse_detailed_styled(text, now, &Style::default())
    }

    /// Parses with the user's title style in the prompt. The rule-based style
    /// runs after it too, so emojis and tidy titles also work on the fallback.
    pub fn parse_detailed_styled(&self, text: &str, now: NaiveDateTime, style: &Style) -> (ParseOutput, bool) {
        let prompt = build_prompt_styled(text, now, style);
        let raw = self.model.with_engine(|e| e.complete(&prompt, self.max_tokens));
        let (mut out, used) = match raw.and_then(|r| parse_model_json(&r, now)) {
            Ok(out) => (out, true),
            Err(e) => {
                tracing::warn!("AI parse failed, using lite rules: {e}");
                (self.lite.parse(text, now), false)
            }
        };
        apply_style(&mut out, style);
        (out, used)
    }
}

impl<L: EngineLoader> MessageParser for LlmParser<L> {
    fn parse(&self, text: &str, now: NaiveDateTime) -> ParseOutput {
        self.parse_detailed(text, now).0
    }

    fn parse_styled(&self, text: &str, now: NaiveDateTime, style: &Style) -> ParseOutput {
        self.parse_detailed_styled(text, now, style).0
    }
}
