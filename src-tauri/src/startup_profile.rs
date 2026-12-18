//! Opt-in function-level timers for startup diagnosis.
//!
//! Set `GLOGGER_STARTUP_PROFILE=1` before launching to emit `[PROFILE]` lines
//! into the existing timestamped stderr stream. Disabled by default: no clock
//! read, no extra log line, no change to startup behaviour.

use jiff::ZonedDateTime;
use std::sync::LazyLock;
use std::time::Instant;

static ENABLED: LazyLock<bool> = LazyLock::new(|| {
    matches!(
        std::env::var("GLOGGER_STARTUP_PROFILE").as_deref(),
        Ok("1" | "true" | "yes")
    )
});

macro_rules! startup_log {
    ($($arg:tt)*) => {
        eprintln!("[{}] {}", ZonedDateTime::now().strftime("%H:%M:%S%.3f"), format!($($arg)*));
    };
}

/// One span, logged on drop. `start()` is a single branch when disabled.
pub struct StartupTimer {
    label: &'static str,
    started: Option<Instant>,
}

impl StartupTimer {
    pub fn start(label: &'static str) -> Self {
        Self {
            label,
            started: if *ENABLED { Some(Instant::now()) } else { None },
        }
    }

    fn emit(&mut self) {
        if let Some(started) = self.started.take() {
            startup_log!(
                "[PROFILE] {} {:.1}ms",
                self.label,
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
    }
}

impl Drop for StartupTimer {
    fn drop(&mut self) {
        self.emit();
    }
}
