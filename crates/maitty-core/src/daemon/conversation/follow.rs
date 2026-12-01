//! A read-only conversation for an agent a user started in a pane (ADR 0003).
//!
//! The pane stays an ordinary pane. The daemon follows the transcript its own status hooks named
//! (Claude's `<session>.jsonl`, Codex's `rollout-…-<session>.jsonl`), turns it into the same
//! history entries a structured conversation has, and lists it as a `Native` conversation whose
//! `native_term` is the pane, so the desktop chat view can open it.
//!
//! History is display, not status: the conversation's status is the pane's, and nothing read here
//! can change it. Nothing is persisted; the provider's file is the record.

use super::follow_transcript::{Format, Note, Transcript};
use super::history::{Completeness, Content, Cursor, Entry, History, IncompleteReason, ItemState, MAX_READ_BYTES, SourceId, Update};
use crate::conversation::{ConversationId, Provider};
use crate::daemon::{Daemon, Ev};
use crate::protocol::{Status, Surface, TermId};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How often a followed file is looked at for new lines while its agent is at rest.
const FOLLOW_EVERY: Duration = Duration::from_secs(1);
/// How often while its agent works or asks something: a reply read once a second reaches an
/// open chat up to a second late and in large lumps, which reads as a lagging app. A read is a
/// seek past what was already read, so a quarter second (the daemon's tick) costs little.
const FOLLOW_EVERY_ACTIVE: Duration = Duration::from_millis(250);

/// How long a followed file rests between reads, from its pane's trusted status.
fn follow_gap(status: Status) -> Duration {
    match status {
        Status::Working | Status::Blocked => FOLLOW_EVERY_ACTIVE,
        Status::None | Status::Idle | Status::Done | Status::Unknown => FOLLOW_EVERY,
    }
}
/// The most one poll reads, unless one line is longer.
const MAX_CHUNK_BYTES: u64 = 4 * 1024 * 1024;
/// How much of the end of a long file is read the first time; the chat then says the start is
/// missing.
const MAX_FIRST_READ_BYTES: u64 = 16 * 1024 * 1024;
/// The same for a chat's own saved past, which is read once and whole. Less is read when so much
/// holds more than `MAX_ENTRIES`.
const MAX_SAVED_READ_BYTES: u64 = 64 * 1024 * 1024;
/// Where reading less ends: no file holds `MAX_ENTRIES` in this much.
const MIN_SAVED_READ_BYTES: u64 = 256 * 1024;
/// The name of the line a chat opens with when the start of its past is not shown. The desktop app
/// draws it as a note (`START_NOT_SHOWN_ITEM` in `projectItem.ts`).
const START_NOT_SHOWN_ITEM: &str = "startNotShown";
/// A line longer than this is dropped. As long as the agent may send live, so a picture's tool result shows in both.
const MAX_LINE_BYTES: usize = maitty_provider::MAX_OUTPUT_FRAME_BYTES;
/// A followed history stops growing here and says it is cut off.
const MAX_ENTRIES: usize = 20_000;
/// What a followed history keeps of the agent's thinking, in all. Reasoning does not count toward
/// `MAX_ENTRIES`, so a long session of thinking cannot push out the messages and tool steps; once this
/// is spent, further reasoning is not kept (the oldest stays).
const MAX_REASONING_BYTES: usize = 4 * 1024 * 1024;
/// Counted for each reasoning entry besides its text, so a run of tiny ones is bounded too.
const REASONING_ENTRY_OVERHEAD: usize = 256;
/// The longest text one reasoning entry keeps (as the projection cuts it).
const REASONING_ENTRY_MAX: usize = 64 * 1024;

/// One followed pane.
pub(in crate::daemon) struct Followed {
    pub id: ConversationId,
    pub generation: u64,
    pub term: TermId,
    pub provider: Provider,
    session: String,
    /// The transcript path the hook named, if it did (Codex's can be found by its session id).
    hint: Option<PathBuf>,
    history: History,
    /// Where reading resumes, and the parser that carries the file's turn and tool state. The
    /// parser is out with the background read while one is in flight.
    offset: Option<u64>,
    parser: Option<Transcript>,
    in_flight: bool,
    last_read: Option<Instant>,
    /// Why the file could not be read, in words that carry no file content.
    error: Option<String>,
    /// The mode and model the file last said.
    meta: crate::conversation::SessionMeta,
    /// The name Claude Code last gave the session (`/rename`), as read so far.
    title: Option<String>,
    /// The file was not there when following began: everything in it is new, names included.
    born_empty: bool,
}

impl Followed {
    fn new(
        id: ConversationId,
        generation: u64,
        term: TermId,
        transcript: Option<PathBuf>,
        session: &str,
        provider: Provider,
    ) -> Self {
        let mut history = History::new(id);
        // Complete once the first read succeeds; until then the chat shows what it has.
        history.completeness = Completeness::Loading;
        Self {
            id,
            generation,
            term,
            provider,
            session: session.to_owned(),
            hint: transcript,
            history,
            offset: None,
            parser: Some(Transcript::new(format_of(provider), session)),
            in_flight: false,
            last_read: None,
            error: None,
            meta: crate::conversation::SessionMeta::default(),
            title: None,
            born_empty: false,
        }
    }

    /// What differs when a read of this conversation would answer differently.
    pub fn changes(&self) -> (u64, u64, bool, &crate::conversation::SessionMeta) {
        (
            self.generation,
            self.history.revision,
            self.error.is_some(),
            &self.meta,
        )
    }

    pub fn error(&self) -> Option<String> {
        self.error.clone()
    }

    /// What a side answer resumes, from what the hook and the file said: the agent's session id,
    /// the transcript the hook named, and the model the file last named.
    pub fn side_parts(&self) -> (&str, Option<&std::path::Path>, Option<&str>) {
        (&self.session, self.hint.as_deref(), self.meta.model.as_deref())
    }

    fn reset(&mut self, generation: u64, session: &str, hint: Option<PathBuf>) {
        let mut history = History::new(self.id);
        history.completeness = Completeness::Loading;
        // A revision never goes back: a reader holding the old one must see it change.
        history.revision = self.history.revision.saturating_add(1);
        self.generation = generation;
        self.session = session.to_owned();
        self.hint = hint;
        self.history = history;
        self.offset = None;
        self.parser = Some(Transcript::new(format_of(self.provider), session));
        self.last_read = None;
        self.error = None;
        self.title = None;
        self.born_empty = false;
        // A read still in flight belongs to the old session; its result is dropped on arrival
        // because the session no longer matches.
    }
}

fn format_of(provider: Provider) -> Format {
    crate::daemon::providers::adapter(provider).transcript
}

fn provider_of(agent: Option<&str>) -> Option<Provider> {
    let agent = agent?.trim().to_ascii_lowercase();
    Provider::ALL.into_iter().find(|p| p.agent_name() == agent)
}

/// What a background read gives back.
pub(in crate::daemon) struct Chunk {
    notes: Vec<Note>,
    offset: u64,
    parser: Transcript,
    /// The file shrank or was replaced: what was read before is void.
    restarted: bool,
    /// Only the end of a long file was read.
    start_missing: bool,
}

/// The result of one background read of a followed file.
pub struct Done {
    term: TermId,
    id: ConversationId,
    generation: u64,
    session: String,
    result: Result<Chunk, ReadFailure>,
}

/// The result of reading a saved session's whole transcript for the chat opened on it.
pub struct Saved {
    pub(in crate::daemon) id: ConversationId,
    pub(in crate::daemon) generation: u64,
    /// Who asked for the start, and is answered once the history is kept.
    pub(in crate::daemon) client: crate::daemon::ClientId,
    pub(in crate::daemon) result: Result<History, String>,
}

#[derive(Debug)]
pub(in crate::daemon) enum ReadFailure {
    /// The file is not one this pane's session may be read from (path, name or place).
    Refused(&'static str),
    NotFound,
    Io,
}

impl ReadFailure {
    pub(in crate::daemon) fn words(&self) -> &'static str {
        match self {
            Self::Refused(why) => why,
            Self::NotFound => "The agent's transcript file was not found",
            Self::Io => "The agent's transcript file could not be read",
        }
    }
}

impl Daemon {
    /// Whether this id belongs to a followed pane. Such a conversation can be read, nothing else.
    pub(in crate::daemon) fn is_followed(&self, id: ConversationId) -> bool {
        self.followed.iter().any(|f| f.id == id)
    }

    /// Refuses a command a followed conversation cannot take, in words the person can act on.
    pub(in crate::daemon) fn refuse_if_followed(&self, id: ConversationId) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.is_followed(id),
            "This chat shows an agent running in a terminal pane and is read-only; use the terminal to talk to it"
        );
        Ok(())
    }

    /// The panes that should have a followed conversation, with what each is followed by.
    fn followable(&self) -> Vec<(TermId, Provider, String)> {
        self.terms
            .values()
            .filter(|t| {
                t.owner == Surface::Desktop
                    && t.remote.is_none()
                    && !t.popup
                    && !t.spare
                    && !t.asleep
                    && !t.process_exited
                    // Hook-verified (process chain or pane token), the same trust status has.
                    && t.hooked
                    && t.conversation_id.is_none()
            })
            .filter_map(|t| {
                let provider = provider_of(t.agent.as_deref())?;
                let session = t.session.clone().filter(|s| !s.trim().is_empty())?;
                // Where hooks name the file, the daemon would have to guess without it.
                (crate::daemon::providers::adapter(provider).find_transcript.is_some() || t.transcript.is_some())
                    .then_some((t.id, provider, session))
            })
            .collect()
    }

    /// Whether a pane already followed is still the same agent's: the pane is there, still the
    /// desktop app's and awake, and still runs the provider it was followed for. Starting to follow
    /// needs more (`followable`: a verified hook, a session and its file), but a lapse of those
    /// while the agent runs is not the agent leaving. Dropping on it made the chat vanish, the pane
    /// fall back to its terminal, and the chat come back under a new id a moment later.
    fn still_followed(&self, follower: &Followed) -> bool {
        self.terms.get(&follower.term).is_some_and(|t| {
            t.owner == Surface::Desktop
                && t.remote.is_none()
                && !t.popup
                && !t.spare
                && !t.asleep
                && !t.process_exited
                && t.conversation_id.is_none()
                && provider_of(t.agent.as_deref()) == Some(follower.provider)
        })
    }

    /// Adds, resets and removes followed conversations to match the panes, and starts a
    /// background read of each file that is due. Called on the daemon's tick.
    pub(in crate::daemon) fn follow_tick(&mut self) {
        let wanted = self.followable();
        let before = self.followed.len();
        let kept: Vec<ConversationId> = self
            .followed
            .iter()
            .filter(|f| self.still_followed(f))
            .map(|f| f.id)
            .collect();
        self.followed.retain(|f| {
            kept.contains(&f.id)
                || wanted
                    .iter()
                    .any(|(term, provider, _)| *term == f.term && *provider == f.provider)
        });
        let mut changed = self.followed.len() != before;
        for (term, provider, session) in wanted {
            let Some(transcript) = self.terms.get(&term).map(|pane| pane.transcript.clone()) else {
                continue;
            };
            match self.followed.iter().position(|f| f.term == term) {
                Some(index) => {
                    let follower = &mut self.followed[index];
                    if follower.session != session {
                        let generation = follower.generation.saturating_add(1);
                        follower.reset(generation, &session, transcript);
                        changed = true;
                    } else if follower.hint.is_none() {
                        follower.hint = transcript;
                    }
                }
                None => {
                    let Ok(id) = self.unused_conversation_id() else {
                        tracing::warn!("no conversation id left for a followed pane");
                        continue;
                    };
                    self.followed
                        .push(Followed::new(id, 1, term, transcript, &session, provider));
                    changed = true;
                }
            }
        }
        if changed {
            self.dirty = true;
        }
        self.follow_reads();
    }

    /// A number no conversation of this or any other daemon has had: the moment it is given, or
    /// one past the highest in use when the clock is behind that. The desktop app keeps drafts,
    /// permissions and model picks under it, so a number used twice would hand one chat another's.
    pub(in crate::daemon) fn unused_conversation_id(&mut self) -> anyhow::Result<ConversationId> {
        let used = self
            .conversations
            .iter()
            .map(|c| c.id.0)
            .chain(self.pending_starts.iter().map(|p| p.id.0))
            .chain(self.followed.iter().map(|f| f.id.0))
            .chain(std::iter::once(self.last_conversation_id))
            // One a build of November 2026 gave is too large for a client to write; it is not counted on from.
            .filter(|id| crate::protocol::chat_folder(ConversationId(*id)).is_some())
            .max()
            .unwrap_or(0);
        let next = used
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("Conversation identity exhausted"))?
            .max((self.conversation_clock)());
        self.last_conversation_id = next;
        Ok(ConversationId(next))
    }

    fn follow_reads(&mut self) {
        let terms = &self.terms;
        for follower in &mut self.followed {
            let gap = follow_gap(
                terms
                    .get(&follower.term)
                    .map_or(Status::None, |term| term.status),
            );
            if follower.in_flight || follower.last_read.is_some_and(|at| at.elapsed() < gap) {
                continue;
            }
            let Some(parser) = follower.parser.take() else {
                continue;
            };
            follower.in_flight = true;
            follower.last_read = Some(Instant::now());
            let (term, id, generation) = (follower.term, follower.id, follower.generation);
            let (session, hint, provider) = (
                follower.session.clone(),
                follower.hint.clone(),
                follower.provider,
            );
            let offset = follower.offset;
            let tx = self.tx.clone();
            #[cfg(test)]
            let home = self.followed_home.clone().or_else(user_home);
            #[cfg(not(test))]
            let home = user_home();
            tokio::task::spawn_blocking(move || {
                let result = match home {
                    Some(home) => {
                        let source = Source {
                            provider,
                            session: &session,
                            hint: hint.as_deref(),
                            roots: &[&home],
                            first_read: MAX_FIRST_READ_BYTES,
                        };
                        read_new(source, offset, parser)
                    }
                    None => Err(ReadFailure::Refused("The home folder is unknown")),
                };
                let done = Done {
                    term,
                    id,
                    generation,
                    session,
                    result,
                };
                // A closed daemon has no consumer for the read.
                let _ = tx.blocking_send(Ev::FollowRead(Box::new(done)));
            });
        }
    }

    /// Applies what a background read found.
    pub(in crate::daemon) fn follow_read_done(&mut self, done: Done) {
        let Some(follower) = self.followed.iter_mut().find(|f| {
            f.term == done.term
                && f.id == done.id
                && f.generation == done.generation
                && f.session == done.session
        }) else {
            return;
        };
        follower.in_flight = false;
        let mut renamed = None;
        match done.result {
            // Nothing has been read yet and there is no file: the agent has not been given its first
            // prompt, which is where it writes it. That is an empty chat, not a fault.
            Err(ReadFailure::NotFound) if follower.offset.is_none() => {
                follower.error = None;
                follower.born_empty = true;
                if follower.parser.is_none() {
                    follower.parser = Some(Transcript::new(
                        format_of(follower.provider),
                        &follower.session,
                    ));
                }
            }
            Err(failure) => {
                // The parser went with the failed read, so what was read cannot be continued:
                // start over, once, and say why.
                if follower.error.is_none() {
                    let mut history = History::new(follower.id);
                    history.revision = follower.history.revision.saturating_add(1);
                    history.completeness = Completeness::Incomplete(IncompleteReason::MissingPages);
                    follower.history = history;
                    follower.parser = Some(Transcript::new(
                        format_of(follower.provider),
                        &follower.session,
                    ));
                    follower.offset = None;
                }
                if follower.parser.is_none() {
                    follower.parser = Some(Transcript::new(
                        format_of(follower.provider),
                        &follower.session,
                    ));
                }
                follower.error = Some(failure.words().to_owned());
            }
            Ok(chunk) => {
                follower.error = None;
                if chunk.restarted {
                    let mut history = History::new(follower.id);
                    history.revision = follower.history.revision.saturating_add(1);
                    follower.history = history;
                }
                // A name given while the pane is followed renames it, `/rename` typed in the chat or the
                // terminal alike. The names already in the file when it is first read are history: a
                // name given in the window since must not be put back by a restart.
                let title = chunk.parser.custom_title().map(str::to_owned);
                let first_read = (follower.offset.is_none() && !follower.born_empty) || chunk.restarted;
                if !first_read && title.is_some() && title != follower.title {
                    renamed = title.clone().map(|title| (follower.term, title));
                }
                follower.title = title;
                follower.offset = Some(chunk.offset);
                follower.meta = chunk.parser.meta().clone();
                follower.parser = Some(chunk.parser);
                let session = follower.session.clone();
                apply_notes(follower.id, &session, &mut follower.history, chunk.notes, chunk.start_missing);
            }
        }
        if let Some((term, title)) = renamed
            && let Some(pane) = self.terms.get_mut(&term)
        {
            pane.label = title;
            self.dirty = true;
        }
    }

    /// Answers a read of a followed conversation from its own history.
    pub(in crate::daemon) fn followed_read(
        &self,
        client: crate::daemon::ClientId,
        id: ConversationId,
        cursor: Option<Cursor>,
        limit: usize,
    ) -> anyhow::Result<()> {
        let follower = self
            .followed
            .iter()
            .find(|f| f.id == id)
            .ok_or_else(|| anyhow::anyhow!("No such conversation"))?;
        // Only the app that owns the pane may read what its agent did (ADR 0004).
        anyhow::ensure!(
            self.shown_to(follower.term, self.surface_of(client)),
            "No such conversation"
        );
        let page = follower
            .history
            .read_generation(follower.generation, cursor.as_ref(), limit, MAX_READ_BYTES)
            .map_err(|e| anyhow::anyhow!("History read refused: {e:?}"))?;
        let status = self
            .terms
            .get(&follower.term)
            .map_or(Status::None, |t| t.status);
        self.send(
            client,
            crate::daemon::ServerMsg::Reply(crate::protocol::Reply::ConversationRead(
                crate::conversation::ReadResult {
                    conversation: id,
                    generation: follower.generation,
                    status,
                    receipt: None,
                    history: page,
                    error: follower.error(),
                    // A pane's agent asks for a sign-in in its own terminal.
                    signed_out: false,
                    checks: Vec::new(),
                    approvals: Vec::new(),
                    answered_approvals: Vec::new(),
                    cancelling: false,
                    queued: Vec::new(),
                    meta: (follower.meta != crate::conversation::SessionMeta::default()).then(|| follower.meta.clone()),
                },
            )),
        );
        Ok(())
    }
}

/// How many reasoning entries `history` holds and what they take of the reasoning budget.
fn reasoning_totals(history: &History) -> (usize, usize) {
    history
        .entries
        .iter()
        .filter_map(|entry| match &entry.content {
            Content::Reasoning { text } => Some(text.len() + REASONING_ENTRY_OVERHEAD),
            _ => None,
        })
        .fold((0, 0), |(count, bytes), cost| (count + 1, bytes + cost))
}

/// What a reasoning note will take of the reasoning budget, `None` for any other note. The text is
/// measured before masking and the cut, so the cost is never below what is kept.
fn reasoning_cost(note: &Note) -> Option<usize> {
    let item = note.params.get("item")?;
    if note.method != "item/completed" || item.get("type")?.as_str()? != "reasoning" {
        return None;
    }
    let text: usize = item
        .get("summary")?
        .as_array()?
        .iter()
        .filter_map(serde_json::Value::as_str)
        .map(str::len)
        .sum();
    Some(text.min(REASONING_ENTRY_MAX) + REASONING_ENTRY_OVERHEAD)
}

/// Puts notes into a followed history. History is capped, and a cap or a problem with a note is
/// said in its completeness, never hidden.
fn apply_notes(id: ConversationId, session: &str, history: &mut History, notes: Vec<Note>, start_missing: bool) {
    let (mut reasoning_entries, mut reasoning_bytes) = reasoning_totals(history);
    for note in notes {
        let cost = reasoning_cost(&note);
        if let Some(cost) = cost {
            // Past its own budget a thought is dropped; it never takes a message's place. A later,
            // smaller one may still fit.
            if reasoning_bytes + cost > MAX_REASONING_BYTES {
                continue;
            }
        } else if history.entries.len().saturating_sub(reasoning_entries) >= MAX_ENTRIES {
            let _ =
                history.set_completeness(Completeness::Incomplete(IncompleteReason::MissingPages));
            return;
        }
        let before = history.entries.len();
        match super::history_provider::notification(id, session, note.method, &note.params) {
            Ok(Some(update)) => {
                if history.apply(update).is_err() {
                    return;
                }
            }
            Ok(None) => {}
            Err(reason) => {
                let _ = history.set_completeness(Completeness::Incomplete(reason));
            }
        }
        if let Some(cost) = cost {
            if history.entries.len() > before {
                reasoning_entries += 1;
                reasoning_bytes += cost;
            } else {
                // Nothing was added: the note failed or replaced an entry in place, so read the
                // totals from the history rather than guess.
                (reasoning_entries, reasoning_bytes) = reasoning_totals(history);
            }
        }
    }
    if !matches!(history.completeness, Completeness::Incomplete(_)) {
        let complete = if start_missing {
            Completeness::Incomplete(IncompleteReason::MissingPages)
        } else {
            Completeness::Complete
        };
        let _ = history.set_completeness(complete);
    }
}

/// Reads the lines a followed file gained since `offset` (everything, or the end of a long file,
/// when `None`). Runs on a blocking thread.
/// The file to read: the hook's path when it is this session's, else (Codex only) the file found by
/// the session id. Claude's file is known only from its hook, so a wrong hint stays an error; Codex's
/// is findable, so a hint that is not this session's file, or not written yet, is no reason to give up.
fn resolve_path(
    provider: Provider,
    session: &str,
    hint: Option<&Path>,
    roots: &[&Path],
    find: impl FnOnce() -> Option<PathBuf>,
) -> Result<PathBuf, ReadFailure> {
    match hint.map(|path| checked_path_in(path, provider, session, roots)) {
        Some(Ok(path)) => Ok(path),
        // A file the hooks named is the only one that may be read; it is never looked for.
        Some(Err(failure)) if crate::daemon::providers::adapter(provider).find_transcript.is_none() => Err(failure),
        _ => checked_path_in(&find().ok_or(ReadFailure::NotFound)?, provider, session, roots),
    }
}

/// Where a transcript may be read from, and how much of a long one the first read takes.
#[derive(Clone, Copy)]
struct Source<'a> {
    provider: Provider,
    session: &'a str,
    hint: Option<&'a Path>,
    roots: &'a [&'a Path],
    first_read: u64,
}

fn read_new(source: Source<'_>, offset: Option<u64>, mut parser: Transcript) -> Result<Chunk, ReadFailure> {
    let Source { provider, session, hint, roots, first_read } = source;
    let path = resolve_path(provider, session, hint, roots, || find_by_session(provider, session))?;
    let mut file = std::fs::File::open(&path).map_err(|_| ReadFailure::Io)?;
    let len = file.metadata().map_err(|_| ReadFailure::Io)?.len();
    let mut restarted = false;
    let mut start_missing = false;
    let mut from = match offset {
        Some(offset) if offset <= len => offset,
        Some(_) => {
            restarted = true;
            parser = Transcript::new(format_of(provider), session);
            0
        }
        None => 0,
    };
    let mut skip_partial_line = false;
    if offset.is_none() || restarted {
        let tail_from = len.saturating_sub(first_read);
        if tail_from > 0 {
            from = tail_from;
            start_missing = true;
            skip_partial_line = true;
        }
    }
    file.seek(SeekFrom::Start(from))
        .map_err(|_| ReadFailure::Io)?;
    let mut buffer = Vec::new();
    // At least one whole line: a chunk that ends inside a long line would never get past it.
    loop {
        let read = file
            .by_ref()
            .take(MAX_CHUNK_BYTES)
            .read_to_end(&mut buffer)
            .map_err(|_| ReadFailure::Io)?;
        let ends_here = (read as u64) < MAX_CHUNK_BYTES || buffer.len() >= MAX_LINE_BYTES;
        if ends_here || buffer.contains(&b'\n') {
            break;
        }
    }
    let mut consumed = 0usize;
    if skip_partial_line {
        match buffer.iter().position(|b| *b == b'\n') {
            Some(newline) => consumed = newline + 1,
            // No complete line in the whole tail: nothing to show yet.
            None => {
                return Ok(Chunk {
                    notes: Vec::new(),
                    offset: from,
                    parser,
                    restarted,
                    start_missing,
                });
            }
        }
    }
    let base = from;
    let mut notes = Vec::new();
    let mut resume = consumed;
    while let Some(newline) = buffer[consumed..].iter().position(|b| *b == b'\n') {
        let end = consumed + newline;
        let line = &buffer[consumed..end];
        if line.len() <= MAX_LINE_BYTES {
            let text = String::from_utf8_lossy(line);
            notes.extend(parser.feed(base + consumed as u64, text.trim_end_matches('\r')));
        }
        consumed = end + 1;
        resume = consumed;
    }
    // A last line without its newline is still being written; a chunk that is one huge line
    // with no end is dropped, or it would stall the file for good.
    if resume == 0 && buffer.len() >= MAX_LINE_BYTES {
        resume = buffer.len();
    }
    Ok(Chunk {
        notes,
        offset: from + resume as u64,
        parser,
        restarted,
        start_missing,
    })
}

/// A saved session's history, read whole from the transcript its agent wrote: what a chat opened
/// on a session that began outside this app shows before its first message here. A file longer
/// than is kept shows only its end, below a line that says so: its agent goes on from the whole of
/// it either way. `roots` are the folders it may be in. Runs on a blocking thread.
pub(in crate::daemon) fn saved_history(
    id: ConversationId,
    provider: Provider,
    session: &str,
    path: &Path,
    roots: &[&Path],
) -> Result<History, ReadFailure> {
    let mut source = Source { provider, session, hint: Some(path), roots, first_read: MAX_SAVED_READ_BYTES };
    loop {
        let history = saved_end(id, source)?;
        // The limit on entries keeps the first ones, and it is the last ones a person goes on from.
        let too_many = history.completeness == Completeness::Incomplete(IncompleteReason::MissingPages);
        if !too_many || source.first_read <= MIN_SAVED_READ_BYTES {
            return Ok(history);
        }
        source.first_read /= 2;
    }
}

fn saved_end(id: ConversationId, source: Source<'_>) -> Result<History, ReadFailure> {
    let Source { provider, session, .. } = source;
    let mut history = History::new(id);
    let mut parser = Transcript::new(format_of(provider), session);
    let mut offset = None;
    loop {
        let chunk = read_new(source, offset, parser)?;
        let ended = offset == Some(chunk.offset);
        if chunk.start_missing {
            history.apply(start_not_shown(id)).map_err(|_| ReadFailure::Io)?;
        }
        apply_notes(id, session, &mut history, chunk.notes, false);
        offset = Some(chunk.offset);
        parser = chunk.parser;
        if ended {
            apply_notes(id, session, &mut history, parser.finish(), false);
            return Ok(history);
        }
    }
}

/// What stands in place of the start of a long chat's past.
fn start_not_shown(id: ConversationId) -> Update {
    Update::UpsertItem(Entry {
        source: SourceId { conversation: id, turn: START_NOT_SHOWN_ITEM.into(), item: START_NOT_SHOWN_ITEM.into() },
        content: Content::Tool {
            kind: START_NOT_SHOWN_ITEM.into(),
            label: String::new(),
            output: "The start of this chat is too long to show here. The agent still has all of it.".into(),
            input: None,
            exit_code: None,
            duration_ms: None,
        },
        state: ItemState::Completed,
        started_at_ms: None,
        completed_at_ms: None,
    })
}

/// The user's home folder, the only place a followed transcript may be read from.
pub(in crate::daemon) fn user_home() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf())
}

/// A session's transcript found by its id, for an agent whose hooks do not name the file.
fn find_by_session(provider: Provider, session: &str) -> Option<PathBuf> {
    crate::daemon::providers::adapter(provider)
        .find_transcript
        .and_then(|find| find(session))
}

/// The real path of `path` if it may be read as `session`'s transcript, else why not.
///
/// The path came from a hook report, so it is not trusted: it must be a regular `.jsonl` file
/// whose real path (symbolic links followed) is inside the user's home folder, and whose name
/// carries the session id the hook reported, so a pane cannot point the daemon at another file.
pub(super) fn checked_path(
    path: &Path,
    provider: Provider,
    session: &str,
    home: &Path,
) -> Result<PathBuf, ReadFailure> {
    checked_path_in(path, provider, session, &[home])
}

/// The same for a file that may be in any of `roots`: home, and for a chat's own transcript the
/// folder its agent was started to keep its files in.
fn checked_path_in(
    path: &Path,
    provider: Provider,
    session: &str,
    roots: &[&Path],
) -> Result<PathBuf, ReadFailure> {
    let real = std::fs::canonicalize(path).map_err(|_| ReadFailure::NotFound)?;
    let roots: Vec<PathBuf> = roots.iter().filter_map(|root| std::fs::canonicalize(root).ok()).collect();
    if roots.is_empty() {
        return Err(ReadFailure::Refused("The home folder is unknown"));
    }
    if !roots.iter().any(|root| real.starts_with(root)) {
        return Err(ReadFailure::Refused(
            "The transcript is outside the home folder",
        ));
    }
    if !real.is_file() {
        return Err(ReadFailure::Refused("The transcript is not a file"));
    }
    let name = real
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(ReadFailure::Refused("The transcript name is unreadable"))?;
    let stem = name
        .strip_suffix(".jsonl")
        .ok_or(ReadFailure::Refused("The transcript is not a .jsonl file"))?;
    let named_for_session =
        (crate::daemon::providers::adapter(provider).transcript_is_sessions)(stem, session);
    if !named_for_session {
        return Err(ReadFailure::Refused("The transcript is not this session's"));
    }
    Ok(real)
}

#[cfg(test)]
mod tests;
