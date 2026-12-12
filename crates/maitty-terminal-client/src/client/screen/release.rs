//! The states of an update that show in the window: the toast that says a release is ready, the status-bar chip while
//! it downloads, and the wait for working chats before Maiker restarts. The daemon keeps every chat running through
//! all of it. Docs: UI.md, "Update".

use super::toasts::{Toast, ToastKind};
use super::*;
use crate::client::idle_update::{
    IdleReading, IdleStep, ServiceReport, ServiceRestartReading, ServiceRestartStep, idle_update_step, is_idle_for_update,
    service_restart_step,
};
use std::time::Duration;

/// How long "Updated to" stays on the bar.
const UPDATED_FOR: Duration = Duration::from_secs(4);
const INSTALLS_ON_RESTART: &str = "It installs when you restart, never while an agent is working.";

/// A version as people say it: no leading `v`.
fn plain(version: &str) -> &str {
    version.trim_start_matches('v')
}

impl App {
    /// A newer release was found: one toast with what changed, and when it installs.
    pub(in crate::client) fn announce_update(&mut self, version: &str) {
        let body = match self.update_notes.first() {
            Some(note) => format!("{note} {INSTALLS_ON_RESTART}"),
            None => INSTALLS_ON_RESTART.to_string(),
        };
        self.push_toast(Toast {
            kind: ToastKind::Update,
            term: None,
            title: format!("{} {} is ready", env!("APP_NAME"), plain(version)),
            body,
            at: Instant::now(),
        });
    }

    pub(in crate::client) fn working_chats(&self) -> usize {
        self.snap.terms.values().filter(|t| t.status == Status::Working).count()
    }

    /// Restart was asked for while chats are working: wait for them instead of stopping them.
    pub(in crate::client) fn restart_when_idle(&mut self) {
        self.restart_waiting = true;
        self.dirty = true;
    }

    /// Once a tick: restart when the last working chat finished, or forget the wait when there is nothing to restart onto.
    pub(in crate::client) fn release_tick(&mut self) {
        if !self.restart_waiting {
            return;
        }
        if !self.restart_needed() {
            self.restart_waiting = false;
        } else if self.working_chats() == 0 {
            self.restart_waiting = false;
            self.ask_restart();
        }
        self.dirty = true;
    }

    /// Once a tick: with `[updates] restart_service_when_idle` on, an older service is restarted once
    /// nothing holds it (once for each older version, so a restart that failed is not looped; this
    /// window follows it when it is older too); with `install_when_idle` on, an idle window fetches
    /// a release it found and switches to it.
    pub(in crate::client) fn idle_tick(&mut self) {
        let restarting = self.daemon_restart_requested || self.daemon_restart_reconnect || self.relaunch;
        let statuses: Vec<Status> = self.snap.terms.values().map(|t| t.status).collect();
        let mid_turn = statuses.iter().filter(|s| matches!(s, Status::Working | Status::Blocked)).count();
        if let Some(older) = self.daemon_restartable().then(|| self.snap.daemon_version.clone())
            && self.service_restart_tried.as_ref() != Some(&older)
        {
            let step = service_restart_step(&ServiceRestartReading {
                enabled: self.cfg.updates.restart_service_when_idle,
                restarting,
                // A session started here is one command the daemon answers with the pane in its
                // next snapshot, already counted in `statuses`: the window holds no start of its own.
                starting: false,
                service: Some(ServiceReport {
                    can_restart: self.cfg.restore.enabled || self.snap.terms.is_empty(),
                    active_turns: Some(mid_turn),
                }),
                statuses: Some(&statuses),
            });
            if step == ServiceRestartStep::Restart {
                self.service_restart_tried = Some(older);
                return self.request_daemon_restart(
                    "No agent is working: restarting the service to finish the update. Sessions come back.",
                );
            }
        }
        if !self.cfg.updates.install_when_idle || restarting {
            return;
        }
        let idle = is_idle_for_update(&IdleReading {
            now: Instant::now(),
            last_input: self.last_input,
            window_active: self.window_focused,
            agent_busy: mid_turn > 0,
        });
        match idle_update_step(idle, &self.update_phase()) {
            Some(IdleStep::Download) => self.start_update(),
            // An older service waits for the rule above; this window can switch on its own.
            Some(IdleStep::Install) if self.window_stale() => self.relaunch_window(),
            _ => {}
        }
    }

    /// The window came back on the new version: say so on the bar for a few seconds.
    pub(in crate::client) fn updated_to(&mut self, version: &str) {
        self.updated = Some((plain(version).to_string(), Instant::now()));
        self.dirty = true;
    }
}

/// The status bar's chip for the update, if it has one. It takes the slot of the service's chip, which comes first.
pub(in crate::client) fn release_chip(app: &App, t: &Theme) -> Option<(Vec<crate::client::design::Seg>, Option<ScreenHit>)> {
    let style = |color: Color| Style::default().bg(t.bg).fg(color).add_modifier(Modifier::BOLD);
    if app.updating {
        let version = app.update_available.as_deref().map_or("the update", plain);
        return Some((vec![seg(format!("{} Downloading {version}…", app.working_frame()), style(t.working))], None));
    }
    if app.restart_waiting {
        let n = app.working_chats();
        let words = if n == 1 {
            "1 session is working · Maiker restarts when it finishes".to_string()
        } else {
            format!("{n} sessions are working · Maiker restarts when they finish")
        };
        return Some((vec![seg(format!("{} {words}", app.working_frame()), style(t.working))], None));
    }
    app.updated
        .as_ref()
        .filter(|(_, at)| at.elapsed() < UPDATED_FOR)
        .map(|(v, _)| (vec![seg(format!("✓ Updated to {v} · all sessions reconnected"), style(t.done))], None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::reference_fixture::{Stage, world};

    fn chip_text(app: &App) -> Option<String> {
        let t = app.theme.clone();
        release_chip(app, &t).map(|(segs, _)| segs.into_iter().map(|s| s.0).collect())
    }

    #[test]
    fn i_installs_now_and_esc_means_later_but_only_with_the_keys_on_the_sidebar() {
        let mut app = world(Stage::None);
        app.update_available = Some("v0.46.0".into());
        app.announce_update("v0.46.0");
        app.mode = Mode::Normal;
        app.on_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        assert!(!app.updating, "typing in a pane is never an install");
        app.mode = Mode::Side;
        app.on_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        assert!(app.updating && app.toasts.is_empty());
    }

    #[test]
    fn esc_puts_the_update_toast_away_and_the_update_stays_in_the_menu() {
        let mut app = world(Stage::None);
        app.update_available = Some("v0.46.0".into());
        app.announce_update("v0.46.0");
        app.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.toasts.is_empty() && app.update_available.is_some());
    }

    fn all_quiet(app: &mut App) {
        for t in app.snap.terms.values_mut() {
            t.status = Status::Idle;
        }
    }

    #[test]
    fn an_idle_window_fetches_a_release_but_never_in_front_after_typing_or_mid_turn() {
        let mut app = world(Stage::None);
        app.update_available = Some("9.9.9".into());
        app.last_input = Instant::now().checked_sub(Duration::from_secs(6 * 60)).expect("a clock that far back");
        app.window_focused = false;
        app.idle_tick();
        assert!(!app.updating, "a chat is working");
        all_quiet(&mut app);
        app.window_focused = true;
        app.idle_tick();
        assert!(!app.updating, "the window is in front");
        app.window_focused = false;
        app.last_input = Instant::now();
        app.idle_tick();
        assert!(!app.updating, "someone typed lately");
        app.last_input = Instant::now().checked_sub(Duration::from_secs(6 * 60)).expect("a clock that far back");
        app.cfg.updates.install_when_idle = false;
        app.idle_tick();
        assert!(!app.updating, "the setting is off");
        app.cfg.updates.install_when_idle = true;
        app.idle_tick();
        assert!(app.updating);
    }

    #[test]
    fn an_older_service_restarts_once_nothing_holds_it_and_is_not_tried_twice() {
        let mut app = world(Stage::None);
        app.snap.daemon_version = "0.1.0".into();
        app.installed_version = Some(Ok(env!("APP_VERSION").into()));
        app.cfg.restore.enabled = true;
        app.idle_tick();
        assert!(!app.daemon_restart_requested, "a chat is working");
        all_quiet(&mut app);
        app.cfg.restore.enabled = false;
        app.idle_tick();
        assert!(!app.daemon_restart_requested, "its sessions would not come back");
        app.cfg.restore.enabled = true;
        app.cfg.updates.restart_service_when_idle = false;
        app.idle_tick();
        assert!(!app.daemon_restart_requested, "the setting is off");
        app.cfg.updates.restart_service_when_idle = true;
        app.idle_tick();
        assert!(app.daemon_restart_requested);
        // The restart failed and the service is still the older one: it waits for a click now.
        app.daemon_restart_requested = false;
        app.idle_tick();
        assert!(!app.daemon_restart_requested);
    }

    #[test]
    fn a_restart_waits_for_working_chats_then_goes() {
        let mut app = world(Stage::None);
        let working = app.working_chats();
        assert!(working > 0, "the fixture has a working chat");
        app.restart_when_idle();
        let said = chip_text(&app).expect("a chip");
        assert!(said.contains(&format!("{working} session")) && said.contains("Maiker restarts when"), "{said}");
        for t in app.snap.terms.values_mut() {
            if t.status == Status::Working {
                t.status = Status::Idle;
            }
        }
        app.release_tick();
        assert!(!app.restart_waiting, "nothing to wait for now");
    }
}
