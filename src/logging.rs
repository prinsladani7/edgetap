use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::ensure_not_reparse_point;

const MAX_RECENT_EVENTS: usize = 64;
const MAX_LOG_FILE_BYTES: u64 = 1_048_576; // 1 MiB rotation cap

/// Lightweight local structured logger with an in-memory ring buffer for diagnostic export.
/// Does NOT log keystrokes, window titles, or persistent raw touch coordinates.
/// Never writes to disk when idle (only writes on lifecycle/state/error messages).
#[derive(Clone)]
pub struct LocalLogger {
    inner: Arc<Mutex<LoggerInner>>,
    file_enabled: Arc<AtomicBool>,
}

struct LoggerInner {
    log_path: Option<PathBuf>,
    recent: VecDeque<String>,
}

impl LocalLogger {
    pub fn new(log_dir: Option<&Path>) -> Self {
        let log_path = log_dir.and_then(|dir| {
            let logs_dir = dir.join("logs");
            if ensure_not_reparse_point(&logs_dir).is_err() {
                return None;
            }
            if fs::create_dir_all(&logs_dir).is_err() {
                return None;
            }
            let path = logs_dir.join("edgetap.log");
            if ensure_not_reparse_point(&path).is_err() {
                return None;
            }
            Some(path)
        });

        Self {
            inner: Arc::new(Mutex::new(LoggerInner {
                log_path,
                recent: VecDeque::with_capacity(MAX_RECENT_EVENTS),
            })),
            file_enabled: Arc::new(AtomicBool::new(true)),
        }
    }

    pub fn set_file_logging(&self, enabled: bool) {
        self.file_enabled.store(enabled, Ordering::Release);
    }

    pub fn is_file_logging_enabled(&self) -> bool {
        self.file_enabled.load(Ordering::Acquire)
    }

    pub fn noop() -> Self {
        Self::new(None)
    }

    pub fn info(&self, component: &str, msg: &str) {
        self.write("INFO", component, msg);
    }

    pub fn warn(&self, component: &str, msg: &str) {
        self.write("WARN", component, msg);
    }

    pub fn error(&self, component: &str, msg: &str) {
        self.write("ERROR", component, msg);
    }

    pub fn recent_entries(&self) -> Vec<String> {
        let guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.recent.iter().cloned().collect()
    }

    pub fn log_path(&self) -> Option<PathBuf> {
        let guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.log_path.clone()
    }

    fn write(&self, level: &str, component: &str, msg: &str) {
        let ts_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        // Strip CR/LF to prevent log-line forging.
        let sanitized: String = msg
            .chars()
            .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
            .collect();
        let line = format!("[{ts_ms}] [{level}] [{component}] {sanitized}");

        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };

        if guard.recent.len() >= MAX_RECENT_EVENTS {
            guard.recent.pop_front();
        }
        guard.recent.push_back(line.clone());

        if !self.file_enabled.load(Ordering::Acquire) {
            return;
        }
        let Some(path) = guard.log_path.clone() else {
            return;
        };

        if let Ok(meta) = fs::metadata(&path) {
            if meta.len() >= MAX_LOG_FILE_BYTES {
                let rotated = path.with_extension("log.1");
                if ensure_not_reparse_point(&rotated).is_ok() {
                    let _ = fs::rename(&path, &rotated);
                }
            }
        }

        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(file, "{line}");
        }
    }
}
