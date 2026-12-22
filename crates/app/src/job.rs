//! Slow work on its own thread, with progress and cancel.

use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::thread::{self, JoinHandle};

/// `Ok(false)` means the user cancelled and nothing was changed.
pub type Outcome = Result<bool, String>;

#[derive(Default)]
struct Shared {
    percent: AtomicU32,
    cancel: AtomicBool,
}

pub struct Job {
    pub label: &'static str,
    /// False when the work is one step that cannot be measured or stopped.
    pub shows_progress: bool,
    shared: Arc<Shared>,
    worker: Option<JoinHandle<Outcome>>,
}

pub struct Progress {
    shared: Arc<Shared>,
    ctx: egui::Context,
}

impl Progress {
    /// Reports a fraction from 0 to 1. False means the user asked to stop.
    pub fn report(&self, fraction: f32) -> bool {
        let percent = (fraction * 100.0) as u32;
        if self.shared.percent.swap(percent, Relaxed) != percent {
            self.ctx.request_repaint();
        }
        !self.shared.cancel.load(Relaxed)
    }
}

impl Job {
    pub fn start(
        label: &'static str,
        shows_progress: bool,
        ctx: &egui::Context,
        work: impl FnOnce(&Progress) -> Outcome + Send + 'static,
    ) -> Job {
        let shared = Arc::new(Shared::default());
        let progress = Progress { shared: shared.clone(), ctx: ctx.clone() };
        let worker = thread::spawn(move || {
            // Wakes the window however the work ends, even by a panic.
            struct Wake(egui::Context);
            impl Drop for Wake {
                fn drop(&mut self) {
                    self.0.request_repaint();
                }
            }
            let _wake = Wake(progress.ctx.clone());
            work(&progress)
        });
        Job { label, shows_progress, shared, worker: Some(worker) }
    }

    pub fn fraction(&self) -> f32 {
        self.shared.percent.load(Relaxed) as f32 / 100.0
    }

    pub fn cancel(&self) {
        self.shared.cancel.store(true, Relaxed);
    }

    pub fn is_stopping(&self) -> bool {
        self.shared.cancel.load(Relaxed)
    }

    /// The outcome, once the work has ended.
    pub fn finished(&mut self) -> Option<Outcome> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        let outcome = self.worker.take()?.join();
        Some(outcome.unwrap_or_else(|_| Err("Something went wrong inside the app. Nothing was changed.".into())))
    }
}

/// Closing the window stops the work cleanly before the program ends.
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
