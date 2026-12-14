//! The Skills view in the side panel: the Claude Code and Codex skills of the project you're in,
//! then your own, as this computer's daemon lists them (`Query::Extensions`, skills only). Enter
//! reads a skill's `SKILL.md` (`Query::SkillFile`); `d` removes one after asking, which deletes
//! its folder (a linked one loses only the link). Nothing is installed from here. Every string is
//! somebody else's text, drawn plain. This computer's sessions only, as in the desktop app.

use super::pull_reader::Row;
use super::*;
use crate::client::changes_more::next_tag;
use crate::client::menu::Act;
use crate::client::{Btn, View};
use crate::protocol::{ClientMsg, Query};
use maitty_shared::extensions::{ExtAgent, ExtError, ExtItem, ExtKind, ExtReply, ExtRequest, ExtScope, ExtTarget};

/// Each skill takes its name line and its description line.
const ROW_LINES: u16 = 2;
/// The columns a reader's lines sit in from the panel's edge.
const INDENT: u16 = 2;
/// Lines a page key moves when no page has been drawn yet.
const PAGE_LINES: usize = 10;

/// The groups, in the order they are drawn.
const SCOPES: [ExtScope; 2] = [ExtScope::Project, ExtScope::User];

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SkillsSheet {
    /// The project's folder on this computer.
    pub project: String,
    /// Its name, for the group's heading.
    pub project_name: String,
    /// The list asked for last.
    pub tag: u64,
    /// The skills, or why there are none; None until the answer comes.
    pub list: Option<Result<Vec<ExtItem>, String>>,
    /// Files that exist but could not be read.
    pub problems: Vec<String>,
    /// The chosen skill, in the order drawn.
    pub sel: usize,
    scroll: usize,
    /// A removal sent and not answered yet: its tag and the skill's name.
    pub removing: Option<(u64, String)>,
    pub reader: Option<SkillReader>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SkillReader {
    pub skill: ExtItem,
    pub tag: u64,
    /// None until the text comes.
    pub text: Option<Result<String, String>>,
    pub scroll: usize,
    page: usize,
    /// The page laid out for a width and theme.
    laid: Option<(u16, String, Vec<Row>)>,
}

impl SkillsSheet {
    fn new(project: String, project_name: String) -> SkillsSheet {
        SkillsSheet {
            project,
            project_name,
            tag: 0,
            list: None,
            problems: Vec::new(),
            sel: 0,
            scroll: 0,
            removing: None,
            reader: None,
        }
    }

    /// The skills in the order drawn: the project's, then your own.
    pub fn ordered(&self) -> Vec<&ExtItem> {
        let Some(Ok(items)) = &self.list else { return Vec::new() };
        SCOPES.iter().flat_map(|scope| items.iter().filter(move |s| s.scope == *scope)).collect()
    }

    fn chosen(&self) -> Option<&ExtItem> {
        self.ordered().get(self.sel).copied()
    }

    /// What names `skill` in a request: a project's needs the project's folder.
    fn target(&self, skill: &ExtItem) -> ExtTarget {
        ExtTarget {
            agent: skill.agent,
            kind: ExtKind::Skill,
            id: skill.id.clone(),
            scope: skill.scope,
            project: (skill.scope != ExtScope::User).then(|| self.project.clone()),
        }
    }
}

fn agent_words(agent: ExtAgent) -> &'static str {
    match agent {
        ExtAgent::Claude => "Claude",
        ExtAgent::Codex => "Codex",
    }
}

/// Why a request changed nothing, in words a person can act on.
fn error_words(error: &ExtError) -> String {
    match error {
        ExtError::NotFound => "That skill is not there any more.".into(),
        ExtError::Invalid(why) | ExtError::Failed(why) => plain(why),
        ExtError::NeedsTerminal(command) => format!("Only the agent can do that: type {} in its terminal.", plain(command)),
        ExtError::CliMissing(agent) | ExtError::CliTooOld(agent) => format!("{} is not installed here, or is too old.", agent_words(*agent)),
        ExtError::AlreadyInstalled | ExtError::NeedsConfirmation => "The service did not do that.".into(),
    }
}

/// Text from a file on disk made safe for a cell grid: one line, nothing that is not drawn.
fn plain(text: &str) -> String {
    crate::hidden::sanitize(text, false)
}

/// A `SKILL.md` without the front matter at its top: its name and description are shown above.
fn without_front_matter(text: &str) -> &str {
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else {
        return text;
    };
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        at += line.len();
        if line.trim_end() == "---" {
            return rest[at..].trim_start();
        }
    }
    text
}

impl App {
    /// Leader Ctrl+S: the project's skills and your own, or the panel closed again when they show.
    pub(in crate::client) fn toggle_skills_sheet(&mut self) {
        if matches!(self.view, Some(View::Skills(_))) {
            // Set aside by a click into a pane: the key hands it the keys back rather than closing it.
            if !self.view_has_keys() {
                self.view_set_aside = None;
                return;
            }
            self.view = None;
            return;
        }
        let ask = ClientMsg::Query(Query::SkillFile {
            target: ExtTarget { agent: ExtAgent::Claude, kind: ExtKind::Skill, id: String::new(), scope: ExtScope::User, project: None },
            tag: 0,
        });
        // An older daemon answers the list with an error and never reads a skill's file.
        if ask.introduced_in() > self.local_protocol {
            return self.notify("Restart the service to list skills here: it is older than this window.".into(), true);
        }
        let dir = self.screen_target_dir();
        let name = folder_name(&dir);
        self.screen.cursor = None;
        self.mode = Mode::Normal;
        self.show_view(View::Skills(Box::new(SkillsSheet::new(dir.display().to_string(), name))));
        if let Some(View::Skills(v)) = &mut self.view {
            let ask = list_skills(v);
            self.send(MachineId::LOCAL, ask);
        }
    }

    pub(in crate::client) fn skills_reply(&mut self, tag: u64, answer: Result<ExtReply, ExtError>) {
        let Some(View::Skills(v)) = &mut self.view else { return };
        if v.tag == tag {
            match answer {
                Ok(ExtReply::List(list)) => {
                    let list = list.cleaned();
                    v.problems = list.problems;
                    v.list = Some(Ok(list.items.into_iter().filter(|s| s.kind == ExtKind::Skill && SCOPES.contains(&s.scope)).collect()));
                }
                Ok(_) => v.list = Some(Err("The service answered with something other than a list.".into())),
                Err(e) => v.list = Some(Err(error_words(&e.cleaned()))),
            }
            v.sel = v.sel.min(v.ordered().len().saturating_sub(1));
            return;
        }
        let Some((_, name)) = v.removing.take_if(|(asked, _)| *asked == tag) else { return };
        // Whether or not it went, the list is read again so it shows what is really there.
        let ask = list_skills(v);
        self.send(MachineId::LOCAL, ask);
        match answer {
            Ok(_) => self.notify(format!("Removed the {name} skill."), false),
            Err(e) => self.notify(format!("Could not remove {name}: {}", error_words(&e.cleaned())), true),
        }
    }

    pub(in crate::client) fn skill_text_arrived(&mut self, tag: u64, answer: Result<String, ExtError>) {
        if let Some(View::Skills(v)) = &mut self.view
            && let Some(r) = v.reader.as_mut()
            && r.tag == tag
        {
            r.text = Some(answer.map_err(|e| error_words(&e.cleaned())));
            r.laid = None;
        }
    }

    /// Keys in the Skills view; returns false when it closes.
    pub(in crate::client) fn on_skills_key(&mut self, v: &mut SkillsSheet, k: &KeyEvent) -> bool {
        if let Some(r) = v.reader.as_mut() {
            if !on_reader_key(r, k) {
                v.reader = None;
            }
            return true;
        }
        match k.code {
            KeyCode::Esc => return false,
            KeyCode::Char('j') => v.sel = (v.sel + 1).min(v.ordered().len().saturating_sub(1)),
            KeyCode::Char('k') => v.sel = v.sel.saturating_sub(1),
            KeyCode::Enter | KeyCode::Right => {
                if let Some(skill) = v.chosen().cloned() {
                    let tag = next_tag();
                    self.send(MachineId::LOCAL, ClientMsg::Query(Query::SkillFile { target: v.target(&skill), tag }));
                    v.reader = Some(SkillReader { skill, tag, text: None, scroll: 0, page: PAGE_LINES, laid: None });
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                if v.removing.is_some() {
                    self.notify("A skill is being removed; wait for it to finish.".into(), false);
                } else if let Some(skill) = v.chosen() {
                    let place = if skill.scope == ExtScope::User { "all projects".to_string() } else { v.project_name.clone() };
                    self.menu_act(Act::RemoveSkill(v.target(skill), plain(&skill.name), place));
                }
            }
            KeyCode::Char('r') => {
                let ask = list_skills(v);
                self.send(MachineId::LOCAL, ask);
            }
            _ => {
                let n = v.ordered().len();
                Self::list_move(&mut v.sel, n, k);
            }
        }
        true
    }

    /// The confirmed removal: sent to this computer's daemon, answered in a toast.
    pub(in crate::client) fn remove_skill(&mut self, target: ExtTarget, name: String) {
        let Some(View::Skills(v)) = &mut self.view else {
            return self.notify(format!("{name} was not removed: the Skills panel closed first."), true);
        };
        let tag = next_tag();
        v.removing = Some((tag, name));
        self.send(MachineId::LOCAL, ClientMsg::Query(Query::Extensions { request: ExtRequest::Remove { target }, tag }));
    }
}

/// The list question for `v`, with a new tag kept on it.
fn list_skills(v: &mut SkillsSheet) -> ClientMsg {
    v.tag = next_tag();
    ClientMsg::Query(Query::Extensions { request: ExtRequest::List { project: Some(v.project.clone()) }, tag: v.tag })
}

/// Keys while a skill is read; false goes back to the list.
fn on_reader_key(r: &mut SkillReader, k: &KeyEvent) -> bool {
    let page = r.page.max(1);
    match k.code {
        KeyCode::Esc | KeyCode::Backspace | KeyCode::Left => return false,
        KeyCode::Down | KeyCode::Char('j') => r.scroll = r.scroll.saturating_add(1),
        KeyCode::Up | KeyCode::Char('k') => r.scroll = r.scroll.saturating_sub(1),
        KeyCode::PageDown | KeyCode::Char(' ') => r.scroll = r.scroll.saturating_add(page),
        KeyCode::PageUp => r.scroll = r.scroll.saturating_sub(page),
        KeyCode::Home | KeyCode::Char('g') => r.scroll = 0,
        KeyCode::End | KeyCode::Char('G') => r.scroll = usize::MAX,
        _ => {}
    }
    true
}

/// The Skills view inside the side panel; `bg` is the panel's ground.
pub(in crate::client) fn draw_skills(app: &mut App, buf: &mut Buffer, body: Rect, bg: Color, t: &Theme, v: &mut SkillsSheet) {
    if let Some(r) = v.reader.as_mut() {
        draw_skill_reader(app, buf, body, bg, t, r);
        return;
    }
    let c = Style::default().bg(bg);
    let quiet = c.fg(t.muted).add_modifier(Modifier::ITALIC);
    let area = Rect { x: body.x + 1, width: body.width.saturating_sub(2), ..body };
    let (x, end) = (area.x + 1, area.right());
    match &v.list {
        None => {
            put(buf, x, area.y, &[seg("Reading the skills…", quiet)], end);
            return;
        }
        Some(Err(why)) => {
            put(buf, x, area.y, &[seg("Could not read the skills.", c.fg(t.err))], end);
            put(buf, x, area.y + 1, &[seg(why.clone(), c.fg(t.muted))], end);
            put(buf, x, area.y + 2, &[seg("Press r to try again.", c.fg(t.muted))], end);
            return;
        }
        Some(Ok(_)) => {}
    }
    let mut y = area.y;
    for problem in &v.problems {
        if y < area.bottom() {
            put(buf, x, y, &[seg(plain(problem), c.fg(t.err))], end);
            y += 1;
        }
    }
    let skills: Vec<ExtItem> = v.ordered().into_iter().cloned().collect();
    // Lines in order: a group's heading, its empty note, or a skill (by its index in `skills`).
    let mut lines: Vec<Line> = Vec::new();
    let mut at = 0;
    for scope in SCOPES {
        let count = skills.iter().filter(|s| s.scope == scope).count();
        let (head, empty) = match scope {
            ExtScope::Project => (
                format!("IN {}", v.project_name.to_uppercase()),
                "None here. They go in .claude/skills (Claude) or .agents/skills (Codex).",
            ),
            _ => ("ALL PROJECTS".to_string(), "None of your own. They go in ~/.claude/skills or ~/.codex/skills."),
        };
        lines.push(Line::Head(head));
        if count == 0 {
            lines.push(Line::Note(empty));
        }
        lines.extend((at..at + count).map(Line::Skill));
        lines.push(Line::Gap);
        at += count;
    }
    let room = area.bottom().saturating_sub(y);
    let heights: Vec<u16> = lines.iter().map(|l| if matches!(l, Line::Skill(_)) { ROW_LINES } else { 1 }).collect();
    // Scrolled by whole lines so the chosen skill shows with the heading above it where it fits.
    let sel_line = lines.iter().position(|l| matches!(l, Line::Skill(i) if *i == v.sel)).unwrap_or(0);
    v.scroll = v.scroll.min(sel_line.saturating_sub(1));
    while heights[v.scroll..=sel_line.min(heights.len() - 1)].iter().sum::<u16>() > room && v.scroll < sel_line {
        v.scroll += 1;
    }
    let look = Look::of(&app.cfg.ui);
    for (line, h) in lines.iter().zip(&heights).skip(v.scroll) {
        if y + h > area.bottom() {
            break;
        }
        match line {
            Line::Head(head) => {
                put(buf, x, y, &[seg(head.clone(), c.fg(t.muted).add_modifier(Modifier::BOLD))], end);
            }
            Line::Note(note) => {
                put(buf, x, y, &[seg(*note, quiet)], end);
            }
            Line::Gap => {}
            Line::Skill(i) => draw_skill_row(app, buf, Rect { y, height: ROW_LINES, ..area }, (bg, look), t, (&skills[*i], *i == v.sel), *i),
        }
        y += h;
    }
}

/// One line of the list.
enum Line {
    Head(String),
    Note(&'static str),
    Skill(usize),
    Gap,
}

fn draw_skill_row(app: &mut App, buf: &mut Buffer, rr: Rect, (bg, look): (Color, Look), t: &Theme, (skill, on): (&ExtItem, bool), i: usize) {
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
    let agent = agent_words(skill.agent);
    let aw = agent.width() as u16;
    let name_st = if on { st.fg(t.strong).add_modifier(Modifier::BOLD) } else { st.fg(t.text) };
    put(buf, rr.x + 2, rr.y, &[seg(plain(&skill.name), name_st)], rr.right().saturating_sub(aw + 3));
    put(buf, rr.right().saturating_sub(aw + 1), rr.y, &[seg(agent, st.fg(t.muted))], rr.right());
    let detail = if skill.detail.is_empty() { "No description".to_string() } else { plain(&skill.detail) };
    put(buf, rr.x + 4, rr.y + 1, &[seg(detail, st.fg(t.muted))], rr.right().saturating_sub(1));
}

fn draw_skill_reader(app: &mut App, buf: &mut Buffer, body: Rect, bg: Color, t: &Theme, r: &mut SkillReader) {
    let c = Style::default().bg(bg);
    let area = Rect { x: body.x + INDENT, width: body.width.saturating_sub(INDENT * 2), ..body };
    let head = vec![
        seg(plain(&r.skill.name), c.fg(t.strong).add_modifier(Modifier::BOLD)),
        seg(format!("  {}", agent_words(r.skill.agent)), c.fg(t.muted)),
    ];
    put(buf, area.x, area.y, &head, area.right());
    if !r.skill.detail.is_empty() {
        put(buf, area.x, area.y + 1, &[seg(plain(&r.skill.detail), c.fg(t.muted))], area.right());
    }
    let page = Rect { y: area.y + 3, height: area.height.saturating_sub(3), ..area };
    let text = match &r.text {
        None => {
            put(buf, page.x, page.y, &[seg("Reading SKILL.md…", c.fg(t.muted).add_modifier(Modifier::ITALIC))], page.right());
            return;
        }
        Some(Err(why)) => {
            put(buf, page.x, page.y, &[seg("Could not read it.", c.fg(t.err))], page.right());
            put(buf, page.x, page.y + 1, &[seg(why.clone(), c.fg(t.muted))], page.right());
            return;
        }
        Some(Ok(text)) => text,
    };
    let theme = app.cfg.theme.clone();
    if !r.laid.as_ref().is_some_and(|(w, th, _)| *w == page.width && *th == theme) {
        let clean = crate::hidden::sanitize(&without_front_matter(text).replace('\t', "    "), true);
        let rows = crate::client::markdown::render(&clean, page.width, t).into_iter().map(|segs| Row { segs, tint: None }).collect();
        r.laid = Some((page.width, theme, rows));
    }
    let Some((_, _, rows)) = &r.laid else { return };
    let height = usize::from(page.height);
    r.page = height.saturating_sub(2).max(1);
    r.scroll = r.scroll.min(rows.len().saturating_sub(height));
    for (dy, row) in rows.iter().skip(r.scroll).take(height).enumerate() {
        put(buf, page.x, page.y + dy as u16, &row.segs, page.right());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_front_matter_is_left_out_of_what_is_read() {
        assert_eq!(without_front_matter("---\nname: a\ndescription: b\n---\n\n# Use it"), "# Use it");
        assert_eq!(without_front_matter("\u{feff}---\r\nname: a\r\n---\r\nbody"), "body");
        assert_eq!(without_front_matter("# No front matter"), "# No front matter");
        assert_eq!(without_front_matter("---\nnever closed"), "---\nnever closed");
    }

    #[test]
    fn a_project_skill_names_its_project_and_your_own_does_not() {
        let v = SkillsSheet::new("/code/app".into(), "app".into());
        let skill = |scope| ExtItem { agent: ExtAgent::Codex, kind: ExtKind::Skill, scope, id: "lint".into(), name: "lint".into(), detail: String::new(), enabled: None };
        assert_eq!(v.target(&skill(ExtScope::Project)).project.as_deref(), Some("/code/app"));
        assert_eq!(v.target(&skill(ExtScope::User)).project, None);
    }

    #[test]
    fn why_nothing_changed_reads_as_a_sentence() {
        assert_eq!(error_words(&ExtError::NotFound), "That skill is not there any more.");
        assert_eq!(error_words(&ExtError::Failed("disk \u{1b}[2Jfull".into())), "disk [2Jfull");
    }
}
