//! Report problem: a cleaned report about one of this window's problems, built by
//! `maitty_diagnostics` as the desktop app builds its own, then saved in Downloads at once. The box
//! says what the report holds, what was left out and why, and where the file is; `c` copies the
//! text. Nothing is sent: the person reads it and sends it themselves. Docs: UI.md, "Errors in the TUI".

use super::popups::{panel, panel_bar};
use super::*;
use crate::client::problems::{self, Problem};
use crate::hidden::sanitize;
use maitty_diagnostics::{Facts, Preview, Reported};
use std::path::Path;

const WIDTH: u16 = 84;
const HEIGHT: u16 = 22;
/// The name a report is saved under, `.txt` after it; a number is added when it is taken.
const REPORT_STEM: &str = concat!(env!("APP_COMMAND"), "-report");

/// What the box shows of a finished report: each part, whether it is in and its note, the text,
/// and where it was saved or why it could not be.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct Built {
    pub parts: Vec<(String, bool, String)>,
    pub text: String,
    pub saved: Result<PathBuf, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct ReportView {
    pub problem: Problem,
    /// None while the logs are read.
    pub built: Option<Built>,
    /// What the last key did, and whether it failed.
    pub said: Option<(String, bool)>,
}

/// Builds the report from the logs in `data_dir` and saves it in `folder`. Reads and writes files:
/// run it off the UI thread.
pub(in crate::client) fn make_report(facts: &Facts, reported: &Reported, data_dir: &Path, folder: Result<PathBuf, String>) -> Built {
    let preview: Preview = maitty_diagnostics::build(facts, Some(reported), None, None, data_dir, &maitty_diagnostics::context_here());
    let saved = folder.and_then(|folder| {
        crate::client::service_log::save_new(&folder, REPORT_STEM, &preview.text).map_err(|e| format!("{e:#}"))
    });
    Built {
        parts: preview.parts.into_iter().map(|p| (p.title.to_string(), p.included, p.note)).collect(),
        text: preview.text,
        saved,
    }
}

impl App {
    /// What a report says about this window and its service, read from the window's own state.
    fn report_facts(&self) -> Facts {
        let local = !self.machine.is_remote();
        let up = matches!(self.service, Service::Up) && self.got_state;
        let reach = match (local, up) {
            (false, _) => "not asked: this window is attached to another machine".to_string(),
            (true, true) => "running and answering".to_string(),
            (true, false) => "not answering".to_string(),
        };
        let mut machines: Vec<String> = self.cfg.machines.iter().map(|m| m.name.clone()).collect();
        machines.sort_by_key(|name| name.to_lowercase());
        Facts {
            app_version: format!("{} (terminal app)", env!("APP_VERSION")),
            service_version: (local && up && !self.snap.daemon_version.is_empty()).then(|| self.snap.daemon_version.clone()),
            sessions: (local && up).then_some(self.snap.terms.len()),
            reach,
            // Filled in off the UI thread: reading the system's name can be slow.
            system: String::new(),
            machines,
        }
    }

    /// Report problem from the palette: about the newest problem, or say there is none.
    pub(in crate::client) fn report_newest_problem(&mut self) {
        match self.screen.saved.problems.first().cloned() {
            Some(problem) => self.report_problem(problem),
            None => self.notify("Nothing has gone wrong lately.".into(), false),
        }
    }

    /// Opens the report about `problem` and builds and saves it in the background.
    pub(in crate::client) fn report_problem(&mut self, problem: Problem) {
        self.leave_shortcut_mode();
        let reported = Reported {
            problem: problems::problem_line(&problem),
            before: problems::lines_before(&self.screen.saved.problems, &problem),
            machine: None,
        };
        let mut facts = self.report_facts();
        let id = problem.id;
        self.mode = Mode::Report(Box::new(ReportView { problem, built: None, said: None }));
        self.dirty = true;
        // A test's Downloads folder is the person's own: a test builds with `make_report`.
        if cfg!(test) {
            return;
        }
        self.spawn_bg(move || {
            facts.system = maitty_diagnostics::system_words();
            let folder = crate::client::service_log::downloads().map_err(|e| format!("{e:#}"));
            let built = make_report(&facts, &reported, &crate::config::data_dir(), folder);
            crate::client::Bg::Then(Box::new(move |app: &mut App| app.report_built(id, built)))
        });
    }

    /// The report is built and saved, or could not be saved; a box since closed hears nothing.
    pub(in crate::client) fn report_built(&mut self, id: u64, built: Built) {
        if let Mode::Report(v) = &mut self.mode
            && v.problem.id == id
        {
            v.built = Some(built);
            self.dirty = true;
        }
    }

    pub(in crate::client) fn on_report_key(&mut self, mut v: ReportView, k: &KeyEvent) {
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => {
                self.mode = Mode::Normal;
                return;
            }
            KeyCode::Char('c') => {
                // Until the logs are read, the problem itself is what can be copied.
                let text = v.built.as_ref().map_or_else(|| problems::problem_line(&v.problem), |b| b.text.clone());
                v.said = Some(if crate::client::copy::to_clipboard(&text) {
                    ("Copied. Paste it where you want to send it.".to_string(), false)
                } else {
                    ("Could not copy it; the saved file holds the same text.".to_string(), true)
                });
            }
            KeyCode::Char('o') => {
                if let Some(Built { saved: Ok(file), .. }) = &v.built {
                    self.open_outside(file.clone(), "the report".to_string());
                }
            }
            _ => return,
        }
        self.mode = Mode::Report(Box::new(v));
        self.dirty = true;
    }
}

fn report_keys(v: &ReportView) -> Vec<(&'static str, &'static str)> {
    let mut keys = vec![("c", "copy")];
    if matches!(&v.built, Some(Built { saved: Ok(_), .. })) {
        keys.push(("o", "open"));
    }
    keys.push(("Esc", "close"));
    keys
}

fn report_lines(v: &ReportView, t: &Theme) -> Vec<Vec<Seg>> {
    let st = Style::default().bg(t.card);
    let mut lines = vec![
        vec![
            seg(sanitize(&v.problem.title, false), st.fg(t.strong).add_modifier(Modifier::BOLD)),
            seg(format!("  {}", v.problem.code), st.fg(t.muted)),
        ],
    ];
    if !v.problem.reason.is_empty() {
        lines.push(vec![seg(sanitize(&v.problem.reason, false), st.fg(t.text))]);
    }
    lines.push(Vec::new());
    let Some(built) = &v.built else {
        lines.push(vec![seg("Reading the logs…", st.fg(t.muted))]);
        return lines;
    };
    lines.push(vec![seg("WHAT IT HOLDS", st.fg(t.accent).add_modifier(Modifier::BOLD))]);
    for (title, included, note) in &built.parts {
        let (mark, colour) = if *included { ("✓ ", t.done) } else { ("– ", t.muted) };
        lines.push(vec![
            seg(mark, st.fg(colour)),
            seg(format!("{title}  "), st.fg(if *included { t.text } else { t.muted })),
            seg(sanitize(note, false), st.fg(t.muted)),
        ]);
    }
    lines.push(Vec::new());
    lines.push(match &built.saved {
        Ok(file) => vec![seg(format!("Saved as {}", crate::client::design::tilde(file)), st.fg(t.done))],
        Err(why) => vec![seg(format!("Not saved: {}", sanitize(why, false)), st.fg(t.err))],
    });
    lines.push(vec![seg(
        "Nothing is sent. Secrets, your user name and addresses are taken out; read it before you send it.",
        st.fg(t.muted),
    )]);
    lines
}

pub(in crate::client) fn draw_report(app: &mut App, f: &mut Frame, area: Rect, t: &Theme, v: &ReportView) {
    let lines = report_lines(v, t);
    let buf = f.buffer_mut();
    super::popups::dim_all(app, buf, area, t);
    hit(app, area, ScreenHit::Close);
    let r = panel(app, buf, area, WIDTH, HEIGHT, "Report problem", &[], t);
    hit(app, r, ScreenHit::Noop);
    let (x, end) = (r.x + 3, r.right().saturating_sub(3));
    let bar_y = r.bottom().saturating_sub(2);
    let said_y = bar_y.saturating_sub(1);
    let room = usize::from(said_y.saturating_sub(r.y + 2));
    // A line of one piece of text wraps; a part's line (mark, title, note) is cut at the edge.
    let width = usize::from(end.saturating_sub(x));
    let lines: Vec<Vec<Seg>> = lines
        .into_iter()
        .flat_map(|segs| match segs.as_slice() {
            [(text, style)] if text.width() > width => {
                super::popover::wrap(text, width).into_iter().map(|line| vec![seg(line, *style)]).collect()
            }
            _ => vec![segs],
        })
        .collect();
    for (i, line) in lines.iter().take(room).enumerate() {
        put(buf, x, r.y + 2 + i as u16, line, end);
    }
    if let Some((words, error)) = &v.said {
        let colour = if *error { t.err } else { t.done };
        put(buf, x, said_y, &[seg(words.clone(), Style::default().bg(t.card).fg(colour))], end);
    }
    panel_bar(buf, r, t, &report_keys(v));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::reference_fixture::{Stage, world};

    fn problem(title: &str) -> Problem {
        let mut list = Vec::new();
        problems::record(&mut list, title, "", 1_000);
        list.remove(0)
    }

    #[test]
    fn a_report_is_cleaned_and_saved_beside_others_never_over_them() {
        let data = maitty_test_support::TempFolder::new("report-data");
        let downloads = maitty_test_support::TempFolder::new("report-downloads");
        std::fs::write(data.path().join("daemon.log"), "2026-01-01T00:00:00Z  WARN token=FAKESECRETVALUE\n").unwrap();
        let facts = Facts {
            app_version: "1.0.0".into(),
            service_version: Some("1.0.0".into()),
            sessions: Some(1),
            reach: "running and answering".into(),
            system: "TestOS".into(),
            machines: Vec::new(),
        };
        let reported = Reported { problem: "boom (E-1234)".into(), before: Vec::new(), machine: None };
        let first = make_report(&facts, &reported, data.path(), Ok(downloads.path().to_path_buf()));
        let second = make_report(&facts, &reported, data.path(), Ok(downloads.path().to_path_buf()));

        let file = first.saved.clone().unwrap();
        assert_eq!(file.file_name().unwrap(), concat!(env!("APP_COMMAND"), "-report.txt"));
        assert_ne!(second.saved.unwrap(), file);
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text, first.text);
        assert!(text.contains("E-1234") && !text.contains("FAKESECRETVALUE"), "{text}");
        assert!(first.parts.iter().any(|(title, included, _)| title == "Recent warnings and errors" && *included));
        assert!(first.parts.iter().all(|(title, ..)| !title.contains("app log")), "the terminal app keeps no log of its own");

        let refused = make_report(&facts, &reported, data.path(), Err("There is no Downloads folder to save it in.".into()));
        assert_eq!(refused.saved, Err("There is no Downloads folder to save it in.".into()));
    }

    #[test]
    fn the_box_shows_what_the_report_holds_and_where_it_went_and_c_copies_it() {
        let mut app = world(Stage::None);
        app.report_problem(problem("Could not save"));
        let Mode::Report(v) = &app.mode else { panic!("{:?}", app.mode) };
        assert!(v.built.is_none(), "the logs are read in the background");
        let id = v.problem.id;
        app.report_built(
            id,
            Built {
                parts: vec![("The problem".into(), true, "1 line".into()), ("Service log (recent)".into(), false, "Left out: there is no service log yet".into())],
                text: "REPORT TEXT".into(),
                saved: Ok(PathBuf::from("/tmp/x/report.txt")),
            },
        );
        let frame = crate::client::settings_tests::frame(&mut app, "report", 120, 40);
        assert!(frame.contains("Report problem") && frame.contains("Could not save"), "{frame}");
        assert!(frame.contains("✓ The problem") && frame.contains("Left out: there is no service log yet"), "{frame}");
        assert!(frame.contains("Saved as /tmp/x/report.txt"), "{frame}");

        app.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
        assert_eq!(crate::client::copy::LAST_COPY.with(|c| c.borrow().clone()), Some("REPORT TEXT".into()));
        app.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn report_problem_from_the_palette_is_about_the_newest_problem() {
        let mut app = world(Stage::None);
        app.act(Action::ReportProblem);
        assert!(!matches!(app.mode, Mode::Report(_)), "there is nothing to report");
        app.notify("first failure".into(), true);
        app.notify("second failure".into(), true);
        app.act(Action::ReportProblem);
        let Mode::Report(v) = &app.mode else { panic!("{:?}", app.mode) };
        assert_eq!(v.problem.title, "second failure");
    }
}
