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

/// `error` with a code after it, and the same line in the log. One that has a code keeps it.
pub(super) fn coded(error: &str) -> String {
    if error.contains(CODE_START) {
        return error.to_owned();
    }
    let coded = format!("{error} {CODE_START}{:04X})", number());
    tracing::warn!("{}", masked(&coded));
    coded
}

/// Any number will do: it only has to be unlikely to come twice in one log. With no randomness to
/// be had, the clock is used.
fn number() -> u16 {
    let mut bytes = [0; 2];
    if getrandom::fill(&mut bytes).is_ok() {
        return u16::from_ne_bytes(bytes);
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.subsec_micros() as u16)
}

fn masked(text: &str) -> String {
    super::conversation::mask_secrets(text)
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
    use super::{REMEMBERED, REPEAT, Refusals, coded};
    use std::time::Instant;

    #[test]
    fn a_failure_gets_one_code_and_keeps_it() {
        let first = coded("Claude stopped");
        let code = first.strip_prefix("Claude stopped (E-").and_then(|rest| rest.strip_suffix(')')).unwrap();
        assert!(code.len() == 4 && code.chars().all(|c| c.is_ascii_hexdigit()), "{first}");
        assert_eq!(coded(&first), first);
    }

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
