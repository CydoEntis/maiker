//! The task that keeps one machine's line up: dial, hand the line to the window, wait for it to
//! end, dial again. It never touches the window's state; it only sends events and hears
//! commands, so a dead machine cannot hold up drawing.

use super::state::{Backoff, ConnectionState, Event, next};
use super::{Command, LinkEvent, Opener};
use crate::connections::LineEnd;
use crate::link_failure::{FailureClass, classify};
use crate::{Machine, MachineId, open_remote};
use maitty_ipc_transport::{Reader, Writer};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// The timings of one supervisor; the real ones are `Timing::DEFAULT`, tests use tiny ones.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// How long one dial may take.
    pub connect: Duration,
    pub backoff: Backoff,
}

impl Timing {
    pub const DEFAULT: Timing = Timing {
        connect: crate::CONNECT_BUDGET,
        backoff: Backoff::DEFAULT,
    };
}

/// How long a line must stay up to count as working. One that drops sooner (the daemon turned it
/// away, a proxy that dies on start) counts as a failed dial, so its redials back off instead of
/// starting an ssh process, and a whole state, as fast as they end.
const STEADY_LINE: Duration = Duration::from_secs(30);

/// How many logins in a row may be refused before a person has to ask for the next: servers block
/// an address that keeps being refused, its own ssh included. More than one, because a machine
/// that is still starting refuses logins for a moment.
const LOGIN_DIALS: u32 = 3;

/// The failures counted after a line that was up for `lasted` ended.
fn failures_after_line(failures: u32, lasted: Duration) -> u32 {
    if lasted >= STEADY_LINE {
        0
    } else {
        failures.saturating_add(1)
    }
}

/// What a supervisor does between dials.
enum Pause {
    Elapsed,
    /// A person asked to try now.
    Retry,
    /// Nobody is listening any more.
    Closed,
}

/// Whether a dial may start the daemon on the far side. It is gone after a reboot, a crash, or
/// when it exited with nothing attached, and a redial brings it back; one that said goodbye on
/// the line was stopped by a person, and only a person's retry brings that one back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MayStart(bool);

impl MayStart {
    const FIRST: MayStart = MayStart(true);

    fn line_ended(&mut self, how: LineEnd) {
        self.0 = how != LineEnd::Stopped;
    }

    fn retried(&mut self) {
        self.0 = true;
    }

    fn machine_for_dial(self, machine: &Machine) -> Machine {
        if self.0 {
            machine.starting()
        } else {
            machine.clone()
        }
    }
}

pub(super) async fn supervise(
    id: MachineId,
    name: String,
    machine: Machine,
    timing: Timing,
    opener: Opener,
    events: mpsc::UnboundedSender<LinkEvent>,
    mut commands: mpsc::UnboundedReceiver<Command>,
) {
    let mut link = Link {
        id,
        name,
        state: ConnectionState::Connecting,
        events,
    };
    link.report();
    let mut failures = 0u32;
    let mut refused_logins = 0u32;
    let mut may_start = MayStart::FIRST;
    loop {
        match pause(timing.backoff.delay(failures, link.state.failure()), &mut commands).await {
            Pause::Elapsed => {}
            Pause::Retry => {
                failures = 0;
                refused_logins = 0;
                may_start.retried();
                link.apply(Event::Retry);
            }
            Pause::Closed => return,
        }
        match dial(
            &may_start.machine_for_dial(&machine),
            timing.connect,
            &opener,
        )
        .await
        {
            Ok(halves) => {
                if link.events.send(LinkEvent::Line(id, halves)).is_err() {
                    return;
                }
                link.apply(Event::ConnectOk);
                refused_logins = 0;
                let up_since = Instant::now();
                match line_end(&mut commands).await {
                    Some(End::Line(how)) => {
                        failures = failures_after_line(failures, up_since.elapsed());
                        may_start.line_ended(how);
                        link.apply(match how {
                            LineEnd::Stalled => Event::WatchdogFired,
                            LineEnd::Closed | LineEnd::Stopped => Event::LineDropped,
                        });
                    }
                    Some(End::Refused(why)) => {
                        link.apply(Event::Refused(why));
                        if !held_until_retry(&mut commands).await {
                            return;
                        }
                        failures = 0;
                        may_start.retried();
                        link.apply(Event::Retry);
                    }
                    None => return,
                }
            }
            Err(class) => {
                failures = failures.saturating_add(1);
                let is_login = class.is_login();
                link.apply(Event::ConnectFailed(class));
                if is_login {
                    refused_logins += 1;
                }
                if is_login && refused_logins >= LOGIN_DIALS {
                    if !held_until_retry(&mut commands).await {
                        return;
                    }
                    failures = 0;
                    refused_logins = 0;
                    may_start.retried();
                    link.apply(Event::Retry);
                }
            }
        }
    }
}

struct Link {
    id: MachineId,
    name: String,
    state: ConnectionState,
    events: mpsc::UnboundedSender<LinkEvent>,
}

impl Link {
    fn apply(&mut self, event: Event) {
        let next = next(&self.state, event, Instant::now());
        if next != self.state {
            self.state = next;
            self.report();
        }
    }

    fn report(&self) {
        let _ = self.events.send(LinkEvent::State {
            machine: self.id,
            name: self.name.clone(),
            state: self.state.clone(),
        });
    }
}

/// One attempt, bounded: ssh has its own connect timeout, and this one is a little longer, so
/// a dial that never answers (a stuck handshake) is dropped, and with it ssh.
async fn dial(
    machine: &Machine,
    within: Duration,
    opener: &Opener,
) -> Result<(Reader, Writer), FailureClass> {
    let opened = async { open_remote(machine, opener()?).await };
    match tokio::time::timeout(within, opened).await {
        Ok(Ok(halves)) => Ok(halves),
        Ok(Err(e)) => Err(classify(&e)),
        Err(_) => Err(FailureClass::Unreachable(format!(
            "no answer within {:?}",
            within
        ))),
    }
}

async fn pause(delay: Duration, commands: &mut mpsc::UnboundedReceiver<Command>) -> Pause {
    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            () = &mut sleep => return Pause::Elapsed,
            command = commands.recv() => match command {
                Some(Command::Retry) => return Pause::Retry,
                Some(_) => {}
                None => return Pause::Closed,
            },
        }
    }
}

enum End {
    Line(LineEnd),
    Refused(String),
}

/// Waits for the line just handed over to end. `None`: nobody is listening any more.
async fn line_end(commands: &mut mpsc::UnboundedReceiver<Command>) -> Option<End> {
    loop {
        match commands.recv().await? {
            Command::LineEnded(how) => return Some(End::Line(how)),
            Command::Refuse(why) => return Some(End::Refused(why)),
            Command::Retry => {}
        }
    }
}

/// After a refusal, or a login refused too often, no dial is made until a person asks. False: nobody is listening any more.
async fn held_until_retry(commands: &mut mpsc::UnboundedReceiver<Command>) -> bool {
    loop {
        match commands.recv().await {
            Some(Command::Retry) => return true,
            Some(_) => {}
            None => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_drops_at_once_backs_off_like_a_failed_dial_and_a_steady_one_starts_over() {
        let quick = Duration::from_millis(200);
        let mut failures = 0;
        for expected in 1..=3 {
            failures = failures_after_line(failures, quick);
            assert_eq!(failures, expected, "each quick drop waits longer");
        }
        assert_eq!(failures_after_line(failures, STEADY_LINE), 0, "a line that held is a fresh start");
    }

    fn attached() -> Machine {
        Machine::ssh("box", vec!["ssh".into()], "maiker").attach_only()
    }

    #[test]
    fn every_dial_may_start_the_daemon_but_the_redial_of_one_that_said_goodbye() {
        let base = attached();
        let mut may_start = MayStart::FIRST;
        assert_eq!(may_start.machine_for_dial(&base), base.starting());
        for lost in [LineEnd::Closed, LineEnd::Stalled] {
            may_start.line_ended(lost);
            assert_eq!(may_start.machine_for_dial(&base), base.starting(), "{lost:?}");
        }
        may_start.line_ended(LineEnd::Stopped);
        assert_eq!(may_start.machine_for_dial(&base), base);
        may_start.retried();
        assert_eq!(may_start.machine_for_dial(&base), base.starting());
    }

}
