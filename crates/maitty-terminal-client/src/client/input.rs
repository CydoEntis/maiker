//! Keys, pastes and the mouse.

use super::*;

/// One line this long, arriving in a single burst, was pasted: nobody types it that fast.
/// Lines a wheel notch moves the Changes diff.
const WHEEL_ROWS: u16 = 3;
const PASTE_MIN_CHARS: usize = 16;

/// What shortcut mode says when a key does nothing, and how often at most.
const DEAD_KEY_HINT: &str = "Shortcut mode — Esc to type";
const DEAD_KEY_HINT_EVERY: std::time::Duration = std::time::Duration::from_secs(6);

/// Ctrl+Shift+F, find in the pane. Only a terminal that reports the shift state sends it; the
/// rest reach the same find with the prefix and `/`.
fn is_find_in_pane(k: &KeyEvent) -> bool {
    k.modifiers.contains(KeyModifiers::CONTROL | KeyModifiers::SHIFT)
        && matches!(k.code, KeyCode::Char('f' | 'F'))
}

/// How many keys went down in `events`.
pub(super) fn presses(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|ev| matches!(ev, Event::Key(k) if k.kind != KeyEventKind::Release))
        .count()
}

/// A burst of keys read at once that is really a paste: plain text with a line break inside
/// it (Enter followed by more text), or one long line. Windows hands a terminal paste over
/// this way, each new line an Enter; sent as keys, the first one would send the message and
/// the rest would crawl in a letter at a time. Typing ahead that ends in Enter isn't a
/// paste, and stays keys. A short line typed into a pane does what its keys would, so it may
/// stay keys; but where `letters_are_commands`, each letter would run one, so any two
/// different characters at once are a paste. One character repeated is a key held down, and
/// typing ahead that ends in Enter stays keys there too.
pub(super) fn paste_from_burst(events: &[Event], letters_are_commands: bool) -> Option<String> {
    let mut text = String::new();
    let mut broken_line = false;
    for ev in events {
        let Event::Key(k) = ev else { return None };
        if k.kind == KeyEventKind::Release {
            continue;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        match k.code {
            KeyCode::Char(c) if !(ctrl || alt) || alt_gr(k) => {
                broken_line |= text.ends_with('\n');
                text.push(c);
            }
            KeyCode::Enter if !(ctrl || alt) => text.push('\n'),
            KeyCode::Tab if k.modifiers.is_empty() => text.push('\t'),
            _ => return None,
        }
    }
    let one_line = !text.ends_with('\n');
    let long_line = text.chars().count() >= PASTE_MIN_CHARS && one_line;
    let held_key = text.chars().all(|c| text.starts_with(c));
    let short_paste = letters_are_commands && one_line && !held_key;
    (broken_line || long_line || short_paste).then_some(text)
}

impl App {
    /// Keys read together on Windows: a paste is taken whole (`paste_from_burst`), anything
    /// else is handed on one event at a time.
    pub(super) fn on_burst(&mut self, burst: Vec<Event>) {
        // The mouse moving during a paste isn't part of it.
        let (keys, rest): (Vec<Event>, Vec<Event>) = burst
            .iter()
            .cloned()
            .partition(|ev| matches!(ev, Event::Key(_)));
        match paste_from_burst(&keys, self.files_has_the_keys()) {
            Some(text) => {
                self.dirty = true;
                self.last_input = Instant::now();
                self.on_paste(text);
                rest.into_iter().for_each(|ev| self.on_event(ev));
            }
            None => burst.into_iter().for_each(|ev| self.on_event(ev)),
        }
    }

    /// Files has the keys with nothing over it: its letters run commands, and a paste has a
    /// home there (`paste_into_files`). Other views keep a burst as keys.
    fn files_has_the_keys(&self) -> bool {
        self.view_has_keys()
            && matches!(self.mode, Mode::Normal)
            && matches!(self.view, Some(View::Files(_)))
    }

    pub(super) fn on_event(&mut self, ev: Event) {
        self.dirty = true;
        if matches!(&ev, Event::Key(k) if k.kind != KeyEventKind::Release) || matches!(&ev, Event::Paste(_)) {
            let idle = self.last_input.elapsed();
            self.last_input = Instant::now();
            // The key that brings you back opens the summary and does nothing else.
            let after = Duration::from_secs(u64::from(self.cfg.away_after_minutes) * 60);
            if self.came_back((idle >= after).then_some(idle)) {
                return;
            }
            self.still_here();
        }
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => self.on_key(k),
            Event::Paste(s) => self.on_paste(s),
            Event::FocusGained => {
                self.window_focused = true;
                self.mark_looked_pane_seen();
                self.came_back(None);
            }
            Event::FocusLost => {
                self.window_focused = false;
                self.left();
            }
            Event::Mouse(m) => self.on_mouse(m),
            _ => {}
        }
    }

    pub(super) fn on_paste(&mut self, s: String) {
        if matches!(self.mode, Mode::Secret { .. }) {
            self.paste_into_secret(&s);
            return;
        }
        if self.paste_into_files(&s) || self.paste_into_references(&s) {
            return;
        }
        // Another view with the keys has no text box: the pane behind is not what you were
        // looking at, and an empty paste would start an image paste there.
        if self.view_has_keys() && matches!(self.mode, Mode::Normal) {
            self.notify(
                "the side panel has the keys: Esc closes it, or click a pane to paste there".into(),
                false,
            );
            return;
        }
        match &mut self.mode {
            Mode::Copy(c) => {
                if let Some(input) = &mut c.input {
                    input.push_str(s.lines().next().unwrap_or(""));
                }
            }
            Mode::ScreenPane(np) => np.task.push_str(&s.replace("\r\n", "\n")),
            Mode::Prompt { input, .. } | Mode::Worktrees { query: input, .. } => {
                input.push_str(s.lines().next().unwrap_or(""));
            }
            // The app's own text boxes take the paste, not the pane behind them.
            Mode::Find(v) => v.query.push_str(s.lines().next().unwrap_or("")),
            Mode::FindSessions(v) => App::session_find_paste(v, &s),
            Mode::GoTo { query, .. } => query.push_str(s.lines().next().unwrap_or("").trim()),
            Mode::KeyMap(km) if km.view == screen::KeyView::Search && km.step.is_none() => {
                themes::append_query(&mut km.query, s.lines().next().unwrap_or(""));
                km.sel = 0;
            }
            Mode::Compose(c) => c.text.push_str(&s.replace("\r\n", "\n")),
            Mode::Confirm(c) if matches!(c.act, menu::Act::OverrideCheck(..)) => {
                if let menu::Act::OverrideCheck(_, reason, _) = &mut c.act {
                    screen::append_reason(reason, &s);
                }
            }
            // A pasted "2" must not count as a choice: the approval takes no paste.
            Mode::Approve(_) => {}
            Mode::ProjectCheck(d) => screen::check_settings::paste_into_draft(d, &s),
            Mode::ScreenSettings(_)
                if self.screen.check_page.as_ref().is_some_and(|d| d.editing) =>
            {
                if let Some(d) = &mut self.screen.check_page {
                    screen::check_settings::paste_into_draft(d, &s);
                }
            }
            Mode::Themes {
                query,
                sel,
                saving: false,
            } => {
                themes::append_query(query, s.lines().next().unwrap_or(""));
                *sel = 0;
            }
            Mode::Themes { saving: true, .. } => {}
            Mode::Branch(v) => v.query.push_str(s.lines().next().unwrap_or("").trim()),
            // The Add Machine input takes a pasted `user@host`; while a check or the result is
            // shown there is no text box, and the paste is dropped, not sent to the pane behind.
            Mode::Machines(v) => {
                let line = s.lines().next().unwrap_or("").trim();
                match &mut v.step {
                    screen::machines::MachineStep::Browse => {
                        v.query.push_str(line);
                        (v.in_list, v.host_sel, v.notice) = (false, 0, None);
                    }
                    screen::machines::MachineStep::Name { name, error, .. } => {
                        name.push_str(line);
                        *error = None;
                    }
                    _ => {}
                }
            }
            Mode::Clone(v) => v.type_text(s.trim()),
            Mode::Finder(fd) => {
                fd.q.push_str(s.lines().next().unwrap_or("").trim());
                fd.sel = 0;
                fd.refresh();
            }
            Mode::ScreenSettings(v) if v.editing.is_some() => {
                if let Some(e) = &mut v.editing {
                    e.push_str(s.lines().next().unwrap_or(""));
                }
            }
            _ if s.is_empty() => self.paste_image(),
            _ => {
                let Some(term) = self.typing_to() else { return };
                let bracketed = self
                    .parsers
                    .get(&term)
                    .is_some_and(|p| p.screen().bracketed_paste());
                let body = s.replace("\r\n", "\r").replace('\n', "\r");
                let data = if bracketed {
                    format!("\x1b[200~{body}\x1b[201~")
                } else {
                    body.clone()
                };
                if let Some(p) = self.parsers.get_mut(&term) {
                    p.screen_mut().set_scrollback(0);
                }
                self.send_input(term, data.into_bytes());
                // Each pane of a broadcasting tab gets the paste the way it takes one.
                for peer in self.broadcast_peers(term) {
                    let bracketed = self.parsers.get(&peer).is_some_and(|p| p.screen().bracketed_paste());
                    let data = if bracketed { format!("\x1b[200~{body}\x1b[201~") } else { body.clone() };
                    self.send_input(peer, data.into_bytes());
                }
            }
        }
    }

    pub(super) fn on_key(&mut self, k: KeyEvent) {
        self.handle_key(k);
        self.keep_shortcut_mode();
    }

    /// Shortcut mode stays until you leave it: an action that opened a
    /// popup hands it the keys, and when the popup closes the mode is back.
    pub(super) fn keep_shortcut_mode(&mut self) {
        match self.mode {
            Mode::Prefix { .. } => self.shortcut_held = true,
            // A view still open has the keys; the mode comes back once it closes.
            Mode::Normal if self.shortcut_held && self.view.is_none() => {
                self.mode = Mode::Prefix {
                    since: Instant::now(),
                    acted: true,
                }
            }
            _ => {}
        }
    }

    /// Going into a pane ends shortcut mode: you go there to type, and a letter
    /// meant for the new shell or agent must not run an action instead. An open side panel is
    /// set aside, as a click into a pane does, so the next key reaches the pane, not the panel.
    pub(super) fn leave_shortcut_mode(&mut self) {
        self.mode = Mode::Normal;
        self.shortcut_held = false;
        self.view_set_aside = self.view_kind();
    }

    /// A key that does nothing in shortcut mode says why, in a toast: someone who
    /// thinks they are typing sees where their keys went. Once per `DEAD_KEY_HINT_EVERY`, and
    /// never over a toast still showing, so mashing keys doesn't keep it up or hide news.
    fn hint_dead_key(&mut self) {
        let due = self
            .dead_key_hint
            .is_none_or(|at| at.elapsed() >= DEAD_KEY_HINT_EVERY);
        let showing = self.notice.as_ref().is_some_and(|(_, at, err)| {
            at.elapsed()
                < screen::toast_hold(*err, self.notice_term.is_some(), self.toast_restart())
        });
        if !due || showing {
            return;
        }
        self.dead_key_hint = Some(Instant::now());
        // Not `notify`: a hint about keys is not news for the notification history.
        self.notice = Some((DEAD_KEY_HINT.to_string(), Instant::now(), false));
        (
            self.notice_term,
            self.notice_restart,
            self.notice_card,
            self.notice_hint,
        ) = (None, false, None, true);
        self.dirty = true;
    }

    /// Which kind of view is open, to tell whether an action opened one.
    pub(super) fn view_kind(&self) -> Option<std::mem::Discriminant<View>> {
        self.view.as_ref().map(std::mem::discriminant)
    }

    /// The open view has the keys, unless a click into a pane set it aside.
    /// Ctrl+A is both the prefix and select-all: a file being edited gets it, and the prefix is
    /// still on Ctrl+Space (or Esc out of the editor first).
    fn editor_takes(&self, k: &KeyEvent) -> bool {
        k.modifiers == KeyModifiers::CONTROL
            && k.code == KeyCode::Char('a')
            && self.view_has_keys()
            && matches!(&self.view, Some(View::Files(v)) if v.edit.is_some())
    }

    pub(super) fn view_has_keys(&self) -> bool {
        self.view.is_some() && self.view_set_aside != self.view_kind()
    }

    /// Open `v` in the side sheet with the keys, whatever was set aside before: every new view
    /// (Files, Changes, Branch, a check, both diffs) opens through here.
    pub(super) fn show_view(&mut self, v: View) {
        self.view_set_aside = None;
        self.view_opened += 1;
        self.view = Some(v);
    }

    fn handle_key(&mut self, k: KeyEvent) {
        self.screen_fresh();
        let spec = KeySpec::from_event(&k);
        if k.code == KeyCode::Esc && !matches!(self.mode, Mode::Copy(_)) {
            self.dismiss_notice();
        }
        // Esc puts the toast away and goes no further: it was meant for the toast, not for the agent.
        if k.code == KeyCode::Esc && self.toast_dismiss() {
            return;
        }
        // Esc while a pane is dragged by its title: it stays where it was.
        if k.code == KeyCode::Esc && matches!(self.screen.drag, Some(screen::Drag::Pane { .. })) {
            self.screen.drag = None;
            self.dirty = true;
            return;
        }
        // Without its daemon the window has nothing to type into: only the service's own keys work.
        if self.service != screen::Service::Up {
            self.on_service_key(&k);
            return;
        }
        if self.splash {
            self.on_hy_splash_key(&k);
            return;
        }
        if let Mode::Copy(c) = &mut self.mode {
            // Tab / Shift+Tab: keep this pane's selection and go on to the next pane of the
            // split, the same search there; y copies them all.
            if matches!(k.code, KeyCode::Tab | KeyCode::BackTab) && c.input.is_none() {
                let (term, query) = (c.term, c.query.clone());
                let picked = c
                    .anchor
                    .is_some()
                    .then(|| c.selected_text())
                    .filter(|s| !s.trim().is_empty());
                let panes: Vec<ClientTerm> = self
                    .screen
                    .tabs
                    .get(self.screen.tab)
                    .map(|t| t.leaves())
                    .unwrap_or_default();
                if panes.len() > 1
                    && let Some(i) = panes.iter().position(|p| *p == term)
                {
                    if let Some(text) = picked {
                        self.copy_set.retain(|(p, _)| *p != term);
                        self.copy_set.push((term, text));
                    }
                    let n = panes.len();
                    let next = panes[if k.code == KeyCode::Tab {
                        (i + 1) % n
                    } else {
                        (i + n - 1) % n
                    }];
                    if self.enter_copy(next)
                        && let Mode::Copy(c) = &mut self.mode
                    {
                        c.query = query;
                        c.search_next();
                        c.message = Some(format!(
                            "{} kept · Tab next pane · y copy all",
                            self.copy_set.len()
                        ));
                    }
                }
                return;
            }
            let term = c.term;
            match c.key(&k) {
                copy::Outcome::Stay => {}
                copy::Outcome::Exit => {
                    self.copy_set.clear();
                    self.mode = Mode::Normal;
                }
                copy::Outcome::Yank(text) => {
                    self.copy_term = Some(term);
                    self.yank(text);
                }
            }
            return;
        }
        match self.mode.clone() {
            Mode::Normal => {
                if self.keymap.is_prefix(&spec) && !self.editor_takes(&k) {
                    self.mode = Mode::Prefix {
                        since: Instant::now(),
                        acted: false,
                    };
                } else if is_find_in_pane(&k) {
                    self.act(Action::Search);
                } else if let Some(a) = self.keymap.global.get(&spec).cloned() {
                    self.act(a);
                } else if self.view_has_keys() {
                    self.on_view_key(&k);
                } else if self.on_stopped_key(&k) || self.scroll_key(&k) {
                } else {
                    self.forward_key(&k);
                }
            }
            Mode::Finder(fd) => self.on_finder_key(*fd, &k),
            Mode::ScreenPane(np) => self.on_hy_pane_key(np, &k),
            Mode::ScreenSettings(_) => self.screen_settings_key(&k),
            Mode::Themes { query, sel, saving } => self.on_theme_key(query, sel, saving, &k),
            Mode::Spinners(_) => self.on_spinner_key(&k),
            Mode::Side => self.on_side_key(&k),
            Mode::ScreenMenu(m) => self.on_hy_menu_key(*m, &k),
            Mode::Find(v) => self.on_find_key(*v, &k),
            Mode::FindSessions(v) => self.on_session_find_key(*v, &k),
            Mode::Branch(v) => self.on_branch_key(*v, &k),
            Mode::Usage => self.on_usage_key(&k),
            Mode::StatusLog { term, top } => self.on_status_log_key(term, top, &k),
            Mode::Away { .. } => self.on_away_key(&k),
            Mode::MachineInfo(v) => self.on_machine_info_key(*v, &k),
            Mode::Report(v) => self.on_report_key(*v, &k),
            Mode::Helper(v) => self.on_helper_key(*v, &k),
            Mode::Clone(v) => self.on_clone_key(*v, &k),
            Mode::Specialists(v) => self.on_specialists_key(*v, &k),
            Mode::History { sel } => self.on_history_key(sel, &k),
            Mode::Tidy(v) => self.on_tidy_key(*v, &k),
            Mode::Kept(v) => self.on_kept_key(*v, &k),
            Mode::Resume(v) => self.on_resume_key(*v, &k),
            Mode::Import(v) => self.on_import_key(*v, &k),
            Mode::Machines(v) => self.on_machines_key(*v, &k),
            Mode::GoTo { query, sel } => self.on_goto_key(query, sel, &k),
            Mode::Compose(c) => self.on_compose_key(*c, &k),
            Mode::Helpers { term, side } => self.on_helpers_key(term, side, &k),
            Mode::ChatHelpers { chat, side } => self.on_chat_helpers_key(chat, side, &k),
            Mode::Secret { term, .. } => self.on_secret_key(term, &k),
            Mode::Confirm(c) if matches!(c.act, crate::client::menu::Act::OverrideCheck(..)) => {
                self.on_override_key(*c, &k)
            }
            Mode::Approve(a) => self.on_approve_key(*a, &k),
            Mode::ProjectCheck(d) => self.on_project_check_key(*d, &k),
            // Enter keeps the folder: a stray Enter right after closing must not remove it.
            Mode::Confirm(c)
                if k.code == KeyCode::Enter
                    && matches!(c.act, crate::client::menu::Act::RemoveKept(_) | crate::client::menu::Act::RemoveSkill(..)) =>
            {
                self.mode = Mode::Normal;
                self.confirm_done(None);
            }
            Mode::Confirm(c) => match k.code {
                KeyCode::Enter | KeyCode::Char('y') => {
                    self.mode = Mode::Normal;
                    self.confirm_done(Some(c.act));
                }
                KeyCode::Char(ch) if ch == c.key => {
                    self.mode = Mode::Normal;
                    self.confirm_done(Some(c.act));
                }
                // Closing: x (as you asked to close) or Delete says yes too.
                KeyCode::Char('x') | KeyCode::Delete
                    if matches!(
                        c.act,
                        crate::client::menu::Act::End(_)
                            | crate::client::menu::Act::CloseProject(_)
                    ) =>
                {
                    self.mode = Mode::Normal;
                    self.confirm_done(Some(c.act));
                }
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('q') => {
                    self.mode = Mode::Normal;
                    self.confirm_done(None);
                }
                _ => self.mode = Mode::Confirm(c),
            },
            Mode::Prefix { since, acted } => {
                // Esc or the leader again: back to typing.
                if k.code == KeyCode::Esc || self.keymap.is_prefix(&spec) {
                    self.mode = Mode::Normal;
                    self.shortcut_held = false;
                    return;
                }
                if let Some(a) = self.keymap.prefixed.get(&spec).cloned() {
                    let (opened_before, had_keys) = (self.view_opened, self.view_has_keys());
                    self.mode = Mode::Normal;
                    self.act(a);
                    // A view it opened (Changes, Files, a check) takes the keys, as a popup
                    // does: its own k, arrows and Esc must not run leader actions. Closing it
                    // returns to shortcut mode (`keep_shortcut_mode`).
                    let opened =
                        self.view_has_keys() && (self.view_opened != opened_before || !had_keys);
                    // Nothing opened: the mode holds, the key map stays away. A pane it
                    // started ended the mode (`leave_shortcut_mode`).
                    if self.mode == Mode::Normal && !opened && self.shortcut_held {
                        self.mode = Mode::Prefix { since, acted: true };
                    }
                } else if !acted
                    && self.keymap_shown(since)
                    && let KeyCode::Char(c) = k.code
                {
                    // The key map is up and this key does nothing: it starts a search.
                    self.mode = Mode::KeyMap(Box::new(screen::KeyMap {
                        query: c.to_string(),
                        ..screen::KeyMap::new(screen::KeyView::Search, None)
                    }));
                } else if !matches!(k.code, KeyCode::Modifier(_)) {
                    self.hint_dead_key();
                }
            }
            Mode::KeyMap(km) => self.on_keymap_key(*km, &k),
            Mode::Actions { sel } => self.on_actions_key(sel, &k),
            Mode::Updates => self.on_updates_key(&k),
            Mode::RenameTab(nt) => self.on_rename_tab_key(*nt, &k),
            Mode::Worktrees {
                ws,
                cmd,
                items,
                branches,
                mut query,
                mut sel,
            } => {
                let rows = self.worktree_rows(items.as_deref(), branches.as_deref(), &query);
                let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                match k.code {
                    KeyCode::Esc => {
                        self.mode = Mode::Normal;
                        return;
                    }
                    KeyCode::Enter => {
                        self.mode = Mode::Normal;
                        match rows.get(sel) {
                            Some(WtRow::Existing(w)) => self.open_worktree(w, cmd),
                            Some(WtRow::Off(w)) => {
                                let main = items.iter().flatten().find(|i| i.main).map(|i| i.path.clone());
                                self.worktree_off(w, main, cmd);
                            }
                            Some(WtRow::Branch(branch)) => {
                                self.leave_shortcut_mode();
                                self.notify(format!("adding a worktree on {branch}…"), false);
                                self.cmd(Command::NewWorktree {
                                    ws,
                                    branch: branch.clone(),
                                    base: None,
                                    cmd,
                                    split: None,
                                    from: None,
                                    agent: None,
                                    prompt: None,
                                });
                            }
                            Some(WtRow::Create(text)) => {
                                let mut words = text.split_whitespace();
                                if let Some(branch) = words.next().map(str::to_string) {
                                    let base = words.next().map(str::to_string);
                                    self.leave_shortcut_mode();
                                    self.notify(format!("creating worktree {branch}…"), false);
                                    self.cmd(Command::NewWorktree {
                                        ws,
                                        branch,
                                        base,
                                        cmd,
                                        split: None,
                                        from: None,
                                        agent: None,
                                        prompt: None,
                                    });
                                }
                            }
                            None => {}
                        }
                        return;
                    }
                    KeyCode::Down | KeyCode::Tab => {
                        sel = (sel + 1).min(rows.len().saturating_sub(1))
                    }
                    KeyCode::Char('n') if ctrl => sel = (sel + 1).min(rows.len().saturating_sub(1)),
                    KeyCode::Up | KeyCode::BackTab => sel = sel.saturating_sub(1),
                    KeyCode::Char('p') if ctrl => sel = sel.saturating_sub(1),
                    KeyCode::Backspace => {
                        query.pop();
                        sel = 0;
                    }
                    KeyCode::Char(c) if !ctrl => {
                        query.push(c);
                        sel = 0;
                    }
                    _ => {}
                }
                self.mode = Mode::Worktrees {
                    ws,
                    cmd,
                    items,
                    branches,
                    query,
                    sel,
                };
            }
            Mode::Prompt { kind, mut input } => {
                if kind.is_confirm() {
                    self.mode = Mode::Normal;
                    let yes = matches!(
                        k.code,
                        KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter
                    );
                    let force = matches!(k.code, KeyCode::Char('f') | KeyCode::Char('F'));
                    match kind {
                        PromptKind::ConfirmCloseWorkspace(ws) if yes => {
                            self.cmd_on(self.focus_machine(), Command::CloseWorkspace { ws })
                        }
                        PromptKind::ConfirmKillServer if yes => {
                            self.server_stop_asked = true;
                            self.cmd(Command::KillServer { forget: false })
                        }
                        PromptKind::ConfirmRemoveWorktree(ws) if yes || force => {
                            self.notify("removing worktree…".into(), false);
                            self.cmd(Command::RemoveWorktree {
                                ws,
                                force,
                                delete_branch: false,
                            });
                        }
                        _ => {}
                    }
                    return;
                }
                match k.code {
                    KeyCode::Esc => self.mode = Mode::Normal,
                    KeyCode::Enter => {
                        self.mode = Mode::Normal;
                        self.submit_prompt(kind, input);
                    }
                    KeyCode::Backspace => {
                        input.pop();
                        self.mode = Mode::Prompt { kind, input };
                    }
                    KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                        self.mode = Mode::Prompt {
                            kind,
                            input: String::new(),
                        };
                    }
                    KeyCode::Char(c) => {
                        input.push(c);
                        self.mode = Mode::Prompt { kind, input };
                    }
                    _ => self.mode = Mode::Prompt { kind, input },
                }
            }
            Mode::Copy(_) => unreachable!("handled above"),
        }
    }

    pub(super) fn forward_key(&mut self, k: &KeyEvent) {
        let Some(term) = self.typing_to() else { return };
        let app_cursor = self
            .parsers
            .get(&term)
            .is_some_and(|p| p.screen().application_cursor());
        let win32 = cfg!(windows)
            && self.term_info(term).is_some_and(|t| t.win32_input)
            && keys::wants_win32(k);
        let data = match win32.then(|| keys::encode_win32(k)).flatten() {
            Some(d) => d,
            None => keys::encode(k, app_cursor),
        };
        if data.is_empty() {
            return;
        }
        if let Some(p) = self.parsers.get_mut(&term) {
            p.screen_mut().set_scrollback(0);
        }
        // Typing goes to the prompt at the bottom; the agent scrolls there itself.
        self.paged_up.remove(&term);
        if keys::is_image_paste_key(k)
            && remote_image::is_remote(term)
            && self.term_info(term).is_some_and(|t| t.agent.is_some())
        {
            self.image_key_to_machine(term, data);
            return;
        }
        for peer in self.broadcast_peers(term) {
            self.send_input(peer, data.clone());
        }
        self.send_input(term, data);
    }

    /// Shift+PageUp / PageDown (and Shift+Up / Down a line) scroll the history, like any
    /// terminal; full-screen programs get the keys themselves.
    pub(super) fn scroll_key(&mut self, k: &KeyEvent) -> bool {
        let Some(term) = self.focused() else {
            return false;
        };
        let Some(p) = self.parsers.get(&term) else {
            return false;
        };
        if p.screen().alternate_screen() {
            return false;
        }
        let agent = self.term_info(term).is_some_and(|t| t.agent.is_some());
        let has_history = self.history(term).1 > 0;
        if agent && !has_history && matches!(k.code, KeyCode::PageUp | KeyCode::PageDown) {
            return false;
        }
        let Some(p) = self.parsers.get(&term) else {
            return false;
        };
        let s = p.screen();
        let at_prompt = s.mouse_protocol_mode() == vt100::MouseProtocolMode::None
            && (!s.application_cursor() || s.bracketed_paste());
        if k.modifiers.is_empty()
            && at_prompt
            && matches!(k.code, KeyCode::PageUp | KeyCode::PageDown)
        {
            let page = s.size().0.saturating_sub(1).max(1) as i32;
            self.scroll_by(
                term,
                if k.code == KeyCode::PageUp {
                    page
                } else {
                    -page
                },
            );
            return true;
        }
        if !k.modifiers.contains(KeyModifiers::SHIFT) {
            return false;
        }
        let page = (p.screen().size().0 / 2).max(1) as i32;
        let d = match k.code {
            KeyCode::PageUp => page,
            KeyCode::PageDown => -page,
            KeyCode::Up if k.modifiers.contains(KeyModifiers::CONTROL) => 1,
            KeyCode::Down if k.modifiers.contains(KeyModifiers::CONTROL) => -1,
            _ => return false,
        };
        self.scroll_by(term, d);
        true
    }

    /// The pane under `pos` and the cell inside it.
    pub(super) fn pane_cell(&self, pos: Position) -> Option<(ClientTerm, u16, u16)> {
        let (term, r) = self.panes.iter().find(|(_, r)| r.contains(pos))?;
        Some((*term, pos.y - r.y, pos.x - r.x))
    }

    pub(super) fn on_mouse(&mut self, m: MouseEvent) {
        let pos = Position::new(m.column, m.row);
        // A click leaves shortcut mode for good, not just the popup it lands in.
        if matches!(m.kind, MouseEventKind::Down(_)) {
            self.shortcut_held = false;
        }
        // A selection drag in Files whose release never came (let go outside the window) is
        // over once the mouse moves with no button held, or presses somewhere else; here,
        // before panes and popups take the event.
        let elsewhere =
            matches!(m.kind, MouseEventKind::Down(_)) && !self.screen.preview_rect.contains(pos);
        if (m.kind == MouseEventKind::Moved || elsewhere)
            && let Some(View::Files(v)) = &mut self.view
        {
            v.dragging = false;
        }
        // A click into a pane gives it the keys and leaves the open view beside it; a click in
        // the side sheet gives them back to the view.
        if m.kind == MouseEventKind::Down(MouseButton::Left) && self.view.is_some() {
            if self.screen.sheet_rect.contains(pos) {
                self.view_set_aside = None;
            } else if self.pane_frames.iter().any(|(_, r)| r.contains(pos)) {
                self.view_set_aside = self.view_kind();
            }
        }
        self.screen_fresh();
        // Ctrl+click opens a link; double-click copies a word (or a path, or a link).
        let on_toast = self.screen.toast_rect.contains(pos) || self.screen.toast_box.contains(pos);
        if m.kind == MouseEventKind::Down(MouseButton::Left)
            && !self.splash
            && !on_toast
            && matches!(self.mode, Mode::Normal)
            && !self.screen.sheet_rect.contains(pos)
            && let Some((term, row, col)) = self.pane_cell(pos)
        {
            let screen_has_mouse = self.parsers.get(&term).is_some_and(|p| {
                p.screen().mouse_protocol_mode() != vt100::MouseProtocolMode::None
            });
            if m.modifiers.contains(KeyModifiers::CONTROL)
                && let Some(url) = self
                    .parsers
                    .get(&term)
                    .and_then(|p| pick::url_at(p.screen(), row, col))
            {
                self.open_link(url);
                return;
            }
            if m.modifiers.contains(KeyModifiers::CONTROL)
                && let Some((p, line)) = self
                    .parsers
                    .get(&term)
                    .and_then(|p| pick::path_at(p.screen(), row, col))
            {
                self.open_path_from(term, &p, line);
                return;
            }
            let double = self.pane_click.is_some_and(|(p, at)| {
                at.elapsed() < DOUBLE_CLICK && p.y == pos.y && p.x.abs_diff(pos.x) <= 1
            });
            self.pane_click = Some((pos, Instant::now()));
            if double
                && !screen_has_mouse
                && let Some(word) = self
                    .parsers
                    .get(&term)
                    .and_then(|p| pick::word_at(p.screen(), row, col))
            {
                self.pane_click = None;
                self.drag = None;
                copy::to_clipboard(&word);
                self.notify(format!("copied {}", render::truncate(&word, 60)), false);
                return;
            }
        }
        // Programs that ask for the mouse (Claude Code's full-screen view, vim, lazygit,
        // htop, …) get it, like in any terminal: clicks, wheel, drags. Shift keeps it for
        // the app (select text); right-click stays the app's menu.
        if self.screen.drag.is_none()
            && !self.splash
            && !on_toast
            && matches!(self.mode, Mode::Normal)
            && !self.screen.sheet_rect.contains(pos)
            && !m.modifiers.contains(KeyModifiers::SHIFT)
            && let Some((term, inner)) = self.panes.iter().find(|(_, r)| r.contains(pos)).copied()
            && (self.screen.right_clicks.contains(&term)
                || !matches!(m.kind, MouseEventKind::Down(MouseButton::Right) | MouseEventKind::Up(MouseButton::Right) | MouseEventKind::Drag(MouseButton::Right)))
            // Full-screen programs own their scrolling. On a normal screen, use the app history
            // while it exists; pass the wheel to a mouse-aware program when that history is empty.
            && (!matches!(m.kind, MouseEventKind::ScrollUp | MouseEventKind::ScrollDown)
                || self.parsers.get(&term).is_some_and(|p| p.screen().alternate_screen())
                || self.history(term).1 == 0)
            // Scrolled back, the program's screen is not the one on view: a click there would land
            // on the wrong cell, so it is not sent. The click is the app's (focus, selection).
            && self.parsers.get(&term).is_some_and(|p| p.screen().scrollback() == 0)
            && let Some(bytes) = self.parsers.get(&term).and_then(|p| keys::mouse_bytes(p.screen(), &m, pos.x - inner.x, pos.y - inner.y))
        {
            if m.kind == MouseEventKind::Moved && self.hover != Some(pos) {
                self.hover = Some(pos);
                self.dirty = true;
            }
            if matches!(m.kind, MouseEventKind::Down(_)) && Some(term) != self.focused() {
                self.cmd_on(term.machine, Command::FocusPane { term: term.term });
            }
            if !bytes.is_empty() {
                self.send_input(term, bytes);
            }
            return;
        }
        // Dragging the sidebar edge or the split divider.
        if let Some(d) = self.screen.drag {
            match m.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    match d {
                        screen::Drag::Side => {
                            let side = self.screen.side_rect;
                            let w = if self.cfg.ui.sidebar_position == "right" {
                                side.right().saturating_sub(m.column)
                            } else {
                                m.column.saturating_sub(side.x)
                            };
                            self.screen.saved.side_w =
                                Some(w.clamp(screen::SIDE_MIN, screen::SIDE_MAX));
                        }
                        screen::Drag::Sheet => {
                            let right = self.screen.sheet_rect.right();
                            self.set_sheet_w(right.saturating_sub(m.column));
                        }
                        screen::Drag::Scroll(term) => {
                            if let Some((t, r, total)) = self.screen.bar
                                && t == term
                            {
                                let from_bottom = r.bottom().saturating_sub(m.row + 1) as usize;
                                let v = (from_bottom * total) / r.height.max(1) as usize;
                                self.scroll_to(term, v.min(total));
                            }
                        }
                        screen::Drag::Pane { from, .. } => {
                            self.screen.drag = Some(screen::Drag::Pane {
                                from,
                                over: self.swap_target(from, pos),
                                at: pos,
                            });
                        }
                        screen::Drag::Divider(i) => {
                            if let Some((r, horizontal, path)) =
                                self.screen.dividers.get(i).cloned()
                            {
                                // The line is the first pane's last column: put it under the
                                // pointer.
                                let f = if horizontal {
                                    (m.column + 1).saturating_sub(r.x) as f32
                                        / r.width.max(1) as f32
                                } else {
                                    (m.row + 1).saturating_sub(r.y) as f32 / r.height.max(1) as f32
                                };
                                let tab = self.screen.tab;
                                if let Some(tab) = self.screen.tabs.get_mut(tab) {
                                    tab.layout.set_ratio(&path, f);
                                }
                            }
                        }
                    }
                    self.dirty = true;
                    return;
                }
                MouseEventKind::Up(_) => {
                    // A pane let go on another of its tab: they trade places. Anywhere else
                    // (itself, the sidebar, outside the panes) nothing moves.
                    if let screen::Drag::Pane { from, .. } = d {
                        self.screen.drag = None;
                        if let Some(to) = self.swap_target(from, pos) {
                            self.swap_panes(from, to);
                        }
                        self.dirty = true;
                        return;
                    }
                    self.screen.drag = None;
                        self.screen.save();
                    self.dirty = true;
                    return;
                }
                _ => {}
            }
        }
        // Some terminals only report the release of a right click: open on whichever comes
        // first.
        let right_click = match m.kind {
            MouseEventKind::Down(MouseButton::Right) => {
                self.right_down = Some(Instant::now());
                true
            }
            MouseEventKind::Up(MouseButton::Right) => !self
                .right_down
                .take()
                .is_some_and(|at| at.elapsed() < Duration::from_millis(600)),
            _ => false,
        };
        if right_click
            && !self.splash
            && !matches!(self.mode, Mode::ScreenMenu(_) | Mode::Confirm(_))
        {
            let hit = self
                .hits
                .iter()
                .rev()
                .find(|(r, _)| r.contains(pos))
                .map(|(_, h)| *h);
            let at = (m.column, m.row);
            match hit {
                Some(Hit::Screen(
                    screen::ScreenHit::MachineHead(machine)
                    | screen::ScreenHit::FoldMachine(_, machine)
                    | screen::ScreenHit::MachineFix(machine)
                    | screen::ScreenHit::MachinePlus(machine),
                )) => self.menu_for_machine(machine, at),
                Some(Hit::Screen(screen::ScreenHit::ProjectHead(n) | screen::ScreenHit::ProjectPlus(n))) => {
                    if let Some(head) = self.screen.project_heads.get(n).cloned() {
                        self.menu_for_project(head, at);
                    }
                }
                Some(Hit::Screen(screen::ScreenHit::Session(key))) => {
                    if let Some(id) = self.bare_conversation(key) {
                        self.menu_for_conversation(id, at);
                    } else if let Some(term) = self.require_session_term(key) {
                        self.menu_for_session(term, at);
                    }
                }
                _ => {
                    if let Some((term, _)) = self
                        .pane_frames
                        .iter()
                        .find(|(_, r)| r.contains(pos))
                        .copied()
                    {
                        self.menu_for_pane(term, at);
                    }
                }
            }
            self.dirty = true;
            return;
        }
        if m.kind == MouseEventKind::Moved {
            // Moving with no button held: a drag whose release never came (let go outside the
            // window) is over. Left in place it would keep the mouse from the panes.
            if self.screen.drag.is_some() {
                self.screen.drag = None;
                self.screen.save();
            }
            if self.hover != Some(pos) {
                self.hover = Some(pos);
                self.dirty = true;
            }
            self.pointer_for(pos);
            return;
        }
        if self.on_preview_mouse(&m, pos) {
            self.dirty = true;
            return;
        }
        if m.kind == MouseEventKind::Down(MouseButton::Left) {
            let hit = self
                .hits
                .iter()
                .rev()
                .find(|(r, _)| r.contains(pos))
                .map(|(_, h)| *h);
            if let Some(h @ Hit::Screen(hh)) = hit {
                let double = self
                    .last_click
                    .is_some_and(|(prev, at)| prev == h && at.elapsed() < DOUBLE_CLICK);
                self.last_click = Some((h, Instant::now()));
                if matches!(self.mode, Mode::Prefix { .. } | Mode::Side) {
                    // The cursor goes with the keys: left behind, close would act on its row.
                    self.screen_side_leave();
                }
                self.on_hy_hit(hh, double);
                self.dirty = true;
                return;
            }
            // The splash waits for one of its buttons.
            if self.splash {
                return;
            }
            if let Some(h @ Hit::Button(_)) = hit {
                let double = self
                    .last_click
                    .is_some_and(|(prev, at)| prev == h && at.elapsed() < DOUBLE_CLICK);
                self.last_click = Some((h, Instant::now()));
                if matches!(
                    self.mode,
                    Mode::Prefix { .. } | Mode::KeyMap(_) | Mode::Actions { .. }
                ) {
                    self.mode = Mode::Normal;
                }
                if self.on_button(h, double) {
                    self.dirty = true;
                    return;
                }
            }
        }
        if self.on_mouse_select(&m, pos) {
            return;
        }
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if !matches!(self.mode, Mode::Normal) {
                    // The sidebar or a docked panel holds the keys beside the panes, not over
                    // them: a click on a pane takes the keys straight to that pane.
                    let beside = screen::side_focused(self) || screen::sheet_has_keys(self);
                    self.screen_side_leave();
                    if !beside || !self.pane_frames.iter().any(|(_, r)| r.contains(pos)) {
                        return;
                    }
                }
                if let Some((term, _, _)) = self.pane_cell(pos) {
                    self.drag = Some((term, pos));
                }
                // A pane's title (where its own controls aren't): it may be dragged onto another.
                if let Some(from) = self.title_of_shared_pane(pos) {
                    self.screen.drag = Some(screen::Drag::Pane {
                        from,
                        over: None,
                        at: pos,
                    });
                }
                let hit = self
                    .hits
                    .iter()
                    .find(|(r, _)| r.contains(pos))
                    .map(|(_, h)| *h);
                match hit {
                    Some(Hit::Pane(term)) => {
                        self.cmd_on(term.machine, Command::FocusPane { term: term.term })
                    }
                    Some(Hit::Button(_) | Hit::Screen(_)) => {}
                    None => {
                        if let Some((term, _)) =
                            self.pane_frames.iter().find(|(_, r)| r.contains(pos))
                            && Some(*term) != self.focused()
                        {
                            self.cmd_on(term.machine, Command::FocusPane { term: term.term });
                        }
                    }
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let up = m.kind == MouseEventKind::ScrollUp;
                if matches!(self.mode, Mode::KeyMap(_) | Mode::Actions { .. }) {
                    self.on_key(KeyEvent::new(
                        if up { KeyCode::Up } else { KeyCode::Down },
                        KeyModifiers::NONE,
                    ));
                    self.dirty = true;
                    return;
                }
                let sheet_hit = self
                    .hits
                    .iter()
                    .rev()
                    .find(|(r, _)| r.contains(pos))
                    .map(|(_, h)| *h);
                if matches!(self.mode, Mode::ScreenSettings(_))
                    && matches!(
                        sheet_hit,
                        Some(Hit::Screen(
                            screen::ScreenHit::SettingsBody
                                | screen::ScreenHit::SetRow(_)
                                | screen::ScreenHit::SetVal(_, _)
                                | screen::ScreenHit::SetTab(_)
                        ))
                    )
                {
                    self.screen_settings_key(&KeyEvent::new(
                        if up { KeyCode::Up } else { KeyCode::Down },
                        KeyModifiers::NONE,
                    ));
                    self.dirty = true;
                    return;
                }
                if let Mode::Themes { query, sel, saving } = self.mode.clone() {
                    self.on_theme_key(
                        query,
                        sel,
                        saving,
                        &KeyEvent::new(
                            if up { KeyCode::Up } else { KeyCode::Down },
                            KeyModifiers::NONE,
                        ),
                    );
                    return;
                }
                if matches!(self.mode, Mode::Spinners(_)) {
                    self.on_spinner_key(&KeyEvent::new(
                        if up { KeyCode::Up } else { KeyCode::Down },
                        KeyModifiers::NONE,
                    ));
                    return;
                }
                if self.screen.sheet_rect.contains(pos)
                    && let Some(View::Changes(v)) = &mut self.view
                    && let Some(r) = v.review.as_mut()
                {
                    r.scroll = if up { r.scroll.saturating_sub(WHEEL_ROWS) } else { r.scroll.saturating_add(WHEEL_ROWS) };
                    self.dirty = true;
                    return;
                }
                // The side panel's lists and pages move a row or a line a turn.
                if self.screen.sheet_rect.contains(pos) && matches!(self.view, Some(View::Pulls(_) | View::Skills(_))) {
                    self.on_view_key(&KeyEvent::new(if up { KeyCode::Up } else { KeyCode::Down }, KeyModifiers::NONE));
                    self.dirty = true;
                    return;
                }
                if self.screen.preview_rect.contains(pos)
                    && let Some(View::Files(v)) = &mut self.view
                {
                    let n =
                        v.shown_lines(self.screen.preview_rect.width, &self.theme, &self.cfg.theme);
                    v.scroll = if up {
                        v.scroll.saturating_sub(3)
                    } else {
                        (v.scroll + 3).min(n.saturating_sub(1))
                    };
                    self.dirty = true;
                    return;
                }
                if self.screen.side_rect.contains(pos) {
                    // A turn of the wheel moves the list a session (two rows).
                    let scroll = &mut self.screen.side_scroll;
                    *scroll = if up {
                        scroll.saturating_sub(1)
                    } else {
                        *scroll + 1
                    };
                    self.dirty = true;
                    return;
                }
                let Some((term, _)) = self
                    .pane_frames
                    .iter()
                    .find(|(_, r)| r.contains(pos))
                    .copied()
                else {
                    return;
                };
                let alt = self
                    .parsers
                    .get(&term)
                    .is_some_and(|p| p.screen().alternate_screen());
                let agent = self.term_info(term).is_some_and(|t| t.agent.is_some());
                let no_history = self.history(term).1 == 0;
                if (alt || no_history) && agent && !m.modifiers.contains(KeyModifiers::SHIFT) {
                    // A full-screen view, or a normal-screen agent with no the app history:
                    // arrow keys would walk its prompt history, so page it at most every 150 ms.
                    if self
                        .wheel_page
                        .is_none_or(|at| at.elapsed() >= Duration::from_millis(150))
                    {
                        self.wheel_page = Some(Instant::now());
                        let paged = self.paged_up.entry(term).or_default();
                        *paged = if up {
                            *paged + 1
                        } else {
                            paged.saturating_sub(1)
                        };
                        if *paged == 0 {
                            self.paged_up.remove(&term);
                        }
                        let key: &[u8] = if up { b"\x1b[5~" } else { b"\x1b[6~" };
                        self.send_input(term, key.to_vec());
                    }
                } else if alt {
                    // Full-screen programs scroll themselves: one arrow key per notch.
                    let app_cursor = self
                        .parsers
                        .get(&term)
                        .is_some_and(|p| p.screen().application_cursor());
                    let key: &[u8] = match (up, app_cursor) {
                        (true, true) => b"\x1bOA",
                        (true, false) => b"\x1b[A",
                        (false, true) => b"\x1bOB",
                        (false, false) => b"\x1b[B",
                    };
                    self.send_input(term, key.to_vec());
                } else {
                    self.scroll_by(term, if up { 3 } else { -3 });
                }
            }
            _ => {}
        }
    }

    /// The pane whose title row is at `pos`, when its tab shows it beside others.
    fn title_of_shared_pane(&self, pos: Position) -> Option<ClientTerm> {
        let (term, r) = self.pane_frames.iter().find(|(_, r)| r.contains(pos))?;
        let shared = self.screen.leaf_rects.len() > 1
            && self.screen.leaf_rects.iter().any(|(id, _)| id == term);
        (pos.y == r.y && shared).then_some(*term)
    }

    /// The pane of the tab on screen under `pos` that `from` would trade places with.
    fn swap_target(&self, from: ClientTerm, pos: Position) -> Option<ClientTerm> {
        let (to, _) = self.pane_frames.iter().find(|(_, r)| r.contains(pos))?;
        (*to != from && self.screen.leaf_rects.iter().any(|(id, _)| id == to)).then_some(*to)
    }

    /// The mouse pointer for what's under it: ↔ / ↕ over a line you can drag (in terminals
    /// that take OSC 22: Ghostty, kitty, foot, WezTerm; others keep their arrow).
    pub(super) fn pointer_for(&mut self, pos: Position) {
        let want = match self.hover_hit(pos).map(|(_, h)| *h) {
            Some(Hit::Screen(screen::ScreenHit::Divider(i))) => match self.screen.dividers.get(i) {
                Some((_, true, _)) => "col-resize",
                Some(_) => "row-resize",
                None => "default",
            },
            Some(Hit::Screen(screen::ScreenHit::SideEdge | screen::ScreenHit::SheetEdge)) => {
                "col-resize"
            }
            _ => "default",
        };
        if self.pointer != want {
            self.pointer = want;
            use std::io::Write;
            let _ = write!(std::io::stdout(), "\x1b]22;{want}\x1b\\");
            let _ = std::io::stdout().flush();
        }
    }

    /// Press, drag and release in Files' preview select text, the editor's or the file's: in
    /// the editor a click moves the cursor (Shift+click extends); a double-click takes a word.
    /// True when it took the event.
    fn on_preview_mouse(&mut self, m: &MouseEvent, pos: Position) -> bool {
        let area = self.screen.preview_rect;
        if !matches!(self.mode, Mode::Normal) {
            return false;
        }
        let Some(View::Files(v)) = &mut self.view else {
            return false;
        };
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) if area.contains(pos) => {
                let at = v.text_at(area, pos.x, pos.y);
                let double = v
                    .last_press
                    .is_some_and(|(p, when)| p == at && when.elapsed() < DOUBLE_CLICK);
                v.last_press = (!double).then(|| (at, Instant::now()));
                let word = |text: Option<String>| {
                    let (from, to) = views::word_at(&text.unwrap_or_default(), at.1);
                    ((at.0, from), (at.0, to))
                };
                match v.edit.as_mut() {
                    Some(ed) => {
                        ed.move_to(at, m.modifiers.contains(KeyModifiers::SHIFT));
                        if double {
                            ed.select_word();
                        }
                    }
                    None if double => v.pick = Some(word(v.shown_text(at.0))),
                    None => v.pick = Some((at, at)),
                }
                v.dragging = true;
                true
            }
            MouseEventKind::Drag(MouseButton::Left) if v.dragging => {
                // Past the top or bottom edge, the selection runs on a line, and the text
                // scrolls under the pointer.
                let (mut line, col) = v.text_at(area, pos.x, pos.y);
                if pos.y < area.y {
                    line = line.saturating_sub(1);
                } else if pos.y >= area.bottom() {
                    line += 1;
                }
                // Past the last line: its end, so the drag takes all of it.
                let at = if line >= v.shown_count() {
                    v.end()
                } else {
                    (line, col)
                };
                match v.edit.as_mut() {
                    Some(ed) => ed.move_to(at, true),
                    None => v.pick = v.pick.map(|(from, _)| (from, at)),
                }
                v.show_line(at.0, area.height as usize);
                true
            }
            MouseEventKind::Up(MouseButton::Left) if v.dragging => {
                v.dragging = false;
                true
            }
            _ => false,
        }
    }

    /// Drag to select (enters copy mode), release to copy; clicks and wheel inside copy mode.
    /// Returns true when the event was consumed.
    pub(super) fn on_mouse_select(&mut self, m: &MouseEvent, pos: Position) -> bool {
        match m.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Mode::Copy(c) = &mut self.mode {
                    if let Some((r_term, r)) = self.panes.iter().find(|(t, _)| *t == c.term) {
                        let _ = r_term;
                        // Dragging past the edge scrolls.
                        if pos.y < r.y {
                            c.scroll(-1);
                        } else if pos.y >= r.bottom() {
                            c.scroll(1);
                        }
                        let row = pos.y.min(r.bottom().saturating_sub(1)).max(r.y) - r.y;
                        let col = pos.x.min(r.right().saturating_sub(1)).max(r.x) - r.x;
                        let at = c.at_cell(row, col);
                        if c.anchor.is_none() {
                            c.anchor = Some(c.cur);
                        }
                        c.move_to(at);
                    }
                    return true;
                }
                let Some((term, start)) = self.drag else {
                    return false;
                };
                if start == pos || !matches!(self.mode, Mode::Normal) || !self.enter_copy(term) {
                    return false;
                }
                let Some((_, r)) = self.panes.iter().find(|(t, _)| *t == term).copied() else {
                    return true;
                };
                if let Mode::Copy(c) = &mut self.mode {
                    c.mouse = true;
                    let s = c.at_cell(start.y.saturating_sub(r.y), start.x.saturating_sub(r.x));
                    c.cur = s;
                    c.anchor = Some(s);
                    let row = pos.y.min(r.bottom().saturating_sub(1)).max(r.y) - r.y;
                    let col = pos.x.min(r.right().saturating_sub(1)).max(r.x) - r.x;
                    let at = c.at_cell(row, col);
                    c.move_to(at);
                }
                true
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.drag = None;
                if let Mode::Copy(c) = &self.mode
                    && c.mouse
                {
                    // Alt held on release: the selection as one line, for a wrapped command.
                    let text = if m.modifiers.contains(KeyModifiers::ALT) {
                        c.selected_one_line()
                    } else {
                        c.selected_text()
                    };
                    self.yank(text);
                    return true;
                }
                false
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let Mode::Copy(c) = &mut self.mode else {
                    return false;
                };
                let Some((_, r)) = self.panes.iter().find(|(t, _)| *t == c.term).copied() else {
                    return false;
                };
                if !r.contains(pos) {
                    self.mode = Mode::Normal;
                    return true;
                }
                let at = c.at_cell(pos.y - r.y, pos.x - r.x);
                c.anchor = None;
                c.move_to(at);
                true
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let Mode::Copy(c) = &mut self.mode else {
                    return false;
                };
                c.scroll(if m.kind == MouseEventKind::ScrollUp {
                    -3
                } else {
                    3
                });
                true
            }
            _ => false,
        }
    }

    pub(super) fn scroll_by(&mut self, term: ClientTerm, delta: i32) {
        let Some(p) = self.parsers.get_mut(&term) else {
            return;
        };
        // The parser's own offset: vt100 raises it as output arrives, to keep the view still.
        let cur = p.screen().scrollback() as i32;
        p.screen_mut().set_scrollback((cur + delta).max(0) as usize);
    }

    /// Clicks on chips and buttons. Returns true if handled.
    pub(super) fn on_button(&mut self, hit: Hit, double: bool) -> bool {
        match hit {
            Hit::Button(b) => match b {
                Btn::Answer(term, c) => self.answer(term, c),
                Btn::ViewKey(c) => {
                    let code = match c {
                        '\n' => KeyCode::Enter,
                        c => KeyCode::Char(c),
                    };
                    self.on_view_key(&KeyEvent::new(code, KeyModifiers::NONE));
                }
                Btn::ViewChord(code, mods) => self.on_view_key(&KeyEvent::new(code, mods)),
                Btn::Tick(i) => {
                    self.on_button(Hit::Button(Btn::Row(i)), false);
                    // A folder's box ticks every file in it.
                    let folder = matches!(&self.view, Some(View::Changes(v))
                        if matches!(v.rows().get(i), Some(views::ChangesRow::Dir(..))));
                    let key = if folder { super::changes_more::FOLDER_TICK } else { ' ' };
                    self.on_view_key(&KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));
                }
                Btn::Row(i) => match &mut self.view {
                    Some(View::Changes(v)) => {
                        // A folder's heading chooses its first file.
                        let file = v.rows().into_iter().skip(i).find_map(|row| match row {
                            views::ChangesRow::File(fi, _) => Some(fi),
                            _ => None,
                        });
                        if let (Some(fi), Some(r)) = (file, v.review.as_mut()) {
                            r.sel = fi;
                            r.diff_sel = None;
                            r.scroll = 0;
                        }
                    }
                    // Enter inserts the path and closes the panel; a second click on the same row
                    // must not do that behind a person who only wanted to look at the file.
                    Some(View::Files(v)) => {
                        v.sel = i;
                        v.refresh_preview();
                    }
                    Some(View::Branch(v)) => {
                        v.sel = i;
                        if double {
                            self.on_view_key(&KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                        }
                    }
                    Some(View::References(v)) => {
                        v.sel = i;
                        if double {
                            self.on_view_key(&KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                        }
                    }
                    Some(View::Pulls(v)) => {
                        v.sel = i;
                        if double {
                            self.on_view_key(&KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                        }
                    }
                    Some(View::Skills(v)) => {
                        v.sel = i;
                        if double {
                            self.on_view_key(&KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                        }
                    }
                    Some(View::Both(_) | View::Check(_)) | None => {}
                },
            },
            _ => return false,
        }
        true
    }
}

/// A key that types a character with AltGr (`@ \\ { } [ ] | ~ €` on German, French or Polish
/// layouts). Terminals report AltGr as Ctrl+Alt, so a text field that refuses every Ctrl key
/// would refuse these too; a letter with Ctrl+Alt is still a shortcut.
pub(crate) fn alt_gr(k: &KeyEvent) -> bool {
    matches!(k.code, KeyCode::Char(c) if !c.is_ascii_alphabetic())
        && k.modifiers.contains(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

#[cfg(test)]
mod tests {
    use super::paste_from_burst;
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

    #[test]
    fn altgr_types_a_character_but_ctrl_alt_with_a_letter_stays_a_shortcut() {
        let altgr = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL | KeyModifiers::ALT);
        for c in ['@', '\\', '{', '}', '[', ']', '|', '~', '€', 'ł'] {
            assert!(super::alt_gr(&altgr(c)), "{c}");
        }
        assert!(!super::alt_gr(&altgr('q')));
        assert!(!super::alt_gr(&KeyEvent::new(KeyCode::Char('@'), KeyModifiers::CONTROL)));
    }

    fn keys(s: &str) -> Vec<Event> {
        s.chars()
            .flat_map(|c| {
                let code = match c {
                    '\n' => KeyCode::Enter,
                    c => KeyCode::Char(c),
                };
                let press = KeyEvent::new(code, KeyModifiers::NONE);
                let release = KeyEvent {
                    kind: KeyEventKind::Release,
                    ..press
                };
                [Event::Key(press), Event::Key(release)]
            })
            .collect()
    }

    #[test]
    fn a_pasted_line_break_is_text_not_send() {
        assert_eq!(
            paste_from_burst(&keys("first\nsecond"), false).as_deref(),
            Some("first\nsecond")
        );
        assert_eq!(
            paste_from_burst(&keys("one\ntwo\n"), false).as_deref(),
            Some("one\ntwo\n"),
            "a trailing line break stays in the paste"
        );
        assert_eq!(
            paste_from_burst(&keys("yes\n"), false),
            None,
            "typed ahead and sent: still keys"
        );
        assert_eq!(
            paste_from_burst(&keys("abc"), false),
            None,
            "a few letters: keys do the same"
        );
        assert_eq!(
            paste_from_burst(&keys("https://example.com/a/long/link"), false).as_deref(),
            Some("https://example.com/a/long/link"),
            "one long line at once: pasted whole"
        );
        assert_eq!(
            paste_from_burst(&keys("cargo test --workspace\n"), false),
            None,
            "a long line typed ahead and sent: still keys"
        );
        assert_eq!(super::presses(&keys("ab")), 2, "releases don't count");
        let mut with_ctrl = keys("a\nb");
        with_ctrl.push(Event::Key(KeyEvent::new(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL,
        )));
        assert_eq!(
            paste_from_burst(&with_ctrl, false),
            None,
            "a shortcut in it: keys"
        );
    }

    #[test]
    fn where_letters_are_commands_two_keys_at_once_are_a_paste() {
        assert_eq!(paste_from_burst(&keys("eyo"), true).as_deref(), Some("eyo"));
        assert_eq!(paste_from_burst(&keys("e"), true), None, "one key is a key");
        assert_eq!(
            paste_from_burst(&keys("jjjj"), true),
            None,
            "a held key is keys"
        );
        assert_eq!(
            paste_from_burst(&keys("j\n"), true),
            None,
            "typed ahead and sent: still keys"
        );
        assert_eq!(
            paste_from_burst(&keys("jk\n"), true),
            None,
            "typed ahead and sent: still keys"
        );
        assert_eq!(
            paste_from_burst(&keys("jk\nl"), true).as_deref(),
            Some("jk\nl"),
            "a line break inside: a paste"
        );
    }
}
