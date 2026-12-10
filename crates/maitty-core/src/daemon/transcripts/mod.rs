//! The little the daemon reads from the files agents write about their own sessions.

pub(super) mod helper;
mod lines;
pub(super) mod saved;
pub(crate) mod titles;

use std::path::PathBuf;

/// `text` with token- and key-shaped strings masked, for text that leaves the daemon (a
/// permission prompt's subject, a failure's reason).
pub(super) fn mask_secrets(text: &str) -> String {
    maitty_provider::redact::redact_text(text).into_owned()
}

pub(super) fn user_home() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf())
}
