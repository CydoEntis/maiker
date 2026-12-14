//! One pull request read in full inside the Pull requests view (`Query::PullRequest`): where it
//! stands, its checks, its description, its comments and reviews, then each changed file's diff.
//! It is one page that scrolls; `f` goes to the files. The description and the comments are
//! drawn with the Files preview's markdown, the diffs as Changes draws them. The answer is
//! cleaned again on arrival (`PullDetail::cleaned`), whichever machine sent it.

use super::pulls_sheet::{PullsSheet, checks_words, plain, review_words};
use super::*;
use crate::client::View;
use crate::client::changes_more::next_tag;
use crate::protocol::{ClientMsg, GitHubAnswer, Query};
use maitty_shared::pull_detail::{PullAnswer, PullDetail, PullPatch, PullRemark, PullRemarkKind, PullState};
use unicode_segmentation::UnicodeSegmentation;

/// Lines a page key moves when no page has been drawn yet.
const PAGE_LINES: usize = 10;
/// The columns a section's lines sit in from the panel's edge.
const INDENT: u16 = 2;

/// One line of the page: its pieces, and a colour behind the whole line (a diff's).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
    pub segs: Vec<Seg>,
    pub tint: Option<Color>,
}

impl Row {
    fn of(segs: Vec<Seg>) -> Row {
        Row { segs, tint: None }
    }
}

/// The page as laid out for one width and theme, kept until either changes.
#[derive(Debug, Clone, PartialEq)]
struct Laid {
    width: u16,
    theme: String,
    rows: Vec<Row>,
    /// Where the changed files start.
    files_at: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PullReader {
    pub number: u32,
    /// The title the list gave, shown while the rest is on its way.
    title: String,
    /// Its address from the list, for `o` and `y` before the answer comes.
    url: String,
    pub tag: u64,
    /// None until the machine answers.
    pub answer: Option<GitHubAnswer<PullAnswer>>,
    pub scroll: usize,
    /// The lines the last frame showed, for the page keys.
    page: usize,
    laid: Option<Laid>,
}

impl PullReader {
    fn detail(&self) -> Option<&PullDetail> {
        match &self.answer {
            Some(GitHubAnswer::Listed(PullAnswer::Read(d))) => Some(d),
            _ => None,
        }
    }
}

/// An answer as it is kept: a read pull request bounded and cleaned here too, since another
/// machine's daemon sent it; one whose address is not a GitHub pull request's is refused.
fn cleaned(answer: GitHubAnswer<PullAnswer>) -> GitHubAnswer<PullAnswer> {
    match answer {
        GitHubAnswer::Listed(PullAnswer::Read(d)) => match d.cleaned() {
            Some(d) => GitHubAnswer::Listed(PullAnswer::Read(Box::new(d))),
            None => GitHubAnswer::Failed("GitHub answered with an address that is not a pull request's.".into()),
        },
        other => other,
    }
}

impl App {
    /// Read the chosen pull request in full, over the list.
    pub(super) fn read_pull(&mut self, v: &mut PullsSheet) {
        let Some((number, title, url)) = v.shown().get(v.sel).map(|pr| (pr.number, plain(&pr.title), pr.url.clone())) else {
            return;
        };
        let ask = ClientMsg::Query(Query::PullRequest { folder: v.folder.clone(), number, fresh: false, tag: next_tag() });
        // An older daemon passes over a request it cannot read and never answers.
        if v.machine == MachineId::LOCAL && ask.introduced_in() > self.local_protocol {
            return self.notify("Restart the service to read a pull request here: it is older than this window. o opens it on GitHub.".into(), true);
        }
        let ClientMsg::Query(Query::PullRequest { tag, .. }) = &ask else { return };
        v.reader = Some(PullReader { number, title, url, tag: *tag, answer: None, scroll: 0, page: PAGE_LINES, laid: None });
        self.send(v.machine, ask);
    }

    pub(in crate::client) fn pull_arrived(&mut self, machine: MachineId, tag: u64, answer: GitHubAnswer<PullAnswer>) {
        if let Some(View::Pulls(v)) = &mut self.view
            && v.machine == machine
            && let Some(r) = v.reader.as_mut()
            && r.tag == tag
        {
            r.answer = Some(cleaned(answer));
            r.laid = None;
        }
    }

    /// Keys while a pull request is read.
    pub(super) fn on_pull_reader_key(&mut self, v: &mut PullsSheet, k: &KeyEvent) {
        let Some(r) = v.reader.as_mut() else { return };
        let url = r.detail().map_or_else(|| r.url.clone(), |d| d.url.clone());
        let last = r.laid.as_ref().map_or(usize::MAX, |l| l.rows.len().saturating_sub(1));
        let page = r.page.max(1);
        match k.code {
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Left => v.reader = None,
            KeyCode::Down | KeyCode::Char('j') => r.scroll = r.scroll.saturating_add(1),
            KeyCode::Up | KeyCode::Char('k') => r.scroll = r.scroll.saturating_sub(1),
            KeyCode::PageDown | KeyCode::Char(' ') => r.scroll = r.scroll.saturating_add(page),
            KeyCode::PageUp => r.scroll = r.scroll.saturating_sub(page),
            KeyCode::Home | KeyCode::Char('g') => r.scroll = 0,
            KeyCode::End | KeyCode::Char('G') => r.scroll = last,
            KeyCode::Char('f') => {
                if let Some(at) = r.laid.as_ref().and_then(|l| l.files_at) {
                    r.scroll = at;
                }
            }
            KeyCode::Char('r') => {
                r.tag = next_tag();
                r.answer = None;
                r.laid = None;
                let ask = Query::PullRequest { folder: v.folder.clone(), number: r.number, fresh: true, tag: r.tag };
                self.send(v.machine, ClientMsg::Query(ask));
            }
            KeyCode::Char('o') => self.open_pull_link(url),
            KeyCode::Char('y') => self.copy_pull_link(&url),
            _ => {}
        }
    }
}

/// The pull request being read, inside the side panel.
pub(super) fn draw_pull_reader(app: &mut App, buf: &mut Buffer, body: Rect, bg: Color, t: &Theme, r: &mut PullReader) {
    let c = Style::default().bg(bg);
    let quiet = c.fg(t.muted).add_modifier(Modifier::ITALIC);
    let area = Rect { x: body.x + INDENT, width: body.width.saturating_sub(INDENT * 2), ..body };
    let say = |buf: &mut Buffer, dy: u16, segs: &[Seg]| {
        if dy < area.height {
            put(buf, area.x, area.y + dy, segs, area.right());
        }
    };
    let head = vec![seg(format!("#{} ", r.number), c.fg(t.muted)), seg(r.title.clone(), c.fg(t.strong).add_modifier(Modifier::BOLD))];
    match &r.answer {
        None => {
            say(buf, 0, &head);
            say(buf, 2, &[seg("Reading the pull request…", quiet)]);
            return;
        }
        Some(GitHubAnswer::NotInstalled) => {
            say(buf, 0, &head);
            say(buf, 2, &[seg("GitHub's command line (gh) is not installed there.", c.fg(t.text))]);
            return;
        }
        Some(GitHubAnswer::NotSignedIn) => {
            say(buf, 0, &head);
            say(buf, 2, &[seg("Nobody is signed in to GitHub there; sign in with gh auth login, then press r.", c.fg(t.text))]);
            return;
        }
        Some(GitHubAnswer::Failed(why)) => {
            say(buf, 0, &head);
            say(buf, 2, &[seg("Could not read the pull request.", c.fg(t.err))]);
            say(buf, 3, &[seg(plain(why), c.fg(t.muted))]);
            say(buf, 4, &[seg("Press r to try again, or o to open it on GitHub.", c.fg(t.muted))]);
            return;
        }
        Some(GitHubAnswer::Listed(PullAnswer::NotOnGitHub)) => {
            say(buf, 0, &head);
            say(buf, 2, &[seg("This project is not on GitHub any more.", c.fg(t.text))]);
            return;
        }
        Some(GitHubAnswer::Listed(PullAnswer::Read(_))) => {}
    }
    let theme = app.cfg.theme.clone();
    if !r.laid.as_ref().is_some_and(|l| l.width == area.width && l.theme == theme) {
        let Some(d) = r.detail() else { return };
        let (rows, files_at) = pull_rows(d, area.width, t);
        r.laid = Some(Laid { width: area.width, theme, rows, files_at });
    }
    let Some(laid) = &r.laid else { return };
    let height = usize::from(area.height);
    r.page = height.saturating_sub(2).max(1);
    r.scroll = r.scroll.min(laid.rows.len().saturating_sub(height));
    for (dy, row) in laid.rows.iter().skip(r.scroll).take(height).enumerate() {
        let line = Rect { x: body.x, y: area.y + dy as u16, width: body.width, height: 1 };
        if let Some(tint) = row.tint {
            fill(buf, line, tint);
        }
        let segs: Vec<Seg> = row.segs.iter().map(|(s, st)| (s.clone(), st.bg(row.tint.unwrap_or(bg)))).collect();
        put(buf, area.x, line.y, &segs, area.right());
    }
}

/// Words broken into lines of at most `width` columns; a word longer than a line is cut across
/// lines.
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let gap = usize::from(!line.is_empty());
        if !line.is_empty() && line.width() + gap + word.width() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        for g in word.graphemes(true) {
            if line.width() + g.width() > width {
                lines.push(std::mem::take(&mut line));
            }
            line.push_str(g);
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

fn state_words(d: &PullDetail) -> &'static str {
    match (d.state, d.draft) {
        (PullState::Open, true) => "Draft",
        (PullState::Open, false) => "Open",
        (PullState::Merged, _) => "Merged",
        (PullState::Closed, _) => "Closed",
        (PullState::Unknown, _) => "State not known",
    }
}

fn remark_words(kind: PullRemarkKind) -> &'static str {
    match kind {
        PullRemarkKind::Comment => "commented",
        PullRemarkKind::Approved => "approved",
        PullRemarkKind::ChangesRequested => "asked for changes",
        PullRemarkKind::Reviewed => "reviewed",
        PullRemarkKind::Dismissed => "review dismissed",
        PullRemarkKind::Unknown => "wrote",
    }
}

/// The day of a GitHub time (`2026-11-01T…`), or nothing when there is none.
fn day(at: &str) -> &str {
    at.get(..10).unwrap_or(at)
}

/// Text from GitHub that keeps its lines, ready for the markdown drawing: tabs as spaces,
/// nothing else that is not drawn.
fn page_text(text: &str) -> String {
    crate::hidden::sanitize(&text.replace('\t', "    "), true)
}

/// The page for `d` at `width` columns, and where its files start.
pub(super) fn pull_rows(d: &PullDetail, width: u16, t: &Theme) -> (Vec<Row>, Option<usize>) {
    let mut out: Vec<Row> = Vec::new();
    let w = usize::from(width);
    let muted = Style::default().fg(t.muted);
    let heading = |out: &mut Vec<Row>, words: String| {
        out.push(Row::of(Vec::new()));
        out.push(Row::of(vec![seg(words, muted.add_modifier(Modifier::BOLD))]));
    };
    let title = if d.title.is_empty() { format!("Pull request {}", d.number) } else { d.title.clone() };
    for line in wrap_words(&format!("#{} {title}", d.number), w) {
        out.push(Row::of(vec![seg(line, Style::default().fg(t.strong).add_modifier(Modifier::BOLD))]));
    }
    let who = if d.author.is_empty() { "Someone".to_string() } else { d.author.clone() };
    out.push(Row::of(vec![
        seg(format!("{} · ", state_words(d)), Style::default().fg(t.text)),
        seg(format!("{who} · {} ← {}", d.base, d.head), muted),
    ]));
    let mut standing: Vec<Seg> = Vec::new();
    if let Some(review) = review_words(d.review) {
        standing.push(seg(review, Style::default().fg(t.text)));
    }
    if d.conflicting {
        if !standing.is_empty() {
            standing.push(seg(" · ", muted));
        }
        standing.push(seg("Has conflicts", Style::default().fg(t.err)));
    }
    if !standing.is_empty() {
        out.push(Row::of(standing));
    }
    out.push(Row::of(vec![
        seg(format!("+{}", d.additions), Style::default().fg(t.done)),
        seg(" ", muted),
        seg(format!("−{}", d.deletions), Style::default().fg(t.err)),
        seg(format!(" in {} file{}", d.files_total, if d.files_total == 1 { "" } else { "s" }), muted),
    ]));

    heading(&mut out, format!("CHECKS {}", d.checks.len()));
    if d.checks.is_empty() {
        out.push(Row::of(vec![seg("No checks.", muted)]));
    }
    for check in &d.checks {
        let (mark, _, colour) = checks_words(check.state, t);
        out.push(Row::of(vec![seg(format!("{mark} "), Style::default().fg(colour)), seg(check.name.clone(), Style::default().fg(t.text))]));
    }

    heading(&mut out, "DESCRIPTION".into());
    if d.body.trim().is_empty() {
        out.push(Row::of(vec![seg("No description.", muted)]));
    } else {
        out.extend(markdown_rows(&d.body, width, t));
        if d.body_cut {
            out.push(Row::of(vec![seg("The description is longer; the rest is on GitHub.", muted)]));
        }
    }

    heading(&mut out, format!("COMMENTS AND REVIEWS {}", d.remarks.len()));
    if d.remarks_left_out > 0 {
        out.push(Row::of(vec![seg(format!("{} older ones are on GitHub.", d.remarks_left_out), muted)]));
    }
    if d.remarks.is_empty() {
        out.push(Row::of(vec![seg("None yet.", muted)]));
    }
    for remark in &d.remarks {
        remark_rows(&mut out, remark, width, t);
    }

    heading(&mut out, format!("FILES {} of {}", d.files.len(), d.files_total));
    let files_at = Some(out.len() - 1);
    if let Some(why) = &d.diff_problem {
        out.push(Row::of(vec![seg(why.clone(), muted)]));
    }
    for file in &d.files {
        file_rows(&mut out, file, t);
    }
    (out, files_at)
}

/// Markdown from GitHub as page rows.
fn markdown_rows(text: &str, width: u16, t: &Theme) -> Vec<Row> {
    crate::client::markdown::render(&page_text(text), width, t).into_iter().map(Row::of).collect()
}

fn remark_rows(out: &mut Vec<Row>, remark: &PullRemark, width: u16, t: &Theme) {
    let who = if remark.author.is_empty() { "Someone" } else { remark.author.as_str() };
    let colour = match remark.kind {
        PullRemarkKind::Approved => t.done,
        PullRemarkKind::ChangesRequested => t.err,
        _ => t.text,
    };
    out.push(Row::of(Vec::new()));
    out.push(Row::of(vec![
        seg(who.to_string(), Style::default().fg(t.strong).add_modifier(Modifier::BOLD)),
        seg(format!(" {}", remark_words(remark.kind)), Style::default().fg(colour)),
        seg(if remark.at.is_empty() { String::new() } else { format!(" · {}", day(&remark.at)) }, Style::default().fg(t.muted)),
    ]));
    if !remark.body.trim().is_empty() {
        out.extend(markdown_rows(&remark.body, width, t));
    }
    if remark.body_cut {
        out.push(Row::of(vec![seg("It is longer; the rest is on GitHub.", Style::default().fg(t.muted))]));
    }
}

fn file_rows(out: &mut Vec<Row>, file: &maitty_shared::pull_detail::PullFile, t: &Theme) {
    let muted = Style::default().fg(t.muted);
    out.push(Row::of(Vec::new()));
    out.push(Row::of(vec![
        seg(file.path.clone(), Style::default().fg(t.strong).add_modifier(Modifier::BOLD)),
        seg(format!("  +{}", file.additions), Style::default().fg(t.done)),
        seg(format!(" −{}", file.deletions), Style::default().fg(t.err)),
    ]));
    let note = match file.shown {
        PullPatch::Shown => None,
        PullPatch::Binary => Some("A binary file: no lines to show."),
        PullPatch::NoLines => Some("Renamed or its mode changed; no line changed."),
        PullPatch::TooLarge => Some("Too large to show here; it is on GitHub."),
        PullPatch::Missing => Some("GitHub gave no diff for it."),
        PullPatch::Unknown => Some("Its diff can't be shown here."),
    };
    if let Some(note) = note {
        out.push(Row::of(vec![seg(note, muted)]));
        return;
    }
    // git's own header lines come before the first hunk; the path is already above.
    for line in file.patch.lines().skip_while(|l| !l.starts_with("@@")) {
        let (segs, tint) = super::changes_panel::panel_diff_line(t, &line.replace('\t', "    "));
        out.push(Row { segs, tint });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maitty_shared::pull_detail::{PullCheck, PullFile};
    use crate::protocol::PrChecksState;

    fn text(rows: &[Row]) -> Vec<String> {
        rows.iter().map(|r| r.segs.iter().map(|(s, _)| s.as_str()).collect()).collect()
    }

    fn detail() -> PullDetail {
        PullDetail {
            number: 12,
            url: "https://github.com/o/r/pull/12".into(),
            title: "Fix the login page".into(),
            author: "ana".into(),
            state: PullState::Open,
            base: "main".into(),
            head: "fix/login".into(),
            body: "It **works** now.".into(),
            checks: vec![PullCheck { name: "build".into(), state: PrChecksState::Failed }],
            remarks: vec![PullRemark { author: "bo".into(), kind: PullRemarkKind::Approved, body: "Looks good".into(), body_cut: false, at: "2026-11-01T10:00:00Z".into() }],
            files: vec![PullFile {
                path: "src/login.rs".into(),
                additions: 1,
                deletions: 1,
                patch: "diff --git a/src/login.rs b/src/login.rs\n--- a/src/login.rs\n+++ b/src/login.rs\n@@ -1 +1 @@\n-old\n+new".into(),
                shown: PullPatch::Shown,
            }],
            files_total: 1,
            additions: 1,
            deletions: 1,
            ..PullDetail::default()
        }
    }

    #[test]
    fn the_page_reads_from_where_it_stands_to_the_diff_and_f_lands_on_the_files() {
        let t = Theme::named("night");
        let (rows, files_at) = pull_rows(&detail(), 60, &t);
        let lines = text(&rows);
        let find = |what: &str| lines.iter().position(|l| l.contains(what)).unwrap_or_else(|| panic!("{what} in {lines:#?}"));
        assert!(find("#12 Fix the login page") < find("Open · ana · main ← fix/login"));
        assert!(find("CHECKS 1") < find("× build"));
        assert!(find("DESCRIPTION") < find("It works now."));
        assert!(find("bo approved · 2026-11-01") < find("Looks good"));
        assert_eq!(files_at, Some(find("FILES 1 of 1")));
        assert!(!lines.iter().any(|l| l.contains("+++") || l.contains("diff --git")), "git's header lines are not drawn");
        let removed = find("− old");
        assert!(rows[removed].tint.is_some() && lines[removed + 1] == "+ new");
    }

    #[test]
    fn words_wrap_and_a_long_word_is_cut_across_lines() {
        assert_eq!(wrap_words("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap_words("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap_words("", 4), [""]);
    }

    #[test]
    fn an_answer_from_another_machine_is_cleaned_before_it_is_kept() {
        let mut d = detail();
        d.title = "Fix\u{1b}]52;c;aGk=\u{7} it".into();
        let GitHubAnswer::Listed(PullAnswer::Read(kept)) = cleaned(GitHubAnswer::Listed(PullAnswer::Read(Box::new(d.clone())))) else {
            panic!("kept");
        };
        assert!(!kept.title.contains('\u{1b}') && !kept.title.contains('\u{7}'));
        d.url = "https://example.com/o/r/pull/12".into();
        assert!(matches!(cleaned(GitHubAnswer::Listed(PullAnswer::Read(Box::new(d)))), GitHubAnswer::Failed(_)));
    }
}
