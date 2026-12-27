//! A running piece of work: it reports how far it is and can be stopped.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

type Listener = Box<dyn Fn(&str, u64, u64) + Send + Sync>;

/// Passed to everything that takes a while. The interface keeps one end to show progress and to cancel.
#[derive(Default)]
pub struct Job {
    cancelled: AtomicBool,
    /// The larger piece of work this one belongs to: cancelling that one stops this one too.
    whole: Option<Arc<Job>>,
    listener: Option<Listener>,
}

impl Job {
    /// No listener: progress goes nowhere.
    pub fn silent() -> Self {
        Self::default()
    }

    /// `listener(stage, done, total)`; `total` is 0 while it is unknown.
    pub fn new(listener: impl Fn(&str, u64, u64) + Send + Sync + 'static) -> Self {
        Self { listener: Some(Box::new(listener)), ..Self::default() }
    }

    /// One step of `whole` with a listener of its own.
    pub fn linked(whole: &Arc<Self>, listener: impl Fn(&str, u64, u64) + Send + Sync + 'static) -> Self {
        Self { whole: Some(Arc::clone(whole)), ..Self::new(listener) }
    }

    pub fn step(&self, stage: &str, done: u64, total: u64) {
        if let Some(f) = &self.listener {
            f(stage, done, total);
        }
    }

    /// Ask the work to stop at the next safe point.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed) || self.whole.as_ref().is_some_and(|w| w.cancelled())
    }
}
