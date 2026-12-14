//! The Pull requests view in the side panel: the open pull requests of the project you're in,
//! as the project's own machine reads them with its GitHub command line (`Query::PullRequests`),
//! searched as you type, and one read in full (`pull_reader.rs`). Nothing is changed on GitHub
//! from here; Changes still opens and merges the branch's own pull request. Everything shown
//! is what people on GitHub wrote, drawn as plain text with control characters taken out.

use super::pull_reader::PullReader;
use super::*;
use crate::client::changes_more::next_tag;
use crate::client::{Btn, View};
use crate::protocol::{ClientMsg, GitHubAnswer, PrChecksState, PrReview, ProjectPr, ProjectPulls, Query};

/// Rows above the list: the search line and the count.
const HEAD_ROWS: u16 = 2;
/// Each pull request takes its title line and a line saying where it stands.
const ROW_LINES: u16 = 2;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PullsSheet {
    /// The machine whose `gh` is asked: the pane's.
    pub machine: MachineId,
    /// The project's folder on that machine.
    pub folder: String,
    /// That machine as a sentence names it: "this computer", or its name.
    pub place: String,
    /// The question in flight, or the last one asked.
    pub tag: u64,
    /// What the machine last said; None before its first answer.
    pub list: Option<GitHubAnswer<ProjectPulls>>,
    /// A refresh is out; the list shown is the one before it.
    pub asking: bool,
    pub search: String,
    /// Keys type into the search.
    pub searching: bool,
    /// The chosen row of `shown()`.
    pub sel: usize,
    scroll: usize,
    /// The pull request being read, over the list.
    pub reader: Option<PullReader>,
}

impl PullsSheet {
    fn new(machine: MachineId, folder: String, place: String) -> PullsSheet {
        PullsSheet {
            machine,
            folder,
            place,
            tag: 0,
            list: None,
            asking: false,
            search: String::new(),
            searching: false,
            sel: 0,
            scroll: 0,
            reader: None,
        }
    }

    fn items(&self) -> &[ProjectPr] {
        match &self.list {
            Some(GitHubAnswer::Listed(ProjectPulls::Open(list))) => &list.items,
            _ => &[],
        }
    }

    /// The rows drawn: what needs you first, each group in GitHub's order (the newest first),
    /// narrowed to those whose number, title, author or branch hold every word searched for.
    pub fn shown(&self) -> Vec<&ProjectPr> {
        let words: Vec<String> = self.search.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let matches = |pr: &&ProjectPr| {
            let text = format!("#{} {} {} {}", pr.number, pr.title, pr.author, pr.branch).to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        };
        let items = self.items();
        items
            .iter()
            .filter(|pr| pr.needs_you)
            .chain(items.iter().filter(|pr| !pr.needs_you))
            .filter(matches)
            .collect()
    }

    fn chosen(&self) -> Option<&ProjectPr> {
        self.shown().get(self.sel).copied()
    }
}

/// Text from GitHub made safe for a cell grid: one line, no control or hidden characters.
pub(super) fn plain(text: &str) -> String {
    crate::hidden::sanitize(text, false)
}

/// Where a pull request's checks stand, in words, and the colour of the mark beside them.
pub(super) fn checks_words(state: PrChecksState, t: &Theme) -> (&'static str, &'static str, Color) {
    match state {
        PrChecksState::Failed => ("×", "Checks failed", t.err),
        PrChecksState::Running => ("●", "Checks running", t.working),
        PrChecksState::Passed => ("✓", "Checks passed", t.done),
        PrChecksState::None => ("–", "No checks", t.muted),
    }
}

/// What else holds a pull request up or lets it through, after its checks.
pub(super) fn review_words(review: PrReview) -> Option<&'static str> {
    match review {
        PrReview::Approved => Some("Approved"),
        PrReview::ChangesRequested => Some("Changes requested"),
        PrReview::Required => Some("Waiting for review"),
        PrReview::None => None,
    }
}

/// A row's second line: who, from which branch, and where it stands.
fn standing(pr: &ProjectPr) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push(if pr.mine { "You".into() } else { plain(&pr.author) });
    if pr.draft {
        parts.push("draft".into());
    }
    parts.push(plain(&pr.branch));
    if pr.review_requested {
        parts.push("Your review requested".into());
    } else if pr.conflicting {
        parts.push("Has conflicts".into());
    } else if let Some(review) = review_words(pr.review) {
        parts.push(review.into());
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" · ")
}

impl App {
    /// Leader Ctrl+P: the project's open pull requests, or the panel closed again when they show.
    pub(in crate::client) fn toggle_pulls_sheet(&mut self) {
        if matches!(self.view, Some(View::Pulls(_))) {
            // Set aside by a click into a pane: the key hands it the keys back rather than closing it.
            if !self.view_has_keys() {
                self.view_set_aside = None;
                return;
            }
            self.view = None;
            return;
        }
        let machine = self.selected_term().map_or_else(|| self.target_machine(), |t| t.machine);
        let ask = ClientMsg::Query(Query::PullRequests { folder: String::new(), fresh: false, tag: 0 });
        // An older daemon passes over a request it cannot read and never answers.
        if machine == MachineId::LOCAL && ask.introduced_in() > self.local_protocol {
            return self.notify("Restart the service to list pull requests here: it is older than this window.".into(), true);
        }
        let folder = self.screen_target_dir().display().to_string();
        let place = if machine == MachineId::LOCAL { "this computer".to_string() } else { self.machine_name(machine).to_string() };
        self.screen.cursor = None;
        self.mode = Mode::Normal;
        self.show_view(View::Pulls(Box::new(PullsSheet::new(machine, folder, place))));
        self.ask_pulls(false);
    }

    /// Ask the project's machine for its open pull requests; `fresh` goes past the list it keeps
    /// for a minute.
    fn ask_pulls(&mut self, fresh: bool) {
        let Some(View::Pulls(v)) = &mut self.view else { return };
        v.tag = next_tag();
        v.asking = true;
        let (machine, folder, tag) = (v.machine, v.folder.clone(), v.tag);
        self.send(machine, ClientMsg::Query(Query::PullRequests { folder, fresh, tag }));
    }

    pub(in crate::client) fn pulls_arrived(&mut self, machine: MachineId, tag: u64, answer: GitHubAnswer<ProjectPulls>) {
        if let Some(View::Pulls(v)) = &mut self.view
            && v.machine == machine
            && v.tag == tag
        {
            v.list = Some(answer);
            v.asking = false;
            v.sel = v.sel.min(v.shown().len().saturating_sub(1));
        }
    }

    /// Keys in the Pull requests view; returns false when it closes.
    pub(in crate::client) fn on_pulls_key(&mut self, v: &mut PullsSheet, k: &KeyEvent) -> bool {
        if v.reader.is_some() {
            self.on_pull_reader_key(v, k);
            return true;
        }
        if v.searching {
            on_search_key(v, k);
            return true;
        }
        match k.code {
            KeyCode::Esc => return false,
            KeyCode::Char('/') => v.searching = true,
            KeyCode::Char('j') => v.sel = (v.sel + 1).min(v.shown().len().saturating_sub(1)),
            KeyCode::Char('k') => v.sel = v.sel.saturating_sub(1),
            KeyCode::Enter | KeyCode::Right => self.read_pull(v),
            KeyCode::Char('r') => {
                // The view is out of `self.view` while its keys run: ask for it once it is back.
                v.asking = true;
                v.tag = next_tag();
                self.send(v.machine, ClientMsg::Query(Query::PullRequests { folder: v.folder.clone(), fresh: true, tag: v.tag }));
            }
            KeyCode::Char('o') => {
                if let Some(url) = v.chosen().map(|pr| pr.url.clone()) {
                    self.open_pull_link(url);
                }
            }
            KeyCode::Char('y') => {
                if let Some(url) = v.chosen().map(|pr| pr.url.clone()) {
                    self.copy_pull_link(&url);
                }
            }
            _ => {
                let n = v.shown().len();
                Self::list_move(&mut v.sel, n, k);
            }
        }
        true
    }

    /// The pull request's page in the browser, only when it is a GitHub pull request's address.
    pub(super) fn open_pull_link(&mut self, url: String) {
        if maitty_shared::github::is_pull_request_address(&url) {
            self.open_link(url);
        } else {
            self.notify("That pull request has no GitHub address to open.".into(), true);
        }
    }

    pub(super) fn copy_pull_link(&mut self, url: &str) {
        if !maitty_shared::github::is_pull_request_address(url) {
            return self.notify("That pull request has no GitHub address to copy.".into(), true);
        }
        crate::client::copy::to_clipboard(url);
        self.notify(format!("copied {url}"), false);
    }
}

/// Keys while the search has them: type, Backspace, Enter keeps the words, Esc clears them.
fn on_search_key(v: &mut PullsSheet, k: &KeyEvent) {
    let plain_key = !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    match k.code {
        KeyCode::Esc => {
            v.search.clear();
            v.searching = false;
        }
        KeyCode::Enter => v.searching = false,
        KeyCode::Backspace => {
            v.search.pop();
        }
        KeyCode::Char('u') if k.modifiers == KeyModifiers::CONTROL => v.search.clear(),
        KeyCode::Char(c) if plain_key && !c.is_control() => v.search.push(c),
        KeyCode::Down => v.sel += 1,
        KeyCode::Up => v.sel = v.sel.saturating_sub(1),
        _ => {}
    }
    v.sel = v.sel.min(v.shown().len().saturating_sub(1));
}

/// The Pull requests view inside the side panel; `bg` is the panel's ground.
pub(in crate::client) fn draw_pulls(app: &mut App, buf: &mut Buffer, body: Rect, bg: Color, t: &Theme, v: &mut PullsSheet) {
    if let Some(reader) = v.reader.as_mut() {
        super::pull_reader::draw_pull_reader(app, buf, body, bg, t, reader);
        return;
    }
    let c = Style::default().bg(bg);
    let quiet = c.fg(t.muted).add_modifier(Modifier::ITALIC);
    let area = Rect { x: body.x + 1, width: body.width.saturating_sub(2), ..body };
    let (x, end) = (area.x + 1, area.right());
    let say = |buf: &mut Buffer, y: u16, text: String, st: Style| {
        if y < area.bottom() {
            put(buf, x, y, &[seg(text, st)], end);
        }
    };
    let Some(answer) = &v.list else {
        say(buf, area.y, "Reading the pull requests…".into(), quiet);
        return;
    };
    let list = match answer {
        GitHubAnswer::NotInstalled => {
            say(buf, area.y, format!("GitHub's command line (gh) is not on {}.", v.place), c.fg(t.text));
            say(buf, area.y + 1, "Install it and sign in with gh auth login, then press r.".into(), c.fg(t.muted));
            return;
        }
        GitHubAnswer::NotSignedIn => {
            say(buf, area.y, format!("Nobody is signed in to GitHub on {}.", v.place), c.fg(t.text));
            say(buf, area.y + 1, "Sign in there with gh auth login, then press r.".into(), c.fg(t.muted));
            return;
        }
        GitHubAnswer::Failed(why) => {
            say(buf, area.y, "Could not read the pull requests.".into(), c.fg(t.err));
            say(buf, area.y + 1, plain(why), c.fg(t.muted));
            say(buf, area.y + 2, "Press r to try again.".into(), c.fg(t.muted));
            return;
        }
        GitHubAnswer::Listed(ProjectPulls::NotOnGitHub) => {
            say(buf, area.y, "This project is not on GitHub.".into(), c.fg(t.text));
            say(buf, area.y + 1, "Its folder has no github.com remote, so it has no pull requests.".into(), c.fg(t.muted));
            return;
        }
        GitHubAnswer::Listed(ProjectPulls::Open(list)) => (list.items.len(), list.more),
    };
    let (count_all, more) = list;
    if count_all == 0 {
        say(buf, area.y, "No open pull requests.".into(), quiet);
        return;
    }
    draw_search(app, buf, Rect { height: 1, ..area }, bg, t, v);
    let shown = v.shown();
    let total = if more { format!("first {count_all} open") } else { format!("{count_all} open") };
    let count = match (v.asking, v.search.trim().is_empty()) {
        (true, _) => "reading again…".to_string(),
        (false, true) => total,
        (false, false) => format!("{} of {total}", shown.len()),
    };
    say(buf, area.y + 1, count, c.fg(t.muted));
    let foot = u16::from(more);
    let rows = Rect { y: area.y + HEAD_ROWS, height: area.height.saturating_sub(HEAD_ROWS + foot), ..area };
    if shown.is_empty() {
        say(buf, rows.y, "No pull requests match.".into(), quiet);
    } else {
        draw_rows(app, buf, rows, bg, t, v);
    }
    if more {
        say(buf, rows.bottom(), "The rest are on GitHub.".into(), c.fg(t.muted));
    }
}

/// The search line; a click on it starts typing.
fn draw_search(app: &mut App, buf: &mut Buffer, line: Rect, bg: Color, t: &Theme, v: &PullsSheet) {
    let c = Style::default().bg(bg);
    let segs = if v.searching {
        vec![seg("⌕ ", c.fg(t.accent)), seg(plain(&v.search), c.fg(t.strong)), seg("▏", c.fg(t.accent))]
    } else if v.search.is_empty() {
        vec![seg("⌕ ", c.fg(t.muted)), seg("/ to search", c.fg(t.muted).add_modifier(Modifier::ITALIC))]
    } else {
        vec![seg("⌕ ", c.fg(t.muted)), seg(plain(&v.search), c.fg(t.text))]
    };
    put(buf, line.x + 1, line.y, &segs, line.right());
    app.hits.push((line, Hit::Button(Btn::ViewKey('/'))));
}

fn draw_rows(app: &mut App, buf: &mut Buffer, rows: Rect, bg: Color, t: &Theme, v: &mut PullsSheet) {
    let fit = usize::from(rows.height / ROW_LINES).max(1);
    v.scroll = v.scroll.min(v.sel).max((v.sel + 1).saturating_sub(fit));
    let look = Look::of(&app.cfg.ui);
    let shown: Vec<ProjectPr> = v.shown().into_iter().cloned().collect();
    for (i, pr) in shown.iter().enumerate().skip(v.scroll).take(fit) {
        let y = rows.y + (i - v.scroll) as u16 * ROW_LINES;
        if y >= rows.bottom() {
            break;
        }
        let rr = Rect { y, height: ROW_LINES.min(rows.bottom().saturating_sub(y)), ..rows };
        let on = i == v.sel;
        let row_bg = if on {
            let sb = t.sel_on(bg);
            for dy in 0..rr.height {
                row_pill(look, buf, rr.x, rr.y + dy, rr.width, sb, bg);
            }
            put(buf, rr.x + 1, rr.y, &[seg("▎", Style::default().fg(t.accent).bg(sb).add_modifier(Modifier::BOLD))], rr.right());
            sb
        } else if hovered(app, rr) {
            fill(buf, rr, t.hov);
            t.hov
        } else {
            bg
        };
        app.hits.push((rr, Hit::Button(Btn::Row(i))));
        let st = Style::default().bg(row_bg);
        let title = if pr.title.is_empty() { format!("Pull request {}", pr.number) } else { plain(&pr.title) };
        let title_st = if on { st.fg(t.strong).add_modifier(Modifier::BOLD) } else { st.fg(t.text) };
        put(buf, rr.x + 2, rr.y, &[seg(format!("#{} ", pr.number), st.fg(t.muted)), seg(title, title_st)], rr.right().saturating_sub(1));
        let (mark, words, colour) = checks_words(pr.checks, t);
        // What needs you leads, so a narrow panel never cuts it off.
        let mut second = Vec::new();
        if pr.needs_you {
            second.push(seg("Needs you · ", st.fg(t.blocked).add_modifier(Modifier::BOLD)));
        }
        second.push(seg(format!("{mark} {words}"), st.fg(colour)));
        second.push(seg(format!(" · {}", standing(pr)), st.fg(t.muted)));
        put(buf, rr.x + 4, rr.y + 1, &second, rr.right().saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::PullRequestList;

    fn pr(number: u32, title: &str, needs_you: bool) -> ProjectPr {
        ProjectPr {
            number,
            url: format!("https://github.com/o/r/pull/{number}"),
            title: title.into(),
            author: "ana".into(),
            branch: format!("feat/{number}"),
            draft: false,
            checks: PrChecksState::Passed,
            review: PrReview::None,
            conflicting: false,
            mine: false,
            review_requested: false,
            needs_you,
            updated_at: String::new(),
        }
    }

    fn sheet(items: Vec<ProjectPr>) -> PullsSheet {
        let mut v = PullsSheet::new(MachineId::LOCAL, "/code/app".into(), "this computer".into());
        v.list = Some(GitHubAnswer::Listed(ProjectPulls::Open(PullRequestList { login: "me".into(), items, more: false })));
        v
    }

    #[test]
    fn what_needs_you_comes_first_and_the_search_needs_every_word() {
        let mut v = sheet(vec![pr(3, "Fix the login page", false), pr(2, "Add dark mode", true), pr(1, "Fix dark login", false)]);
        let numbers = |v: &PullsSheet| v.shown().iter().map(|p| p.number).collect::<Vec<_>>();
        assert_eq!(numbers(&v), [2, 3, 1]);
        v.search = "FIX login".into();
        assert_eq!(numbers(&v), [3, 1]);
        v.search = "#2".into();
        assert_eq!(numbers(&v), [2]);
        v.search = "feat/1".into();
        assert_eq!(numbers(&v), [1]);
    }

    #[test]
    fn typing_into_the_search_keeps_the_choice_on_a_row_that_is_there() {
        let mut v = sheet(vec![pr(3, "one", false), pr(2, "two", false), pr(1, "three", false)]);
        v.searching = true;
        v.sel = 2;
        for c in "two".chars() {
            on_search_key(&mut v, &KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert_eq!((v.sel, v.chosen().map(|p| p.number)), (0, Some(2)));
        on_search_key(&mut v, &KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(v.search.is_empty() && !v.searching, "Esc clears the words and stops typing");
    }

    #[test]
    fn a_row_says_who_and_where_it_stands_in_plain_text() {
        let mut p = pr(7, "x", false);
        p.author = "e\u{1b}[31mve".into();
        p.review = PrReview::ChangesRequested;
        p.draft = true;
        assert_eq!(standing(&p), "e[31mve · draft · feat/7 · Changes requested");
        p.mine = true;
        p.review_requested = true;
        assert_eq!(standing(&p), "You · draft · feat/7 · Your review requested");
    }
}
