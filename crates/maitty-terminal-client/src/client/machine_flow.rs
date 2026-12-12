//! What the Machines dialog does with a choice. Adding looks at the machine first, with no
//! prompt and no steps (ADR 0017): a machine that is added is chosen in your machines, a failure
//! is said with the shared sentence, and only a login that needs a person (a password, a second
//! code) opens ssh in a popup on this computer, where the machine connects when it closes. Removing
//! takes the machine out of the config, the sidebar and the window's records, and leaves the
//! machine itself, its sessions and its saved layout alone.

use super::screen::machine_group::AppFix;
use super::screen::machines::{
    MachineNotice, MachineStep, MachinesView, connect_target, parse_target, removal_note,
};
use super::*;
use crate::client::link::ConnectionState;
use crate::client::machine_config::{self, Grant};
use crate::client::machine_ids;
use crate::link_failure::{FailureClass, Subject, sentence_here};
use crate::machine_probe::{self, Probe};
use maitty_settings::config::MachineDef;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The longest a look at a machine may take, whatever ssh does: past ssh's own connect timeout.
const PROBE_LIMIT: Duration = Duration::from_secs(12);
/// How long a popup may fail to show up before the machine is dialled anyway: a popup that
/// ended between two reports of the daemon is never seen.
const POPUP_UNSEEN_FOR: Duration = Duration::from_secs(20);
/// A name that no configured machine has, for telling a bad target from a bad name.
const SPARE_NAME: &str = "machine-to-add";

/// The probe in flight. Its result is taken only while `token` is the current one.
struct Probing {
    token: u64,
    cancel: Arc<AtomicBool>,
}

/// A first login or an update open in a popup: the popup's pane once it has shown up, and the
/// popups that were there before, which are not it. The machine is dialled when it closes.
struct Login {
    name: String,
    before: HashSet<TermId>,
    term: Option<TermId>,
    since: Instant,
    /// An update or restart, not a first login: the app there is current once it closes.
    updates: bool,
}

pub(super) struct Flow {
    /// The program and leading arguments new machines are reached with.
    pub ssh: Vec<String>,
    /// Where machines are written.
    pub local_config: PathBuf,
    pub probe_limit: Duration,
    probe: Option<Probing>,
    next_token: u64,
    logins: Vec<Login>,
    /// Machines removed, whose connections the event loop lets go of.
    dropped: Vec<MachineId>,
    /// Every machine removed while the window ran. An id is never given to another machine,
    /// so whatever arrives under one of these was sent before its machine was removed.
    forgotten: HashSet<MachineId>,
    /// Machines (lowercase names) whose update ran to the end in this window. If one still
    /// answers with another version, the app there is current and its daemon only needs a restart.
    updated: HashSet<String>,
}

impl Default for Flow {
    fn default() -> Flow {
        Flow {
            ssh: vec![ipc::SSH_PROGRAM.to_string()],
            local_config: machine_config::local_config_path(),
            probe_limit: PROBE_LIMIT,
            probe: None,
            next_token: 0,
            logins: Vec::new(),
            updated: HashSet::new(),
            dropped: Vec::new(),
            forgotten: HashSet::new(),
        }
    }
}

/// What the page says after a grant is switched, so it is never a guess whether it took.
fn grant_words(grant: Grant, on: bool, name: &str) -> String {
    let (what, are) = match grant {
        Grant::Clipboard => ("Copying to your clipboard from", "is"),
        Grant::Notices => ("Toasts from", "are"),
        Grant::Sounds => ("Alert sounds from", "are"),
    };
    format!("{what} {name} {are} now {}.", if on { "on" } else { "off" })
}

fn say(text: impl Into<String>, error: bool) -> MachineNotice {
    MachineNotice {
        text: text.into(),
        error,
    }
}

impl App {
    pub(super) fn open_machines(&mut self) {
        self.mode = Mode::Machines(Box::new(MachinesView::new(cfg!(windows))));
        ssh_hosts::load_in_background(self, |app, hosts| {
            app.with_machines_view(|v| v.hosts = Some(hosts));
        });
    }

    /// The dialog with one of your machines chosen, its fix under it and its keys in the bar.
    pub(super) fn open_machines_on(&mut self, machine: MachineId) {
        let at = self
            .remotes
            .get(&machine)
            .and_then(|r| self.machine_listed_at(&r.name));
        self.open_machines();
        self.with_machines_view(|v| v.machine_sel = at);
    }

    pub(super) fn with_machines_view(&mut self, f: impl FnOnce(&mut MachinesView)) {
        if let Mode::Machines(v) = &mut self.mode {
            f(v);
            self.dirty = true;
        }
    }

    /// Tell the person: in the dialog when it is open, else as a toast.
    fn machines_say(&mut self, notice: MachineNotice) {
        if matches!(self.mode, Mode::Machines(_)) {
            self.with_machines_view(|v| v.notice = Some(notice));
        } else {
            self.notify(notice.text, notice.error);
        }
    }

    /// Enter on the input: what was typed, or the chosen suggestion.
    pub(in crate::client) fn machines_add_chosen(&mut self, v: &mut MachinesView) {
        if parse_target(&v.query).is_some_and(|p| p.path.is_some()) {
            v.notice = Some(say(
                "Opening a folder after connecting is not built yet: type just user@host.",
                true,
            ));
            return;
        }
        let Some(target) = connect_target(v, &self.cfg.machines) else {
            v.notice = Some(say("Type user@host, or press ↓ to pick a host.", true));
            return;
        };
        let taken: Vec<String> = self.cfg.machines.iter().map(|m| m.name.clone()).collect();
        match machine_config::suggest_name(&target, &taken) {
            Some(name) => self.machines_add_named(v, target, name),
            None => {
                v.step = MachineStep::Name {
                    target,
                    name: String::new(),
                    error: None,
                }
            }
        }
    }

    /// Check `target` and, if it holds, look at the machine before anything is written.
    pub(in crate::client) fn machines_add_named(
        &mut self,
        v: &mut MachinesView,
        target: String,
        name: String,
    ) {
        if let Some(why) = machine_config::refusal(&self.cfg.machines, SPARE_NAME, &target) {
            v.step = MachineStep::Browse;
            v.notice = Some(say(why, true));
            return;
        }
        if let Some(why) = machine_config::refusal(&self.cfg.machines, &name, &target) {
            v.step = MachineStep::Name {
                target,
                name,
                error: Some(why),
            };
            return;
        }
        v.notice = None;
        v.step = MachineStep::Checking {
            name: name.clone(),
            target: target.clone(),
        };
        self.machines_probe(MachineDef {
            name,
            target,
            ..MachineDef::default()
        });
    }

    fn machines_probe(&mut self, def: MachineDef) {
        let token = self.machine_flow.next_token;
        self.machine_flow.next_token += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.machine_flow.probe = Some(Probing {
            token,
            cancel: cancel.clone(),
        });
        let machine = ipc::Machine::from_def_via(&def, &self.machine_flow.ssh);
        let limit = self.machine_flow.probe_limit;
        self.spawn_bg(move || {
            let result = machine_probe::probe(&machine, limit, &cancel);
            Bg::Then(Box::new(move |app: &mut App| {
                app.machines_probed(token, def, result)
            }))
        });
    }

    /// Esc while checking: ssh is ended and whatever it says is ignored.
    pub(in crate::client) fn machines_cancel_probe(&mut self, v: &mut MachinesView) {
        self.end_probe();
        v.step = MachineStep::Browse;
        v.notice = Some(say("Cancelled. Nothing was added.", false));
    }

    fn end_probe(&mut self) {
        if let Some(probe) = self.machine_flow.probe.take() {
            probe.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn machines_probed(&mut self, token: u64, def: MachineDef, result: Probe) {
        if self.machine_flow.probe.as_ref().map(|p| p.token) != Some(token) {
            return;
        }
        self.machine_flow.probe = None;
        self.with_machines_view(|v| v.step = MachineStep::Browse);
        let notice = match result {
            Probe::Cancelled => return,
            Probe::Ready { version } => self.machine_added(&def, Added::Connect(None), &version),
            // A host key ssh refused, changed or not yet known, adds nothing (ADR 0017), and nor
            // does a machine that was never signed in to because it refuses connections for now.
            // The field keeps the target, so Enter tries it again once the fix has run.
            Probe::Failed(
                failure @ (FailureClass::Unreachable(_)
                | FailureClass::RefusingConnections
                | FailureClass::HostKeyChanged { .. }
                | FailureClass::HostKeyUnknown),
            ) => {
                self.with_machines_view(|v| {
                    v.query = def.target.clone();
                    (v.in_list, v.host_sel) = (false, 0);
                });
                say(sentence_here(&failure, &Subject::of_def(&def)), true)
            }
            // The one login ssh cannot finish alone: a person answers it in the popup.
            Probe::Failed(failure @ FailureClass::NeedsPerson(_)) => {
                self.machine_added(&def, Added::Login(failure), "")
            }
            // Nothing typed in a popup makes the machine take the key: the sentence gives the
            // command that does, and the machine is kept so `r` tries again once it has run.
            Probe::Failed(failure @ FailureClass::KeyRefused(_)) => {
                self.machine_added(&def, Added::Connect(Some(failure)), "")
            }
            // Reached, but the app is missing, old, or not running: said now, and the
            // connection's own state carries it on once it dials.
            Probe::Failed(failure) => self.machine_added(&def, Added::Connect(Some(failure)), ""),
        };
        self.machines_say(notice);
    }

    /// Write the machine to the config and bring it up: dialled now, or after a login in a popup.
    fn machine_added(&mut self, def: &MachineDef, how: Added, version: &str) -> MachineNotice {
        if let Err(e) =
            machine_config::add_machine(&self.machine_flow.local_config, &def.name, &def.target)
        {
            return say(format!("Could not add {}: {e:#}", def.name), true);
        }
        self.cfg.machines.push(def.clone());
        self.machine_chosen(def);
        let still = match how {
            Added::Login(failure) => match self.machine_first_login(def) {
                Ok(()) => {
                    let said = sentence_here(&failure, &Subject::of_def(def));
                    return say(
                        format!("Added {}. Sign in in the popup. {said}", def.name),
                        false,
                    );
                }
                Err(e) => {
                    self.machine_start(def);
                    let said = sentence_here(&failure, &Subject::of_def(def));
                    return say(format!("Added {}. {said} ({e:#})", def.name), true);
                }
            },
            Added::Connect(still) => still,
        };
        self.machine_start(def);
        if let Some(failure) = still {
            let said = sentence_here(&failure, &Subject::of_def(def));
            return say(format!("Added {}. {said}", def.name), true);
        }
        let there = if version.is_empty() {
            String::new()
        } else {
            format!(" {version} answered there.")
        };
        say(format!("Added {}.{there} Connecting.", def.name), false)
    }

    /// The dialog goes back to its list with the new machine chosen, where its state, its fix
    /// and its keys (`r` to try again, `u` to install) are; the input is emptied for the next.
    fn machine_chosen(&mut self, def: &MachineDef) {
        let at = self.machine_listed_at(&def.name);
        self.with_machines_view(|v| {
            v.step = MachineStep::Browse;
            v.query.clear();
            (v.in_list, v.host_sel) = (false, 0);
            v.machine_sel = at;
        });
    }

    /// Start dialling a configured machine. It shows as connecting at once.
    fn machine_start(&mut self, def: &MachineDef) {
        let machine = ipc::Machine::from_def_via(def, &self.machine_flow.ssh);
        let Some(id) = self.links.start(machine) else {
            return;
        };
        let remote = self.remotes.entry(id).or_default();
        remote.name = def.name.clone();
        remote.state = ConnectionState::Connecting;
        self.screen_fresh();
        self.dirty = true;
    }

    /// Open ssh in a popup on this computer, where its prompts can be answered.
    fn machine_first_login(&mut self, def: &MachineDef) -> anyhow::Result<()> {
        let cmd = ipc::Machine::from_def_via(def, &self.machine_flow.ssh).first_login_command()?;
        self.machine_flow.logins.push(Login {
            name: def.name.clone(),
            before: self.popup_terms(),
            term: None,
            since: Instant::now(),
            updates: false,
        });
        // A popup has the keys only in plain typing mode; the dialog closes and the toast says why.
        self.leave_shortcut_mode();
        self.cmd_on(MachineId::LOCAL, Command::Popup { cmd, cwd: None });
        Ok(())
    }

    /// Run `machine update` for a configured machine in a popup on this computer, where it says
    /// what it found and asks before it installs or replaces anything; the result stays there
    /// until Enter. The machine is dialled again when the popup closes.
    pub(in crate::client) fn machine_update(&mut self, name: &str) -> MachineNotice {
        let Some(def) = self.configured(name) else {
            return say(format!("{name} is not in your machines."), true);
        };
        let fix = self
            .machine_id_named(&def.name)
            .and_then(|id| self.machine_fix(id));
        let program = crate::installed_executable::service_executable()
            .ok()
            .and_then(|exe| exe.to_str().map(str::to_string))
            .unwrap_or_else(|| env!("APP_COMMAND").to_string());
        let machine = ipc::Machine::from_def_via(&def, &self.machine_flow.ssh);
        let command = if fix == Some(AppFix::Restart) {
            machine.restart_command(&program)
        } else {
            machine.update_command(&program)
        };
        let cmd = match command {
            Ok(cmd) => cmd,
            Err(e) => {
                return say(
                    format!(
                        "Run `{} machine update {}` in a terminal ({e:#}).",
                        env!("APP_COMMAND"),
                        def.name
                    ),
                    true,
                );
            }
        };
        self.machine_flow.logins.push(Login {
            name: def.name.clone(),
            before: self.popup_terms(),
            term: None,
            since: Instant::now(),
            updates: true,
        });
        // A popup has the keys only in plain typing mode, as the first login's does.
        self.leave_shortcut_mode();
        self.cmd_on(MachineId::LOCAL, Command::Popup { cmd, cwd: None });
        let doing = match fix {
            Some(AppFix::Install) => format!("Installing {} on", crate::brand::APP_NAME),
            Some(AppFix::Restart) => format!("Restarting {} on", crate::brand::APP_NAME),
            _ => format!("Updating {} on", crate::brand::APP_NAME),
        };
        say(
            format!(
                "{doing} {}: answer in the popup. It reconnects when the popup closes.",
                def.name
            ),
            false,
        )
    }

    /// The sidebar's install or update chip, or its menu item: the same popup, told in a toast.
    pub(in crate::client) fn machine_update_from_side(&mut self, machine: MachineId) {
        let Some(name) = self.remotes.get(&machine).map(|r| r.name.clone()) else {
            return;
        };
        let said = self.machine_update(&name);
        self.notify(said.text, said.error);
    }

    /// Its update ran in this window and it still answers with another version: the app there is
    /// current, so what is left is restarting its daemon.
    pub(in crate::client) fn machine_restart_pending(&self, machine: MachineId) -> bool {
        self.remotes
            .get(&machine)
            .is_some_and(|remote| self.machine_flow.updated.contains(&remote.name.to_lowercase()))
    }

    /// A machine that connects needs no more restart.
    pub(super) fn machine_update_settled(&mut self, name: &str) {
        self.machine_flow.updated.remove(&name.to_lowercase());
    }

    fn popup_terms(&self) -> HashSet<TermId> {
        self.snap
            .terms
            .iter()
            .filter(|(_, t)| t.popup)
            .map(|(id, _)| *id)
            .collect()
    }

    #[cfg(test)]
    pub(super) fn machine_login_waiting(&self, name: &str) -> bool {
        self.machine_flow
            .logins
            .iter()
            .any(|l| l.name.eq_ignore_ascii_case(name))
    }

    /// This computer's daemon reported: a login's popup has shown up, or has closed.
    pub(super) fn on_login_snapshot(&mut self) {
        if self.machine_flow.logins.is_empty() {
            return;
        }
        let popups = self.popup_terms();
        let mut finished = Vec::new();
        for login in &mut self.machine_flow.logins {
            match login.term {
                None => login.term = popups.difference(&login.before).next().copied(),
                Some(term) if !popups.contains(&term) => finished.push(login.name.clone()),
                Some(_) => {}
            }
        }
        for name in finished {
            self.machine_login_closed(&name);
        }
    }

    /// A login whose popup was never seen is taken as over once it has been waited for long enough.
    pub(super) fn expire_unseen_logins(&mut self) {
        let unseen: Vec<String> = self
            .machine_flow
            .logins
            .iter()
            .filter(|l| l.term.is_none() && l.since.elapsed() >= POPUP_UNSEEN_FOR)
            .map(|l| l.name.clone())
            .collect();
        for name in unseen {
            self.machine_login_closed(&name);
        }
    }

    /// The popup closed: dial the machine. Whether the login
    /// worked is the connection's to say, with its own fix if it did not.
    pub(super) fn machine_login_done(&mut self, name: &str) -> Option<MachineNotice> {
        if self.machine_flow.logins.iter().any(|l| l.updates && l.name.eq_ignore_ascii_case(name)) {
            self.machine_flow.updated.insert(name.to_lowercase());
        }
        self.machine_flow
            .logins
            .retain(|l| !l.name.eq_ignore_ascii_case(name));
        let def = self.configured(name)?;
        Some(self.machine_retry(&def.name))
    }

    /// The popup closed on its own: dial, and tell the person.
    fn machine_login_closed(&mut self, name: &str) {
        if let Some(notice) = self.machine_login_done(name) {
            self.machines_say(notice);
        }
    }

    pub(in crate::client) fn configured(&self, name: &str) -> Option<MachineDef> {
        self.cfg
            .machines
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(name))
            .cloned()
    }

    /// Turn one thing a machine may do to this computer on or off, as the other keys of the Machines
    /// page do: written to its entry, and what this window holds is changed with it, so the next alert
    /// already follows it.
    pub(in crate::client) fn machine_toggle_grant(&mut self, name: &str, grant: Grant) -> MachineNotice {
        let Some(def) = self.configured(name) else {
            return say(format!("{name} is not in your machines."), true);
        };
        let now = match grant {
            Grant::Clipboard => def.clipboard,
            Grant::Notices => def.notices,
            Grant::Sounds => def.sounds,
        };
        match machine_config::set_grant(&self.machine_flow.local_config, &def.name, grant, !now) {
            Ok(true) => {}
            Ok(false) => {
                return say(
                    format!(
                        "{} is not in config.local.toml, so this cannot be changed here.",
                        def.name
                    ),
                    true,
                );
            }
            Err(e) => return say(format!("Could not change {}: {e:#}", def.name), true),
        }
        for m in &mut self.cfg.machines {
            if m.name.eq_ignore_ascii_case(&def.name) {
                match grant {
                    Grant::Clipboard => m.clipboard = !now,
                    Grant::Notices => m.notices = !now,
                    Grant::Sounds => m.sounds = !now,
                }
            }
        }
        self.dirty = true;
        say(grant_words(grant, !now, &def.name), false)
    }

    /// Dial a machine now, letting a daemon that was refused be looked at again. A machine
    /// with no supervisor gets one.
    pub(in crate::client) fn machine_retry(&mut self, name: &str) -> MachineNotice {
        let Some(def) = self.configured(name) else {
            return say(format!("{name} is not in your machines."), true);
        };
        match self.links.id_of(&def.name) {
            Some(id)
                if self
                    .remotes
                    .get(&id)
                    .is_some_and(|r| r.state.is_connected()) =>
            {
                say(format!("{} is connected.", def.name), false)
            }
            Some(id) => {
                self.refused.remove(&id);
                self.links.retry(id);
                say(format!("Trying {} again.", def.name), false)
            }
            None => {
                self.machine_start(&def);
                say(format!("Connecting to {}.", def.name), false)
            }
        }
    }

    /// Take a machine out of the config, the sidebar and the window's records. Its sessions,
    /// its daemon and its saved layout stay where they are.
    pub(in crate::client) fn machines_remove(&mut self, name: &str) -> MachineNotice {
        let Some(def) = self.configured(name) else {
            return say(format!("{name} is not in your machines."), true);
        };
        match machine_config::remove_machine(&self.machine_flow.local_config, &def.name) {
            Ok(true) => {}
            Ok(false) => {
                return say(
                    format!(
                        "{} is not in config.local.toml, so it cannot be removed here.",
                        def.name
                    ),
                    true,
                );
            }
            Err(e) => return say(format!("Could not remove {}: {e:#}", def.name), true),
        }
        self.cfg
            .machines
            .retain(|m| !m.name.eq_ignore_ascii_case(&def.name));
        self.machine_flow
            .logins
            .retain(|l| !l.name.eq_ignore_ascii_case(&def.name));
        if let Some(id) = self.machine_id_named(&def.name) {
            self.machine_forgotten(id);
        }
        if self.machine_ids.forget(&def.name) {
            machine_ids::save(&self.machine_ids);
        }
        self.screen_sync();
        self.screen_fresh();
        self.dirty = true;
        say(removal_note(&def.name), false)
    }

    /// Point a machine at another address. Its entry keeps its name and its other keys; the
    /// connection it had is let go and the new address is dialled at once. The daemon recorded
    /// for the name is forgotten, since another computer may answer there now.
    pub(in crate::client) fn machine_retarget(
        &mut self,
        name: &str,
        target: &str,
    ) -> MachineNotice {
        let Some(def) = self.configured(name) else {
            return say(format!("{name} is not in your machines."), true);
        };
        let target = target.trim();
        if target == def.target {
            return say(
                format!("{} already connects to {target}.", def.name),
                false,
            );
        }
        let others: Vec<MachineDef> = self
            .cfg
            .machines
            .iter()
            .filter(|m| !m.name.eq_ignore_ascii_case(&def.name))
            .cloned()
            .collect();
        if let Some(why) = machine_config::refusal(&others, &def.name, target) {
            return say(why, true);
        }
        match machine_config::set_target(&self.machine_flow.local_config, &def.name, target) {
            Ok(true) => {}
            Ok(false) => {
                return say(
                    format!(
                        "{} is not in config.local.toml, so it cannot be edited here.",
                        def.name
                    ),
                    true,
                );
            }
            Err(e) => return say(format!("Could not edit {}: {e:#}", def.name), true),
        }
        let edited = MachineDef {
            target: target.to_string(),
            ..def.clone()
        };
        for m in &mut self.cfg.machines {
            if m.name.eq_ignore_ascii_case(&def.name) {
                *m = edited.clone();
            }
        }
        self.machine_flow
            .logins
            .retain(|l| !l.name.eq_ignore_ascii_case(&def.name));
        if let Some(id) = self.machine_id_named(&def.name) {
            self.machine_forgotten(id);
        }
        if self.machine_ids.forget(&def.name) {
            machine_ids::save(&self.machine_ids);
        }
        self.machine_start(&edited);
        self.screen_sync();
        self.screen_fresh();
        self.dirty = true;
        say(
            format!("{} now connects to {target}. Connecting.", def.name),
            false,
        )
    }

    fn machine_id_named(&self, name: &str) -> Option<MachineId> {
        self.links.id_of(name).or_else(|| {
            self.remotes
                .iter()
                .find(|(_, r)| r.name.eq_ignore_ascii_case(name))
                .map(|(id, _)| *id)
        })
    }

    /// Everything the window holds for a machine that is no longer one.
    fn machine_forgotten(&mut self, id: MachineId) {
        self.links.stop(id);
        self.remotes.remove(&id);
        self.refused.remove(&id);
        self.unsent_input.remove(&id);
        self.sync_terms(id, &Snapshot::default());
        self.machine_flow.dropped.push(id);
        self.machine_flow.forgotten.insert(id);
    }

    /// Whether `machine` was removed. What its supervisor raised and what its daemon sent
    /// before that can still be waiting to be taken in, and taking it in would put the machine
    /// back in the sidebar with no entry left to remove it by.
    pub(super) fn machine_is_forgotten(&self, machine: MachineId) -> bool {
        self.machine_flow.forgotten.contains(&machine)
    }

    /// The connections to let go of: those of machines removed since the last look.
    pub(super) fn take_dropped_machines(&mut self) -> Vec<MachineId> {
        std::mem::take(&mut self.machine_flow.dropped)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Added {
    /// Dial it now. Carries what the look found still wrong there, said with the shared sentence.
    Connect(Option<FailureClass>),
    /// ssh needs a person to log in, for this reason: a popup first.
    Login(FailureClass),
}

#[cfg(test)]
mod tests;
