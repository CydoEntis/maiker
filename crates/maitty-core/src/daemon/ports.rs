//! Ports of a worktree's own (MAITTY-692): a project names the ports it needs in its
//! `.<app>.toml` (`ports = ["web", "api"]`), and each linked worktree of it gets a free port for
//! each, kept while the worktree lives, so agents in parallel worktrees never fight over port
//! 3000 or one database. The main checkout keeps the project's usual ports.
//!
//! One book per machine, in the data folder: every service on the machine (another socket's
//! too) reads it again before it hands out a port, so two worktrees never get the same one.

use crate::protocol::WorktreePort;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The ports handed out: high enough to miss what projects use by default (3000, 5173, 8080),
/// below the range systems pick at random for outgoing connections.
pub(super) const FIRST_PORT: u16 = 41_000;
pub(super) const LAST_PORT: u16 = 41_999;

const BOOK_FILE: &str = "worktree-ports.json";

/// Which worktree holds which ports, by the worktree's top folder.
#[derive(Debug, Default)]
pub(super) struct PortBook {
    /// Where the book is kept; none keeps it in memory only (tests).
    file: Option<PathBuf>,
    held: BTreeMap<PathBuf, Vec<WorktreePort>>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    worktree: PathBuf,
    ports: Vec<KeptPort>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct KeptPort {
    name: String,
    port: u16,
}

impl PortBook {
    /// The machine's book, in the data folder.
    pub(super) fn on_this_machine() -> Self {
        Self::kept_in(Some(crate::config::data_dir().join(BOOK_FILE)))
    }

    pub(super) fn kept_in(file: Option<PathBuf>) -> Self {
        let mut book = Self { file, held: BTreeMap::new() };
        book.reload();
        book
    }

    fn reload(&mut self) {
        let Some(file) = &self.file else { return };
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                tracing::warn!("worktree ports not read from {}: {e}", file.display());
                return;
            }
        };
        match serde_json::from_str::<Vec<Kept>>(&text) {
            Ok(kept) => {
                self.held = kept
                    .into_iter()
                    .map(|k| (k.worktree, k.ports.into_iter().map(|p| WorktreePort { name: p.name, port: p.port }).collect()))
                    .collect();
            }
            Err(e) => tracing::warn!("worktree ports in {} not understood, starting over: {e}", file.display()),
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let kept: Vec<Kept> = self
            .held
            .iter()
            .map(|(worktree, ports)| Kept {
                worktree: worktree.clone(),
                ports: ports.iter().map(|p| KeptPort { name: p.name.clone(), port: p.port }).collect(),
            })
            .collect();
        let written = serde_json::to_string_pretty(&kept)
            .map_err(std::io::Error::other)
            .and_then(|text| {
                if let Some(dir) = file.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                std::fs::write(file, text)
            });
        if let Err(e) = written {
            tracing::warn!("worktree ports not saved to {}: {e}", file.display());
        }
    }

    /// The ports this worktree holds, if any.
    pub(super) fn of(&self, worktree: &Path) -> &[WorktreePort] {
        self.held
            .iter()
            .find(|(top, _)| super::same_path(top, worktree))
            .map(|(_, ports)| ports.as_slice())
            .unwrap_or_default()
    }

    /// The worktree's ports, one for each of `names`: those it already holds, and for a name it
    /// has none for, the first port in the range no worktree holds and `free` says nothing on
    /// this machine is using. A worktree whose folder is gone gives its ports back first.
    pub(super) fn give(&mut self, worktree: &Path, names: &[String], free: impl Fn(u16) -> bool) -> Vec<WorktreePort> {
        if names.is_empty() {
            return Vec::new();
        }
        self.reload();
        self.held.retain(|top, _| top.is_dir() || super::same_path(top, worktree));
        let had: Vec<WorktreePort> = self.of(worktree).to_vec();
        let mut given = Vec::new();
        for name in names {
            if let Some(port) = had.iter().find(|p| &p.name == name) {
                given.push(port.clone());
                continue;
            }
            let taken = |port: u16| {
                self.held.iter().any(|(top, ports)| !super::same_path(top, worktree) && ports.iter().any(|p| p.port == port))
                    || given.iter().any(|p: &WorktreePort| p.port == port)
            };
            match (FIRST_PORT..=LAST_PORT).find(|&port| !taken(port) && free(port)) {
                Some(port) => given.push(WorktreePort { name: name.clone(), port }),
                None => tracing::warn!("no free port left for {name} in {}", worktree.display()),
            }
        }
        if given != had {
            self.held.retain(|top, _| !super::same_path(top, worktree));
            self.held.insert(worktree.to_path_buf(), given.clone());
            self.save();
        }
        given
    }

    /// The worktree is gone: its ports can go to another.
    pub(super) fn free(&mut self, worktree: &Path) {
        self.reload();
        let before = self.held.len();
        self.held.retain(|top, _| !super::same_path(top, worktree));
        if self.held.len() != before {
            self.save();
        }
    }
}

/// Whether nothing on this machine listens on `port`: on every address (where most servers
/// listen) and on the loopback one. Windows lets a second program take the loopback address of a
/// port another holds on every address, so both are tried; IPv6 counts only where the machine
/// has it.
pub(super) fn free_here(port: u16) -> bool {
    use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
    let v4 = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).is_ok() && TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok();
    v4 && match TcpListener::bind((Ipv6Addr::UNSPECIFIED, port)) {
        Ok(_) => true,
        Err(e) => e.kind() != std::io::ErrorKind::AddrInUse,
    }
}

/// The environment a pane or hook in the worktree is given: `PORT` is the first port, and each
/// has `<APP>_PORT_<NAME>` (under every name the prefix has had).
pub(super) fn env_of(ports: &[WorktreePort]) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = ports.first().map(|p| ("PORT".to_string(), p.port.to_string())).into_iter().collect();
    for p in ports {
        let key = format!("PORT_{}", p.name.to_ascii_uppercase().replace('-', "_"));
        vars.extend(maitty_shared::brand::env_names(&key).into_iter().map(|name| (name, p.port.to_string())));
    }
    vars
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(concat!(env!("APP_COMMAND"), "-ports-{}-{}"), tag, std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn two_worktrees_get_different_ports_and_each_keeps_its_own() {
        let (a, b) = (folder("a"), folder("b"));
        let mut book = PortBook::kept_in(None);
        let first = book.give(&a, &names(&["web", "api"]), |_| true);
        let second = book.give(&b, &names(&["web", "api"]), |_| true);
        assert_eq!(first.iter().map(|p| p.port).collect::<Vec<_>>(), [FIRST_PORT, FIRST_PORT + 1]);
        assert_eq!(second.iter().map(|p| p.port).collect::<Vec<_>>(), [FIRST_PORT + 2, FIRST_PORT + 3]);
        assert_eq!(book.give(&a, &names(&["web", "api"]), |_| true), first, "asked again, it keeps what it had");
        assert_eq!(book.of(&b), second.as_slice());
        let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
    }

    #[test]
    fn a_port_another_program_uses_is_skipped() {
        let a = folder("busy");
        let mut book = PortBook::kept_in(None);
        let given = book.give(&a, &names(&["web"]), |port| port != FIRST_PORT);
        assert_eq!(given[0].port, FIRST_PORT + 1);
        let _ = std::fs::remove_dir_all(&a);
    }

    #[test]
    fn a_port_in_use_on_this_machine_is_seen_as_taken() {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(!free_here(port), "a port a program listens on is not free");
        drop(listener);
    }

    #[test]
    fn a_removed_or_vanished_worktree_gives_its_ports_back_and_the_book_outlives_the_service() {
        let store = folder("store");
        let file = store.join(BOOK_FILE);
        let (a, b, c) = (folder("one"), folder("two"), folder("three"));
        let mut book = PortBook::kept_in(Some(file.clone()));
        book.give(&a, &names(&["web"]), |_| true);
        book.give(&b, &names(&["web"]), |_| true);
        let again = PortBook::kept_in(Some(file.clone()));
        assert_eq!(again.of(&b)[0].port, FIRST_PORT + 1, "a restarted service keeps the ports it gave");

        book.free(&a);
        assert_eq!(book.give(&c, &names(&["web"]), |_| true)[0].port, FIRST_PORT, "a removed worktree's port is given again");
        std::fs::remove_dir_all(&b).unwrap();
        let d = folder("four");
        assert_eq!(book.give(&d, &names(&["web"]), |_| true)[0].port, FIRST_PORT + 1, "so is a vanished one's");
        for dir in [&store, &a, &c, &d] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_pane_finds_its_ports_by_name_and_the_first_as_port() {
        let vars = env_of(&[WorktreePort { name: "web".into(), port: 41_000 }, WorktreePort { name: "my-api".into(), port: 41_001 }]);
        assert!(vars.contains(&("PORT".into(), "41000".into())));
        assert!(vars.contains(&(maitty_shared::brand::env_name("PORT_WEB"), "41000".into())));
        assert!(vars.contains(&(maitty_shared::brand::env_name("PORT_MY_API"), "41001".into())));
        assert!(env_of(&[]).is_empty());
    }
}
