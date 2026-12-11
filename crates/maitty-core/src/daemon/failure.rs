//! What a failure leaves behind to be found by: a short code a person reads on screen and finds
//! again in the log, and a log line for every request that was refused.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How a code starts, so it is found in a text that already has one.
const CODE_START: &str = "(E-";
/// How long the same refusal is not logged again: a client that polls would fill the log with it.
const REPEAT: Duration = Duration::from_secs(60);
/// How many different refusals are remembered for that.
const REMEMBERED: usize = 32;



fn masked(text: &str) -> String {
    super::transcripts::mask_secrets(text)
}

/// The refusals logged lately.
#[derive(Default)]
pub(super) struct Refusals(RefCell<VecDeque<(String, Instant)>>);

impl Refusals {
    /// Logs a refusal a client is answered with, unless it was logged a moment ago or already
    /// carries the code it was logged under.
    pub(super) fn note(&self, error: &str) {
        if !error.contains(CODE_START) && self.is_news(error, Instant::now()) {
            tracing::warn!("a request was refused: {}", masked(error));
        }
    }

    fn is_news(&self, error: &str, now: Instant) -> bool {
        let mut lately = self.0.borrow_mut();
        lately.retain(|(_, at)| now.duration_since(*at) < REPEAT);
        if lately.iter().any(|(said, _)| said == error) {
            return false;
        }
        if lately.len() >= REMEMBERED {
            lately.pop_front();
        }
        lately.push_back((error.to_owned(), now));
        true
    }
}

/// The end of `file` as text: at most `limit` bytes, from the start of a line.
pub(super) fn log_end(file: &std::path::Path, limit: u64) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut log = std::fs::File::open(file)?;
    let start = log.metadata()?.len().saturating_sub(limit);
    log.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    log.take(limit).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let whole = if start == 0 { &text[..] } else { text.split_once('\n').map_or("", |(_, rest)| rest) };
    Ok(whole.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{REMEMBERED, REPEAT, Refusals};
    use std::time::Instant;


    #[test]
    fn the_same_refusal_is_news_once_a_minute_and_many_different_ones_stay_bounded() {
        let refusals = Refusals::default();
        let now = Instant::now();
        assert!(refusals.is_news("busy", now));
        assert!(!refusals.is_news("busy", now));
        assert!(refusals.is_news("busy", now + REPEAT));
        for n in 0..REMEMBERED * 2 {
            assert!(refusals.is_news(&format!("other {n}"), now + REPEAT));
        }
        assert!(refusals.0.borrow().len() <= REMEMBERED);
    }
}
