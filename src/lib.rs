//! Molt's one-shell runtime. This library does not depend on the desktop UI.
pub mod agent;
pub mod files;
pub mod process;
pub mod provider;

use std::time::{SystemTime, UNIX_EPOCH};
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
