use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub struct TaskControl {
    canceled: Arc<AtomicBool>,
}

impl TaskControl {
    pub fn new() -> Self {
        Self {
            canceled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel(&self) {
        self.canceled.store(true, Ordering::Relaxed);
    }

    pub fn is_canceled(&self) -> bool {
        self.canceled.load(Ordering::Relaxed)
    }

    pub fn flag(&self) -> &AtomicBool {
        &self.canceled
    }

    pub fn clone_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.canceled)
    }
}

#[derive(Debug, Clone)]
pub struct TaskProgress {
    pub percent: u8,
    pub message: String,
}

impl TaskProgress {
    pub fn new(percent: u8, message: impl Into<String>) -> Self {
        Self {
            percent: percent.min(100),
            message: message.into(),
        }
    }
}
