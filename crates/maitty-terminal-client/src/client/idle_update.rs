//! Updating and restarting by themselves, at a quiet moment. The rules are the desktop app's
//! (`apps/gui/src/features/updates/idle.ts` and `serviceRestart.ts`), so both apps wait for the
//! same things: an update is fetched and installed only while no agent works or waits on you,
//! nobody typed for five minutes and the window is out of sight; an older service is restarted
//! only when it holds no turn and its sessions come back. An update never ends an agent's turn.
//! Docs: stack/tauri-updater.md, UI.md "closing, service and update states".

use super::screen::updates::Phase;
use crate::protocol::Status;
use std::time::{Duration, Instant};

/// How long nobody may type before the window counts as idle.
pub(in crate::client) const IDLE_INPUT: Duration = Duration::from_secs(5 * 60);

pub(in crate::client) struct IdleReading {
    pub now: Instant,
    /// When a key was last pressed, text pasted or the mouse used in this window.
    pub last_input: Instant,
    /// The terminal says the window is in front (a terminal that never says so counts as in front).
    pub window_active: bool,
    /// An agent is working or waits on the person.
    pub agent_busy: bool,
}

/// Whether the window may update itself now. All three must hold: no agent working or waiting on an
/// answer (never mid-turn), no typing for five minutes, and the window out of sight, so the restart
/// never lands on someone who is looking at it.
pub(in crate::client) fn is_idle_for_update(r: &IdleReading) -> bool {
    !r.agent_busy && r.now.saturating_duration_since(r.last_input) >= IDLE_INPUT && !r.window_active
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client) enum IdleStep {
    /// Fetch and install the release that was found (`Phase::Available`, never one that was skipped).
    Download,
    /// Switch to the installed release (`Phase::Ready`).
    Install,
}

/// What an idle window does next about an update. A skipped release reads as up to date in
/// `Phase`, so it is never fetched.
pub(in crate::client) fn idle_update_step(idle: bool, phase: &Phase) -> Option<IdleStep> {
    match (idle, phase) {
        (true, Phase::Available { .. }) => Some(IdleStep::Download),
        (true, Phase::Ready) => Some(IdleStep::Install),
        _ => None,
    }
}

/// Whether a session in this status holds the service's restart back: an agent working, one that
/// needs the person, or one whose status is not known. A finished or idle one runs nothing and
/// comes back after the restart.
pub(in crate::client) fn holds_service_restart(status: Status) -> bool {
    matches!(status, Status::Working | Status::Blocked | Status::Unknown)
}

/// What the service says of itself, once it is known to be older than the installed release.
pub(in crate::client) struct ServiceReport {
    /// Its sessions come back after a restart: they are saved, or there are none.
    pub can_restart: bool,
    /// Agents mid-turn or waiting on the person; None when it cannot say.
    pub active_turns: Option<usize>,
}

pub(in crate::client) struct ServiceRestartReading<'a> {
    /// `[updates] restart_service_when_idle`.
    pub enabled: bool,
    /// A restart is already under way (this window started it).
    pub restarting: bool,
    /// A session is being started from this window right now.
    pub starting: bool,
    /// None until the service is known to be older, or when it cannot be asked.
    pub service: Option<ServiceReport>,
    /// The statuses of the sessions the window last read; None when it cannot read them.
    pub statuses: Option<&'a [Status]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client) enum ServiceRestartStep {
    /// The setting is off: nothing happens by itself.
    Off,
    /// On, but not a safe moment: look again.
    Wait,
    /// Safe now: restart through the usual path.
    Restart,
}

/// Whether an older service may be restarted by itself now. Every guard must hold, and anything
/// unknown counts as busy.
pub(in crate::client) fn service_restart_step(r: &ServiceRestartReading) -> ServiceRestartStep {
    if !r.enabled {
        return ServiceRestartStep::Off;
    }
    if r.restarting || r.starting {
        return ServiceRestartStep::Wait;
    }
    match &r.service {
        Some(ServiceReport { can_restart: true, active_turns: Some(0) }) => {}
        _ => return ServiceRestartStep::Wait,
    }
    if r.statuses.is_some_and(|statuses| statuses.iter().copied().any(holds_service_restart)) {
        return ServiceRestartStep::Wait;
    }
    ServiceRestartStep::Restart
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(minutes_since_input: u64, window_active: bool, agent_busy: bool) -> IdleReading {
        let last_input = Instant::now();
        IdleReading { now: last_input + Duration::from_secs(minutes_since_input * 60), last_input, window_active, agent_busy }
    }

    #[test]
    fn idle_needs_no_busy_agent_five_quiet_minutes_and_the_window_out_of_sight() {
        assert!(is_idle_for_update(&reading(5, false, false)));
        assert!(!is_idle_for_update(&reading(4, false, false)), "someone typed lately");
        assert!(!is_idle_for_update(&reading(30, true, false)), "the window is in front");
        assert!(!is_idle_for_update(&reading(30, false, true)), "an agent is mid-turn");
    }

    #[test]
    fn an_idle_window_fetches_a_release_then_switches_to_it() {
        let found = Phase::Available { version: "9.9.9".into() };
        assert_eq!(idle_update_step(true, &found), Some(IdleStep::Download));
        assert_eq!(idle_update_step(true, &Phase::Ready), Some(IdleStep::Install));
        assert_eq!(idle_update_step(false, &found), None);
        assert_eq!(idle_update_step(false, &Phase::Ready), None);
        for phase in [Phase::Downloading, Phase::UpToDate, Phase::Failed { error: "offline".into() }] {
            assert_eq!(idle_update_step(true, &phase), None, "{phase:?}");
        }
    }

    fn safe<'a>(statuses: &'a [Status]) -> ServiceRestartReading<'a> {
        ServiceRestartReading {
            enabled: true,
            restarting: false,
            starting: false,
            service: Some(ServiceReport { can_restart: true, active_turns: Some(0) }),
            statuses: Some(statuses),
        }
    }

    #[test]
    fn the_service_restarts_only_when_every_guard_holds() {
        let quiet = [Status::Idle, Status::Done, Status::None];
        assert_eq!(service_restart_step(&safe(&quiet)), ServiceRestartStep::Restart);
        assert_eq!(service_restart_step(&ServiceRestartReading { enabled: false, ..safe(&quiet) }), ServiceRestartStep::Off);
        assert_eq!(service_restart_step(&ServiceRestartReading { restarting: true, ..safe(&quiet) }), ServiceRestartStep::Wait);
        assert_eq!(service_restart_step(&ServiceRestartReading { starting: true, ..safe(&quiet) }), ServiceRestartStep::Wait);
        assert_eq!(service_restart_step(&ServiceRestartReading { statuses: None, ..safe(&quiet) }), ServiceRestartStep::Restart);
    }

    #[test]
    fn anything_unknown_counts_as_busy() {
        let quiet = [Status::Idle];
        let with = |service| ServiceRestartReading { service, ..safe(&quiet) };
        assert_eq!(service_restart_step(&with(None)), ServiceRestartStep::Wait, "not known to be older yet");
        let cannot = ServiceReport { can_restart: false, active_turns: Some(0) };
        assert_eq!(service_restart_step(&with(Some(cannot))), ServiceRestartStep::Wait, "its sessions would not come back");
        let unsaid = ServiceReport { can_restart: true, active_turns: None };
        assert_eq!(service_restart_step(&with(Some(unsaid))), ServiceRestartStep::Wait);
        let busy = ServiceReport { can_restart: true, active_turns: Some(1) };
        assert_eq!(service_restart_step(&with(Some(busy))), ServiceRestartStep::Wait);
        for status in [Status::Working, Status::Blocked, Status::Unknown] {
            assert_eq!(service_restart_step(&safe(&[Status::Idle, status])), ServiceRestartStep::Wait, "{status:?}");
        }
    }
}
