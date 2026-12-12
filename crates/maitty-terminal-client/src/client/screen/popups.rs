//! Popups: shared panel helpers, jump, open a folder, palette, go to, history, memory.

use super::*;
use crate::client::ids::ClientTerm;

// ---- overlays ------------------------------------------------------------------------------

/// Mark everything already drawn as behind a popup: it takes no hover from here on
/// (`hits_under_overlay`). It is not dimmed or filled: a popup is a lit border over the screen as
/// it is, with the popup's own area cleared.
pub(in crate::client) fn dim_all(app: &mut App, _buf: &mut Buffer, _area: Rect, _t: &Theme) {
    app.hits_under_overlay = app.hits.len();
}

/// The one size every tool window opens at (files, search, changes, pull requests).
pub(in crate::client) fn tool_rect(area: Rect) -> Rect {
    let w = area.width.saturating_sub(8).min(170);
    let h = area.height.saturating_sub(4).min(48);
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

/// A centred modal over the dimmed screen: `panel_at` in the middle of `area`, at most
/// `w`×`h`. A click outside it closes it.
#[allow(clippy::too_many_arguments)]
pub(in crate::client) fn panel(
    app: &mut App,
    buf: &mut Buffer,
    area: Rect,
    w: u16,
    h: u16,
    title: &str,
    right: &[Seg],
    t: &Theme,
) -> Rect {
    let w = w.min(area.width.saturating_sub(2));
    let h = h.min(area.height.saturating_sub(2));
    let r = Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    };
    hit(app, area, ScreenHit::Close);
    panel_at(app, buf, r, title, right, t)
}

/// A modal's frame at `r`, drawn like a pane's card: a body of `card` boxed in `line` with
/// corners by the setting, the title as an accent chip on the top border two in, and an
/// `Esc close` chip at the border's right, a `─` before the corner. Chip ends are caps with
/// `ui.rounded = full`. `right` sits on the border before `Esc close`.
/// Returns `r`; its contents start two in and two down.
pub(in crate::client) fn panel_at(
    app: &mut App,
    buf: &mut Buffer,
    r: Rect,
    title: &str,
    right: &[Seg],
    t: &Theme,
) -> Rect {
    let r = r.intersection(buf.area);
    if r.width < 4 || r.height < 2 {
        return r;
    }
    let look = Look::of(&app.cfg.ui);
    app.screen.modal_rects.push(r);
    // The outline keeps the ground behind it, as a card's does: a box-drawing line sits
    // mid-cell, so a border cell on the body's colour would show a band of it outside the line.
    let behind_top = top_ground(buf, r);
    fill(buf, inside_outline(r), t.card);
    // A modal holds the keys, so its edge is lit like the focused pane's: `line` is too faint
    // to tell where it stands.
    panel_box(buf, r, look, Style::default().fg(t.accent));
    let red = Style::default()
        .fg(t.strong)
        .bg(t.btn)
        .add_modifier(Modifier::BOLD);
    let esc = header_chip(
        look,
        vec![seg(
            format!(
                " {} ",
                glyphs::chosen(&app.cfg.ui.glyphs, &app.cfg.icons).close
            ),
            red,
        )],
        t.card,
    );
    let esc_w = segs_width(&esc);
    // Too narrow for the chip beside the corner: Esc and a click outside still close it.
    let shows_esc = r.width >= esc_w + 5;
    let esc_x = if shows_esc {
        r.right() - esc_w - 1
    } else {
        r.right() - 1
    };
    if shows_esc {
        put(buf, esc_x, r.y, &esc, r.right());
    }
    let segs: Vec<Seg> = right
        .iter()
        .map(|(s, st)| (s.clone(), st.bg(t.card)))
        .collect();
    let rx = esc_x.saturating_sub(segs_width(&segs) + 1);
    put(buf, rx, r.y, &segs, esc_x.saturating_sub(1));
    let chip_x = r.x + 2;
    let room = rx.saturating_sub(1).saturating_sub(chip_x);
    let text_room = room.saturating_sub(if look.caps { 4 } else { 2 }) as usize;
    let ink = Style::default()
        .fg(t.acc_ink)
        .bg(t.accent)
        .add_modifier(Modifier::BOLD);
    let chip = header_chip(
        look,
        vec![seg(format!(" {} ", truncate(title, text_room)), ink)],
        t.card,
    );
    put(buf, chip_x, r.y, &chip, rx.saturating_sub(1));
    border_on_ground(buf, r, t.card, &behind_top);
    hit(app, r, ScreenHit::Noop);
    if shows_esc {
        hit(
            app,
            Rect {
                x: esc_x,
                y: r.y,
                width: esc_w,
                height: 1,
            },
            ScreenHit::Close,
        );
    }
    r
}

/// The cells a box's outline encloses: the ones its body fills.
pub(in crate::client) fn inside_outline(r: Rect) -> Rect {
    Rect {
        x: r.x + 1,
        y: r.y + 1,
        width: r.width.saturating_sub(2),
        height: r.height.saturating_sub(2),
    }
}

/// The ground under each cell of `r`'s top row, read before a box is drawn there.
pub(in crate::client) fn top_ground(buf: &Buffer, r: Rect) -> Vec<Color> {
    (r.x..r.right()).map(|x| buf[(x, r.y)].bg).collect()
}

/// What sits on a box's top border (a chip's caps, the words at its right) was drawn on the
/// `body`'s colour: put it on the ground that was `behind`, like the line it interrupts.
pub(in crate::client) fn border_on_ground(buf: &mut Buffer, r: Rect, body: Color, behind: &[Color]) {
    for (x, ground) in (r.x..r.right()).zip(behind) {
        let cell = &mut buf[(x, r.y)];
        if cell.bg == body {
            cell.set_bg(*ground);
        }
    }
}

pub(in crate::client) fn flatten_modals(app: &App, buf: &mut Buffer, t: &Theme) {
    let area = buf.area;
    for r in app.screen.modal_rects.iter().map(|r| r.intersection(area)) {
        for y in r.top()..r.bottom() {
            for x in r.left()..r.right() {
                let c = &mut buf[(x, y)];
                c.bg = match c.bg {
                    // A keycap or chip keeps its ground where a theme's chips share `card2`.
                    b if b == t.btn => b,
                    b if b == t.card || b == t.card2 => t.sidebar_bg,
                    b if b == t.sel_on(t.card) || b == t.sel_on(t.card2) => t.sel_on(t.sidebar_bg),
                    b if b == t.hover_on(t.card) || b == t.hover_on(t.card2) => t.hover_on(t.sidebar_bg),
                    b => b,
                };
            }
        }
    }
}

/// A modal's box: `─` top and bottom, `│` sides, corners by the setting.
pub(in crate::client) fn panel_box(buf: &mut Buffer, r: Rect, look: Look, edge: Style) {
    let (right_x, bottom) = (r.right() - 1, r.bottom() - 1);
    for x in r.x..r.right() {
        buf[(x, r.y)].set_symbol("─").set_style(edge);
        buf[(x, bottom)].set_symbol("─").set_style(edge);
    }
    for y in r.y + 1..bottom {
        buf[(r.x, y)].set_symbol("│").set_style(edge);
        buf[(right_x, y)].set_symbol("│").set_style(edge);
    }
    let [tl, tr, bl, br] = corners(look);
    buf[(r.x, r.y)].set_symbol(tl).set_style(edge);
    buf[(right_x, r.y)].set_symbol(tr).set_style(edge);
    buf[(r.x, bottom)].set_symbol(bl).set_style(edge);
    buf[(right_x, bottom)].set_symbol(br).set_style(edge);
}

/// A chip on a modal's top border: `segs` as they are, with caps on `ground` at both ends
/// when shapes are rounded in full.
fn header_chip(look: Look, segs: Vec<Seg>, ground: Color) -> Vec<Seg> {
    if look.caps {
        round_ends(segs, ground)
    } else {
        segs
    }
}

pub(in crate::client) fn sel_row(
    app: &App,
    buf: &mut Buffer,
    r: Rect,
    y: u16,
    sel: bool,
    t: &Theme,
) -> Color {
    let row = Rect {
        x: r.x + 1,
        y,
        width: r.width.saturating_sub(2),
        height: 1,
    };
    if sel {
        let bg = t.sel_on(t.card);
        row_pill(Look::of(&app.cfg.ui), buf, row.x, y, row.width, bg, t.card);
        put(
            buf,
            r.x + 2,
            y,
            &[seg(
                "▎",
                Style::default()
                    .fg(t.accent)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            )],
            r.right(),
        );
        bg
    } else {
        t.card
    }
}

pub(in crate::client) fn hints(t: &Theme, pairs: &[(&str, &str)]) -> Vec<Seg> {
    cap_hints(t, t.card, pairs)
}

/// A panel's key hints in a bar of their own: one row on a ground a step above the panel's,
/// the full width of `bar` with a column of padding, keycaps then what each does. It is the
/// last row of its panel so the actions are in the same place everywhere. `ground` is `card`
/// for a sheet on the app's background and `card2` inside a modal.
pub(in crate::client) fn action_bar(
    buf: &mut Buffer,
    bar: Rect,
    t: &Theme,
    ground: Color,
    keys: &[(&str, &str)],
) {
    let row = Rect { height: 1, ..bar };
    fill(buf, row, ground);
    let room = row.width.saturating_sub(2);
    put(
        buf,
        row.x + 1,
        row.y,
        &cap_hints_fit(t, ground, keys, room),
        row.right().saturating_sub(1),
    );
}

/// The action bar of a bordered modal at `panel`: the row above its bottom border, between its sides.
pub(in crate::client) fn panel_bar(
    buf: &mut Buffer,
    panel: Rect,
    t: &Theme,
    keys: &[(&str, &str)],
) {
    let bar = Rect {
        x: panel.x + 1,
        y: panel.bottom().saturating_sub(2),
        width: panel.width.saturating_sub(2),
        height: 1,
    };
    action_bar(buf, bar, t, t.card2, keys);
}

// Jump ----------------------------------------------------------------------------------------

pub(in crate::client) fn jump_list(model: &[Proj]) -> Vec<(Session, String, String, Color)> {
    let mut out = Vec::new();
    for st in [Status::Blocked, Status::Done] {
        let mut these = Vec::new();
        for p in model {
            for w in &p.wts {
                // A machine whose line is down cannot be answered, so what it last said waits
                // in the sidebar, not here.
                for s in w.sessions.iter().filter(|s| s.status == st && !s.down) {
                    these.push((s.clone(), p.name.clone(), w.name.clone(), p.color));
                }
            }
        }
        // Waiting longest first, this computer's before another machine's at the same moment.
        these.sort_by_key(|(s, ..)| (s.since, s.key.machine));
        out.extend(these);
    }
    // Only what needs you or finished: finding any session is Go to's job.
    out
}

// Open a folder ------------------------------------------------------------------------------

/// One folder as this computer's disk shows it, for the folder picker.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FolderRead {
    /// Its subfolders as (name, is a git checkout), by name.
    pub list: Vec<(String, bool)>,
    /// It is a checkout itself.
    pub repo: bool,
    /// The branch each subfolder that is a checkout is on, by name.
    pub branches: HashMap<String, String>,
    pub here_branch: Option<String>,
}

impl Finder {
    pub fn new(start: &Path) -> Finder {
        let sep = std::path::MAIN_SEPARATOR;
        let mut f = Finder {
            q: format!("{}{sep}", tilde(start)),
            sel: 0,
            dir: PathBuf::new(),
            list: Vec::new(),
            here_repo: false,
            wanted: None,
            for_setting: None,
            machine: MachineId::LOCAL,
            tag: 0,
            waiting: false,
            abs: None,
            missing: false,
            can_create: true,
            making: None,
            make_failed: None,
            branches: HashMap::new(),
            here_branch: None,
            git_tag: 0,
        };
        f.refresh();
        f
    }

    /// The folders of another machine, from its home folder.
    pub fn on(machine: MachineId) -> Finder {
        let mut f = Finder::new(Path::new(""));
        f.machine = machine;
        f.q = "~/".into();
        f.dir = PathBuf::new();
        f.wanted = None;
        f.can_create = false;
        f.refresh();
        f
    }

    /// The folders are another machine's.
    pub fn remote(&self) -> bool {
        self.machine != MachineId::LOCAL
    }

    /// What separates folders in what is typed: `/` on another machine, whatever it runs.
    pub fn sep(&self) -> char {
        if self.remote() { '/' } else { std::path::MAIN_SEPARATOR }
    }

    /// A folder as it is typed back into the box.
    pub fn spelled(&self, p: &Path) -> String {
        if self.remote() { p.display().to_string() } else { tilde(p) }
    }

    /// The subfolders of `dir` as (name, is a git repo), whether `dir` is one, and the branch
    /// each checkout is on. Reads the disk: run it off the UI thread.
    pub(in crate::client) fn list_folders(dir: &Path) -> FolderRead {
        let mut list: Vec<(String, bool)> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| !n.starts_with('.') && !n.starts_with('$'))
                    .map(|n| {
                        let repo = dir.join(&n).join(".git").exists();
                        (n, repo)
                    })
                    .collect()
            })
            .unwrap_or_default();
        list.sort_by_key(|(n, _)| n.to_lowercase());
        // Only a folder with its own `.git` is asked: `head` would otherwise find the checkout above it.
        let branch_of = |folder: &Path| crate::gitfs::head(folder).map(|h| h.branch);
        let branches = list
            .iter()
            .filter(|(_, repo)| *repo)
            .filter_map(|(n, _)| Some((n.clone(), branch_of(&dir.join(n))?)))
            .collect();
        let repo = dir.join(".git").exists();
        let here_branch = if repo { branch_of(dir) } else { None };
        FolderRead { list, repo, branches, here_branch }
    }

    /// The listing read for `dir`, unless another folder was typed while it was read.
    pub(in crate::client) fn listed(&mut self, dir: &Path, read: FolderRead) -> bool {
        if self.dir != dir {
            return false;
        }
        (self.list, self.here_repo) = (read.list, read.repo);
        (self.branches, self.here_branch) = (read.branches, read.here_branch);
        self.sel = self.sel.min(self.choices().saturating_sub(1));
        true
    }

    /// The branch a checkout listed here is on, or the folder's own for `.`, when known.
    pub fn branch_of(&self, name: &str) -> Option<&str> {
        match name {
            "." => self.here_branch.as_deref(),
            _ => self.branches.get(name).map(String::as_str),
        }
    }

    /// Another machine's answer to listing `tag`, unless a later folder was asked for since.
    pub(in crate::client) fn listed_remote(&mut self, tag: u64, listing: crate::protocol::FolderListing) -> bool {
        if !self.remote() || tag != self.tag {
            return false;
        }
        let entries: Vec<(String, Option<String>)> = listing
            .entries
            .into_iter()
            .map(|e| (crate::hidden::sanitize(&e.name, false), e.git.map(|b| crate::hidden::sanitize(&b, false))))
            .filter(|(n, _)| !n.is_empty() && !n.contains(['/', '\\']))
            .collect();
        let mut list: Vec<(String, bool)> = entries.iter().map(|(n, git)| (n.clone(), git.is_some())).collect();
        list.sort_by_key(|(n, _)| n.to_lowercase());
        self.list = list;
        self.branches = entries.into_iter().filter_map(|(n, git)| Some((n, git.filter(|b| !b.is_empty())?))).collect();
        // Whether the folder itself is a checkout is its machine's to say (`folder_git_arrived`).
        self.here_repo = false;
        self.here_branch = None;
        self.waiting = false;
        self.missing = !listing.exists;
        self.can_create = listing.exists && listing.can_create;
        self.abs = Some(crate::hidden::sanitize(&listing.path, false)).filter(|p| !p.is_empty());
        self.sel = self.sel.min(self.choices().saturating_sub(1));
        true
    }

    /// The typed text as (folder, the part being typed in it).
    pub(in crate::client) fn split(&self) -> (PathBuf, String) {
        if self.remote() {
            return self.split_remote();
        }
        let sep = std::path::MAIN_SEPARATOR;
        let mut q = self.q.replace(['/', '\\'], &sep.to_string());
        if let Some(rest) = q.strip_prefix("cd ") {
            q = rest.to_string();
        }
        let home = directories::BaseDirs::new()
            .map(|d| d.home_dir().to_path_buf())
            .unwrap_or_default();
        let full = if let Some(rest) = q.strip_prefix('~') {
            format!("{}{rest}", home.display())
        } else if Path::new(&q).is_absolute() || q.get(1..2) == Some(":") {
            q
        } else {
            format!("{}{sep}{q}", home.display())
        };
        let (dir, part) = match full.rfind(sep) {
            Some(i) => (&full[..=i], full[i + 1..].to_string()),
            None => (full.as_str(), String::new()),
        };
        (normalize(Path::new(dir)), part)
    }

    /// `split` for another machine: its home stays `~` for its daemon to read, a path is
    /// absolute or under that home, and `..` is worked out in the text.
    fn split_remote(&self) -> (PathBuf, String) {
        let mut q = self.q.replace('\\', "/");
        if let Some(rest) = q.strip_prefix("cd ") {
            q = rest.to_string();
        }
        let full = if q.starts_with('~') || q.starts_with('/') || q.get(1..2) == Some(":") {
            q
        } else {
            format!("~/{q}")
        };
        let (dir, part) = match full.rfind('/') {
            Some(i) => (&full[..=i], full[i + 1..].to_string()),
            None => (full.as_str(), String::new()),
        };
        (PathBuf::from(remote_normalize(dir)), part)
    }

    /// Follow the text to the folder being typed in. A new folder is not listed here: this
    /// runs on every key and the folder can be large or on a slow disk, so it is asked for
    /// (`wanted`) and its subfolders show when they arrive.
    pub fn refresh(&mut self) {
        let (dir, _) = self.split();
        if dir != self.dir {
            self.list.clear();
            self.branches.clear();
            self.here_branch = None;
            self.here_repo = false;
            self.abs = None;
            self.missing = false;
            self.waiting = self.remote();
            // Another machine says again, for this folder, whether it makes folders here.
            self.can_create = !self.remote();
            self.wanted = Some(dir.clone());
            self.dir = dir;
        }
        self.sel = self.sel.min(self.choices().saturating_sub(1));
    }

    /// The name typed in the folder shown, when it can be made there as a new folder: a valid
    /// name (`folder_name::problem`) that no listed folder has, on a machine that makes folders,
    /// with no other being made. Its row comes after the folders.
    pub fn new_folder(&self) -> Option<String> {
        let (dir, part) = self.split();
        let listed = dir == self.dir && !(self.remote() && (self.waiting || self.missing));
        let taken = self.list.iter().any(|(n, _)| n.eq_ignore_ascii_case(&part));
        let fine = maitty_shared::folder_name::problem(&part).is_none();
        (listed && self.can_create && self.making.is_none() && !taken && fine).then_some(part)
    }

    /// How many rows can be chosen: the folders, and the new folder after them.
    pub fn choices(&self) -> usize {
        self.rows().len() + usize::from(self.new_folder().is_some())
    }

    /// The folder a new one is made in, as its machine's daemon reads it.
    pub fn parent_for_new(&self) -> String {
        match &self.abs {
            Some(abs) if self.remote() => abs.clone(),
            _ => self.dir.display().to_string(),
        }
    }

    /// Rows shown: "." (open this folder), ".." (up), then matching subfolders.
    pub fn rows(&self) -> Vec<(String, PathBuf, bool)> {
        let (dir, part) = self.split();
        // Another machine's folder as its daemon spelled it, once it has answered for it.
        let base = match &self.abs {
            Some(abs) if self.remote() && dir == self.dir => PathBuf::from(abs),
            _ => dir.clone(),
        };
        let join = |n: &str| -> PathBuf {
            if self.remote() {
                let b = base.display().to_string();
                PathBuf::from(format!("{}/{n}", b.trim_end_matches('/')))
            } else {
                base.join(n)
            }
        };
        let parent = if self.remote() {
            remote_parent(&base.display().to_string()).map(PathBuf::from)
        } else {
            base.parent().map(Path::to_path_buf)
        };
        let p = part.to_lowercase();
        let fuzzy = |n: &str| {
            let mut it = p.chars().peekable();
            for c in n.to_lowercase().chars() {
                if it.peek() == Some(&c) {
                    it.next();
                }
            }
            it.peek().is_none()
        };
        let mut out = Vec::new();
        if part.is_empty() {
            out.push((".".to_string(), base.clone(), self.here_repo && dir == self.dir));
        }
        if let Some(up) = parent.filter(|_| part.is_empty() || "..".starts_with(&part)) {
            out.push(("..".to_string(), up, false));
        }
        let mut kids: Vec<_> = self
            .list
            .iter()
            .filter(|(n, _)| part == ".." || fuzzy(n))
            .collect();
        kids.sort_by_key(|(n, _)| !n.to_lowercase().starts_with(&p));
        out.extend(kids.into_iter().map(|(n, repo)| (n.clone(), join(n), *repo)));
        out
    }

    /// The rest of the selected name, shown greyed after what's typed.
    pub(in crate::client) fn ghost(&self) -> String {
        let (_, part) = self.split();
        let rows = self.rows();
        match rows.get(self.sel) {
            Some((n, ..))
                if !part.is_empty() && n.to_lowercase().starts_with(&part.to_lowercase()) =>
            {
                n[part.len()..].to_string()
            }
            _ => String::new(),
        }
    }
}

/// The questions for other machines' folder listings; each answer names the one it answers.
static NEXT_LISTING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub(in crate::client) fn next_listing_tag() -> u64 {
    NEXT_LISTING.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Another machine's path with `.` and `..` worked out, its start (`/`, `~`, `C:`) kept.
pub(in crate::client) fn remote_normalize(p: &str) -> String {
    let rooted = p.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for (i, c) in p.split('/').enumerate() {
        match c {
            "" | "." => {}
            ".." if parts.len() > usize::from(!rooted) => {
                parts.pop();
            }
            ".." if rooted || i > 0 => {}
            c => parts.push(c),
        }
    }
    let joined = parts.join("/");
    if rooted { format!("/{joined}") } else { joined }
}

/// The folder above another machine's `p`; none at its top (`/`, `~` before it is spelled out, `C:`).
pub(in crate::client) fn remote_parent(p: &str) -> Option<String> {
    let p = p.trim_end_matches('/');
    let i = p.rfind('/')?;
    Some(if i == 0 { "/".to_string() } else { p[..i].to_string() })
}

/// Resolve `.` and `..` without touching the disk.
pub(in crate::client) fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                if out.parent().is_some() {
                    out.pop();
                }
            }
            std::path::Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// The most of a branch's name the folder picker shows beside a checkout.
const BRANCH_SHOWN_CHARS: usize = 20;

pub(in crate::client) fn draw_finder(
    app: &mut App,
    f: &mut Frame,
    area: Rect,
    t: &Theme,
    fd: &Finder,
) {
    let buf = f.buffer_mut();
    dim_all(app, buf, area, t);
    let title = if fd.for_setting.is_some() {
        "Choose the start folder".to_string()
    } else if fd.remote() {
        format!("Open a folder on {}", crate::hidden::sanitize(app.machine_name(fd.machine), false))
    } else {
        "Open a folder".to_string()
    };
    let r = panel(app, buf, area, 92, 24, &title, &[], t);
    let input = Rect {
        x: r.x + 1,
        y: r.y + 2,
        width: r.width - 2,
        height: 1,
    };
    strip(buf, input, t.card2);
    let s = Style::default().bg(t.card2);
    // A long path shows its end, where you're typing.
    let room = r.width.saturating_sub(10) as usize;
    let ghost = fd.ghost();
    let q = if fd.q.width() + ghost.width() > room {
        let tail: String =
            fd.q.chars()
                .rev()
                .take(room.saturating_sub(ghost.width() + 1))
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
        format!("…{tail}")
    } else {
        fd.q.clone()
    };
    put(
        buf,
        r.x + 3,
        input.y,
        &[
            seg("› ", s.fg(t.accent).add_modifier(Modifier::BOLD)),
            seg(q, s.fg(t.strong)),
            seg(ghost, s.fg(t.muted)),
            seg("█", s.fg(t.accent)),
        ],
        r.right() - 1,
    );
    let c = Style::default().bg(t.card);
    put(
        buf,
        r.x + 3,
        r.y + 3,
        &[
            seg("type a path, ", c.fg(t.muted)),
            seg("cd ..", c.fg(t.text)),
            seg(" works too · fuzzy: ", c.fg(t.muted)),
            seg(if fd.remote() { "~/c/sa" } else { "~\\c\\sa" }, c.fg(t.text)),
            seg(if fd.remote() { " finds ~/code/shop-api" } else { " finds ~\\code\\shop-api" }, c.fg(t.muted)),
        ],
        r.right(),
    );
    put(
        buf,
        r.x + 3,
        r.y + 5,
        &[seg(
            match &fd.abs {
                Some(abs) => abs.clone(),
                None => fd.spelled(&fd.dir),
            },
            c.fg(t.muted).add_modifier(Modifier::BOLD),
        )],
        r.right(),
    );
    let model = app.screen_model();
    let rows = fd.rows();
    // The shown folder's own branch is only its own once its listing is the one shown.
    let dir_listed = fd.split().0 == fd.dir;
    let max = (r.height.saturating_sub(9)) as usize;
    let start = fd.sel.saturating_sub(max.saturating_sub(1));
    for (i, (n, path, repo)) in rows.iter().enumerate().skip(start).take(max) {
        let y = r.y + 6 + (i - start) as u16;
        let sel = i == fd.sel;
        let bg = sel_row(app, buf, r, y, sel, t);
        let st = Style::default().bg(bg);
        let open = model.iter().any(|p| path_key(&p.path) == path_key(path));
        let (icon, label) = match n.as_str() {
            "." => ("◇ ", format!("open {} here", folder_name(path))),
            ".." => ("↰ ", format!(".. (up to {})", fd.spelled(path))),
            _ => (if *repo { "◆ " } else { "▸ " }, n.clone()),
        };
        let mut ls = st.fg(if sel { t.strong } else { t.fg });
        if sel {
            ls = ls.add_modifier(Modifier::BOLD);
        }
        put(
            buf,
            r.x + 3,
            y,
            &[
                seg(
                    icon,
                    st.fg(if *repo || n == "." { t.accent } else { t.muted }),
                ),
                seg(label, ls),
            ],
            r.right() - 30,
        );
        let branch = fd.branch_of(n).filter(|_| *repo && (n != "." || dir_listed));
        let tag = if open {
            "has sessions".to_string()
        } else if let Some(branch) = branch {
            let short: String = branch.chars().take(BRANCH_SHOWN_CHARS).collect();
            let cut = if short.len() < branch.len() { "…" } else { "" };
            format!("git · {short}{cut}")
        } else if *repo || n == "." {
            if *repo { "git repo · opens as a project" } else { "opens as a project" }.to_string()
        } else if n == ".." {
            String::new()
        } else {
            "folder".to_string()
        };
        put(
            buf,
            r.right().saturating_sub(3 + tag.width() as u16),
            y,
            &[seg(tag, st.fg(if open { t.accent } else { t.muted }))],
            r.right(),
        );
        hit(
            app,
            Rect {
                x: r.x + 1,
                y,
                width: r.width - 2,
                height: 1,
            },
            ScreenHit::FinderPick(i),
        );
    }
    // A name that matches no folder here can be made as one, in the row after the folders.
    let new_folder = fd.new_folder();
    let making = fd.making.as_ref().map(|(_, name)| name.clone());
    let shown = rows.len() + usize::from(new_folder.is_some() || making.is_some());
    if let Some(name) = new_folder.clone().or(making.clone())
        && let Some(at) = rows.len().checked_sub(start).filter(|at| *at < max)
    {
        let y = r.y + 6 + at as u16;
        let sel = rows.len() == fd.sel && making.is_none();
        let bg = sel_row(app, buf, r, y, sel, t);
        let st = Style::default().bg(bg);
        let mut ls = st.fg(if sel { t.strong } else { t.fg });
        if sel {
            ls = ls.add_modifier(Modifier::BOLD);
        }
        put(buf, r.x + 3, y, &[seg("+ ", st.fg(t.accent)), seg(format!("new folder {name}"), ls)], r.right() - 30);
        let tag = if making.is_some() { "making…".to_string() } else { format!("makes it in {}", folder_name(Path::new(&fd.parent_for_new()))) };
        let tag: String = tag.chars().take(26).collect();
        put(buf, r.right().saturating_sub(3 + tag.width() as u16), y, &[seg(tag, st.fg(t.muted))], r.right());
        if making.is_none() {
            hit(app, Rect { x: r.x + 1, y, width: r.width - 2, height: 1 }, ScreenHit::FinderPick(rows.len()));
        }
    }
    if let Some(why) = &fd.make_failed {
        let y = r.y + 6 + shown.min(max) as u16;
        put(buf, r.x + 3, y, &[seg(why.clone(), c.fg(t.err))], r.right());
    } else if fd.remote() && (fd.waiting || fd.missing) {
        let say = if fd.waiting {
            format!("reading {}…", crate::hidden::sanitize(app.machine_name(fd.machine), false))
        } else {
            "no such folder there".to_string()
        };
        let y = r.y + 6 + rows.len().min(max) as u16;
        put(
            buf,
            r.x + 3,
            y,
            &[seg(say, c.fg(t.muted).add_modifier(Modifier::ITALIC))],
            r.right(),
        );
    } else if shown == 0 {
        put(
            buf,
            r.x + 3,
            r.y + 6,
            &[seg(
                "nothing matches here",
                c.fg(t.muted).add_modifier(Modifier::ITALIC),
            )],
            r.right(),
        );
    }
    panel_bar(
        buf,
        r,
        t,
        &[
            ("Tab", "complete"),
            ("Enter", "open"),
            ("↑↓", "choose"),
            ("Backspace", "edit"),
            ("Esc", "close"),
        ],
    );
}

// New pane ----------------------------------------------------------------------------------

pub(in crate::client) fn np_agents(app: &App, _project: usize) -> Vec<String> {
    let mut v: Vec<String> = app
        .cfg
        .quick
        .agents
        .iter()
        .map(|a| a.name.clone())
        .collect();
    for a in ["claude", "codex", "gemini"] {
        if !v.iter().any(|x| x == a) {
            v.push(a.into());
        }
    }
    v.push("shell".into());
    v.extend(
        app.cfg
            .recipes
            .iter()
            .filter(|r| !r.run.is_empty())
            .map(|r| format!("⚙ {}", r.name)),
    );
    v.extend(app.cfg.presets.iter().map(|p| format!("★ {}", p.name)));

    v
}

pub(in crate::client) fn preset_of<'a>(
    app: &'a App,
    run: &str,
) -> Option<&'a crate::config::Preset> {
    let name = run.strip_prefix("★ ")?;
    app.cfg.presets.iter().find(|p| p.name == name)
}

/// Where a new agent can go in a git project: the three kinds, then its worktrees by name.
pub(in crate::client) fn np_places(p: &Proj) -> Vec<String> {
    let mut v: Vec<String> = ["new worktree", "new branch", "this branch"]
        .map(String::from)
        .to_vec();
    v.extend(
        p.wts
            .iter()
            .filter(|w| !w.main)
            .map(|w| format!("⌥ {}", w.name)),
    );
    v
}

/// A popup with a query row and a scrolling list under it: dims the screen, draws the
/// panel and the query (with `hint` while it's empty), and returns where the rows go and
/// the first one on screen (so `sel` stays visible).
#[allow(clippy::too_many_arguments)]
pub(in crate::client) fn query_list(
    app: &mut App,
    buf: &mut Buffer,
    area: Rect,
    t: &Theme,
    title: &str,
    w: u16,
    rows: usize,
    query: &str,
    hint: &str,
    sel: usize,
) -> (Rect, Rect, usize) {
    dim_all(app, buf, area, t);
    let h = (rows as u16 + 8).max(12).min(area.height.saturating_sub(4));
    let r = panel(app, buf, area, w, h, title, &[], t);
    let q = Rect {
        x: r.x + 1,
        y: r.y + 2,
        width: r.width.saturating_sub(2),
        height: 1,
    };
    strip(buf, q, t.card2);
    let s2 = Style::default().bg(t.card2);
    let mut qs = vec![
        seg("› ", s2.fg(t.accent).add_modifier(Modifier::BOLD)),
        seg(query.to_string(), s2.fg(t.strong)),
        seg("█", s2.fg(t.accent)),
    ];
    if query.is_empty() {
        qs.push(seg(format!(" {hint}"), s2.fg(t.muted)));
    }
    put(buf, r.x + 3, q.y, &qs, r.right().saturating_sub(2));
    let list = Rect {
        x: r.x + 1,
        y: r.y + 4,
        width: r.width.saturating_sub(2),
        height: r.height.saturating_sub(7),
    };
    let start = sel.saturating_sub(list.height.saturating_sub(1) as usize);
    (r, list, start)
}

/// One row of a `query_list`: its background (highlighted when selected) and the selection
/// marker. Returns the style to draw its text with.
pub(in crate::client) fn list_row(
    app: &App,
    buf: &mut Buffer,
    rr: Rect,
    on: bool,
    t: &Theme,
) -> Style {
    let bg = if on { t.sel_on(t.card) } else { t.card };
    if bg == t.card {
        fill(buf, rr, bg);
    } else {
        row_pill(Look::of(&app.cfg.ui), buf, rr.x, rr.y, rr.width, bg, t.card);
    }
    let st = Style::default().bg(bg);
    if on {
        put(
            buf,
            rr.x + 1,
            rr.y,
            &[seg("▎", st.fg(t.accent).add_modifier(Modifier::BOLD))],
            rr.right(),
        );
    }
    st
}

/// Go to's rows. With nothing typed it opens on what needs you (the Inbox): agents asking,
/// ones that finished, pull requests that need you; then every session by project. Typing
/// finds any session.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) enum GoRow {
    /// A section's heading (not a row you pick).
    Head(&'static str),
    /// An agent asking you: its question and answers on the line.
    Ask(ClientTerm),
    /// One that finished and you haven't looked at: what it said.
    Done(ClientTerm),
    /// Two checkouts changed the same file (index into `heads_up`).
    Heads(usize),
    /// One whose check failed: the result and the first failing output line.
    Failed(ClientTerm),
    /// One whose check could not run: the work was never checked.
    NotRun(ClientTerm),
    /// One whose repo-supplied check command waits for you to allow it.
    Approve(ClientTerm),
    /// A working agent gone silent: it may be stuck.
    Quiet(ClientTerm),
    /// One whose last command ended in failure (`TermInfo.exit`).
    Exited(ClientTerm),
    Sess(usize, ClientTerm),
}

impl GoRow {
    pub fn term(&self) -> Option<ClientTerm> {
        match self {
            GoRow::Ask(t)
            | GoRow::Done(t)
            | GoRow::Failed(t)
            | GoRow::NotRun(t)
            | GoRow::Approve(t)
            | GoRow::Quiet(t)
            | GoRow::Exited(t)
            | GoRow::Sess(_, t) => Some(*t),
            GoRow::Head(_) | GoRow::Heads(_) => None,
        }
    }

    pub fn pickable(&self) -> bool {
        !matches!(self, GoRow::Head(_))
    }
}

pub(in crate::client) fn goto_rows(model: &[Proj], q: &str, heads: usize) -> Vec<GoRow> {
    let q = q.trim();
    let mut out = Vec::new();
    if q.is_empty() {
        return super::inbox::inbox_rows(model, heads);
    }
    // Typed: every session it matches (by name, agent, title or folder), most urgent first.
    let hit = |text: &str| crate::client::files::fuzzy(q, text).is_some();
    let mut found: Vec<(usize, &Session)> = model
        .iter()
        .enumerate()
        .flat_map(|(pi, p)| p.sessions().map(move |s| (pi, s)))
        .filter(|(pi, s)| {
            hit(&model[*pi].name)
                || hit(&format!(
                    "{} {} {} {}",
                    model[*pi].name, s.name, s.agent, s.title
                ))
        })
        .collect();
    found.sort_by_key(|(_, s)| (rank(s.status), s.key));
    found.dedup_by_key(|(_, s)| s.key);
    out.push(GoRow::Head("FOUND"));
    out.extend(
        found
            .into_iter()
            .filter_map(|(pi, s)| s.native_term.map(|id| GoRow::Sess(pi, id))),
    );
    out
}

pub(in crate::client) fn draw_history(
    app: &mut App,
    f: &mut Frame,
    area: Rect,
    t: &Theme,
    sel: usize,
) {
    let items: Vec<(u64, Option<ClientTerm>, char, String)> =
        app.history.iter().rev().cloned().collect();
    let buf = f.buffer_mut();
    dim_all(app, buf, area, t);
    let h = (items.len() as u16 + 7)
        .max(10)
        .min(area.height.saturating_sub(4));
    let r = panel(app, buf, area, 104, h, "What happened", &[], t);
    let c = Style::default().bg(t.card);
    let list = Rect {
        x: r.x + 1,
        y: r.y + 2,
        width: r.width - 2,
        height: r.height.saturating_sub(5),
    };
    if items.is_empty() {
        put(
            buf,
            list.x + 2,
            list.y,
            &[seg(
                "nothing yet: agents finishing, asking and ringing show up here",
                c.fg(t.muted),
            )],
            list.right(),
        );
    }
    let start = sel.saturating_sub(list.height.saturating_sub(1) as usize);
    for (i, (at, term, kind, text)) in items
        .iter()
        .enumerate()
        .skip(start)
        .take(list.height as usize)
    {
        let y = list.y + (i - start) as u16;
        let row = Rect {
            y,
            height: 1,
            ..list
        };
        let on = i == sel;
        let bg = if on { t.sel_on(t.card) } else { t.card };
        fill(buf, row, bg);
        let st = Style::default().bg(bg);
        if on {
            put(
                buf,
                row.x,
                y,
                &[seg(">", st.fg(t.accent).add_modifier(Modifier::BOLD))],
                row.right(),
            );
        }
        let (g, gc) = match kind {
            '!' => ("●", t.blocked),
            '✓' => ("✓", t.done),
            'x' => ("✕", t.err),
            _ => ("·", t.muted),
        };
        let gone = term.is_some_and(|tm| app.term_info(tm).is_none());
        put(
            buf,
            row.x + 2,
            y,
            &[
                seg(format!("{:>4}  ", age(*at)), st.fg(t.muted)),
                seg(format!("{g} "), st.fg(gc).add_modifier(Modifier::BOLD)),
                seg(
                    truncate(text, (row.width as usize).saturating_sub(18)),
                    st.fg(if gone { t.muted } else { t.text }),
                ),
            ],
            row.right() - 1,
        );
        hit(app, row, ScreenHit::HistRow(i));
    }
    panel_bar(
        buf,
        r,
        t,
        &[("Enter", "go to it"), ("c", "clear"), ("Esc", "close")],
    );
}
