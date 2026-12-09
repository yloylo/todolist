//! A model that is loaded only while it is needed.
//!
//! - Nothing is loaded at start. Memory use is zero while the app idles.
//! - The first message loads the model (a memory-mapped GGUF file loads fast).
//! - A small watcher thread runs only while the model is loaded. When the model
//!   has not been used for `idle_after`, the watcher frees it and exits.
//! - So when you are not texting, no model, no thread and no timer exist.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::LlmError;

/// A loaded model that can complete a prompt.
pub trait Engine: Send {
    fn complete(&mut self, prompt: &str, max_tokens: usize) -> Result<String, LlmError>;
}

/// Knows how to load an [`Engine`] (for example from a GGUF file on disk).
pub trait EngineLoader: Send + Sync + 'static {
    type Engine: Engine + 'static;
    fn load(&self) -> Result<Self::Engine, LlmError>;
}

struct Slot<E> {
    engine: Option<E>,
    last_used: Instant,
    watcher_running: bool,
}

/// Loads on first use, unloads after `idle_after` without use.
pub struct LazyModel<L: EngineLoader> {
    loader: L,
    idle_after: Duration,
    slot: Arc<Mutex<Slot<L::Engine>>>,
}

impl<L: EngineLoader> LazyModel<L> {
    pub fn new(loader: L, idle_after: Duration) -> Self {
        LazyModel {
            loader,
            idle_after,
            slot: Arc::new(Mutex::new(Slot { engine: None, last_used: Instant::now(), watcher_running: false })),
        }
    }

    /// True while the model is in memory.
    pub fn is_loaded(&self) -> bool {
        self.slot.lock().unwrap().engine.is_some()
    }

    /// Frees the model now (for example when the OS warns about low memory).
    pub fn unload(&self) {
        self.slot.lock().unwrap().engine = None;
    }

    /// Runs `f` with a loaded engine, loading it first if needed.
    pub fn with_engine<T>(&self, f: impl FnOnce(&mut L::Engine) -> Result<T, LlmError>) -> Result<T, LlmError> {
        let mut slot = self.slot.lock().unwrap();
        if slot.engine.is_none() {
            tracing::debug!("loading model");
            slot.engine = Some(self.loader.load()?);
        }
        slot.last_used = Instant::now();
        let result = f(slot.engine.as_mut().expect("engine loaded above"));
        slot.last_used = Instant::now();
        if !slot.watcher_running {
            slot.watcher_running = true;
            self.spawn_watcher();
        }
        result
    }

    fn spawn_watcher(&self) {
        let slot = Arc::clone(&self.slot);
        let idle = self.idle_after;
        let tick = (idle / 4).max(Duration::from_millis(5));
        thread::Builder::new()
            .name("todo-llm-idle".into())
            .spawn(move || loop {
                thread::sleep(tick);
                let mut s = slot.lock().unwrap();
                if s.engine.is_none() || s.last_used.elapsed() >= idle {
                    if s.engine.take().is_some() {
                        tracing::debug!("model idle, unloaded");
                    }
                    s.watcher_running = false;
                    return;
                }
            })
            .expect("spawn idle watcher");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Echo;
    impl Engine for Echo {
        fn complete(&mut self, prompt: &str, _max: usize) -> Result<String, LlmError> {
            Ok(prompt.to_uppercase())
        }
    }
    struct CountingLoader(Arc<AtomicUsize>);
    impl EngineLoader for CountingLoader {
        type Engine = Echo;
        fn load(&self) -> Result<Echo, LlmError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Echo)
        }
    }

    #[test]
    fn loads_on_demand_and_unloads_when_idle() {
        let loads = Arc::new(AtomicUsize::new(0));
        let m = LazyModel::new(CountingLoader(loads.clone()), Duration::from_millis(60));
        assert!(!m.is_loaded(), "nothing loaded at start");

        assert_eq!(m.with_engine(|e| e.complete("hi", 4)).unwrap(), "HI");
        assert_eq!(m.with_engine(|e| e.complete("yo", 4)).unwrap(), "YO");
        assert_eq!(loads.load(Ordering::SeqCst), 1, "second call reuses the model");
        assert!(m.is_loaded());

        thread::sleep(Duration::from_millis(200));
        assert!(!m.is_loaded(), "freed after idle time");

        m.with_engine(|e| e.complete("again", 4)).unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 2, "loads again when needed");
    }
}
