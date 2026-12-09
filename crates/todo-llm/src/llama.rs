//! On-device inference with llama.cpp (feature `llama`).
//!
//! The model file is a GGUF file. It is memory-mapped, so loading is quick and
//! the OS can drop its pages under memory pressure. Output is forced into our
//! JSON shape with a GBNF grammar, so even a tiny model returns valid JSON.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::OnceLock;

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;

use crate::{Engine, EngineLoader, LlmError};

/// GBNF grammar for the JSON the prompt asks for.
pub const TODO_GRAMMAR: &str = r#"
root  ::= "{" ws "\"tasks\"" ws ":" ws tasks ws "," ws "\"done\"" ws ":" ws strs ws "," ws "\"started\"" ws ":" ws strs ws "," ws "\"notes\"" ws ":" ws notes ws "}"
tasks ::= "[" ws ( task ( ws "," ws task ){0,9} )? ws "]"
task  ::= "{" ws "\"title\"" ws ":" ws str ws "," ws "\"priority\"" ws ":" ws prio ws "," ws "\"due_date\"" ws ":" ws ( date | "null" ) ws "," ws "\"due_time\"" ws ":" ws ( time | "null" ) ws "," ws "\"tags\"" ws ":" ws strs ws "}"
prio  ::= "\"low\"" | "\"medium\"" | "\"high\""
date  ::= "\"" [0-9] [0-9] [0-9] [0-9] "-" [0-9] [0-9] "-" [0-9] [0-9] "\""
time  ::= "\"" [0-9] [0-9] ":" [0-9] [0-9] "\""
strs  ::= "[" ws ( str ( ws "," ws str ){0,9} )? ws "]"
notes ::= "[" ws ( long ( ws "," ws long ){0,4} )? ws "]"
long  ::= "\"" ( [^"\\\x7F\x00-\x1F] | "\\" ["\\/bfnrt] ){0,500} "\""
str   ::= "\"" ( [^"\\\x7F\x00-\x1F] | "\\" ["\\/bfnrt] ){0,120} "\""
ws    ::= [ \t\n]{0,2}
"#;

fn backend() -> Result<&'static LlamaBackend, LlmError> {
    static BACKEND: OnceLock<LlamaBackend> = OnceLock::new();
    if let Some(b) = BACKEND.get() {
        return Ok(b);
    }
    let mut b = LlamaBackend::init().map_err(|e| LlmError::Inference(e.to_string()))?;
    b.void_logs();
    Ok(BACKEND.get_or_init(|| b))
}

/// Loads a GGUF model from disk.
#[derive(Debug, Clone)]
pub struct LlamaLoader {
    pub model_path: PathBuf,
    /// Context size in tokens. The prompt is about 400 tokens, so 1024 is plenty.
    pub n_ctx: u32,
    /// CPU threads. 2–4 keeps phones cool.
    pub n_threads: i32,
}

impl LlamaLoader {
    pub fn new(model_path: impl Into<PathBuf>) -> Self {
        let threads = std::thread::available_parallelism().map(|n| n.get().min(4)).unwrap_or(2) as i32;
        LlamaLoader { model_path: model_path.into(), n_ctx: 1024, n_threads: threads }
    }
}

pub struct LlamaEngine {
    model: LlamaModel,
    n_ctx: u32,
    n_threads: i32,
}

impl EngineLoader for LlamaLoader {
    type Engine = LlamaEngine;

    fn load(&self) -> Result<LlamaEngine, LlmError> {
        if !self.model_path.exists() {
            return Err(LlmError::ModelMissing(self.model_path.display().to_string()));
        }
        let params = LlamaModelParams::default();
        let model = LlamaModel::load_from_file(backend()?, &self.model_path, &params)
            .map_err(|e| LlmError::Inference(e.to_string()))?;
        Ok(LlamaEngine { model, n_ctx: self.n_ctx, n_threads: self.n_threads })
    }
}

impl Engine for LlamaEngine {
    fn complete(&mut self, prompt: &str, max_tokens: usize) -> Result<String, LlmError> {
        let err = |e: &dyn std::fmt::Display| LlmError::Inference(e.to_string());
        let backend = backend()?;
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(self.n_ctx))
            .with_n_batch(self.n_ctx)
            .with_n_threads(self.n_threads)
            .with_n_threads_batch(self.n_threads);
        let mut ctx = self.model.new_context(backend, params).map_err(|e| err(&e))?;
        let vocab = self.model.vocab();

        let tokens = vocab.tokenize(prompt.as_bytes(), true, false);
        if tokens.len() + max_tokens > self.n_ctx as usize {
            return Err(LlmError::Inference("prompt too long".into()));
        }
        let mut batch = LlamaBatch::new(self.n_ctx as usize, 1);
        let last = tokens.len() as i32 - 1;
        for (i, t) in tokens.iter().enumerate() {
            batch.add(*t, i as i32, &[0], i as i32 == last).map_err(|e| err(&e))?;
        }
        ctx.decode(&mut batch).map_err(|e| err(&e))?;

        let grammar = LlamaSampler::grammar(&self.model, TODO_GRAMMAR, "root").map_err(|e| err(&e))?;
        let mut sampler = LlamaSampler::chain_simple([grammar, LlamaSampler::greedy()]);

        let mut out: Vec<u8> = Vec::new();
        let mut pos = tokens.len() as i32;
        for _ in 0..max_tokens {
            let token = sampler.sample(&ctx, batch.n_tokens() - 1);
            if vocab.is_eog(token) {
                break;
            }
            out.extend(vocab.token_to_piece(token, false, None));
            // The grammar ends at the closing brace of the root object.
            if out.ends_with(b"}") && serde_json::from_slice::<serde_json::Value>(&out).is_ok() {
                break;
            }
            batch.clear();
            batch.add(token, pos, &[0], true).map_err(|e| err(&e))?;
            pos += 1;
            ctx.decode(&mut batch).map_err(|e| err(&e))?;
        }
        String::from_utf8(out).map_err(|e| err(&e))
    }
}
