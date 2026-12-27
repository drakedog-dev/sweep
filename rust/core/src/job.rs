//! A running piece of work: it reports how far it is and can be stopped.

use std::sync::atomic::{AtomicBool, Ordering};

type Listener = Box<dyn Fn(&str, u64, u64) + Send + Sync>;

/// Passed to everything that takes a while. The interface keeps one end to show progress and to cancel.
#[derive(Default)]
pub struct Job {
    cancelled: AtomicBool,
    listener: Option<Listener>,
}

impl Job {
    /// No listener: progress goes nowhere.
    pub fn silent() -> Self {
        Self::default()
    }

    /// `listener(stage, done, total)`; `total` is 0 while it is unknown.
    pub fn new(listener: impl Fn(&str, u64, u64) + Send + Sync + 'static) -> Self {
        Self { cancelled: AtomicBool::new(false), listener: Some(Box::new(listener)) }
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
        self.cancelled.load(Ordering::Relaxed)
    }
}
