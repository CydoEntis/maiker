//! The "while you were away" list (`client::away`): one line per agent, those that need you first,
//! each with its number to jump to it.

use super::*;
use super::side::put_cut;
use crate::client::away::{AwayRow, away_for, did};

/// The widest the list grows.
const AWAY_W: u16 = 96;
/// Rows with a number of their own; the rest are reached with ↑↓.
const NUMBERED: usize = 9;

pub(in crate::client) fn draw_away(app: &mut App, f: &mut Frame, area: Rect, t: &Theme, rows: &[AwayRow], gone: u64, sel: usize) {
    let names: Vec<String> = rows.iter().map(|row| app.session_name(row.term)).collect();
    let places: Vec<String> = rows.iter().map(|row| app.machine_name(row.term.machine).to_string()).collect();
    let buf = f.buffer_mut();
    dim_all(app, buf, area, t);
    let h = (rows.len() as u16 * 2 + 6).clamp(9, area.height.saturating_sub(2));
    let r = panel(app, buf, area, AWAY_W, h, &format!("while you were away · {}", away_for(gone)), &[], t);
    let ground = Style::default().bg(t.card);
    let (x, end) = (r.x + 3, r.right().saturating_sub(3));
    panel_bar(buf, r, t, &[("1-9", "jump"), ("↑↓ Enter", "pick"), ("Esc", "close")]);
    let fits = (r.height.saturating_sub(5) / 2) as usize;
    let top = sel.saturating_sub(fits.saturating_sub(1));
    for (k, (i, row)) in rows.iter().enumerate().skip(top).take(fits).enumerate() {
        let y = r.y + 2 + k as u16 * 2;
        let picked = i == sel;
        let key = if i < NUMBERED { format!("{} ", i + 1) } else { "  ".to_string() };
        let mark = if row.needs.is_some() { seg("! ", ground.fg(t.blocked)) } else { seg("· ", ground.fg(t.muted)) };
        let name_style = if picked { ground.fg(t.strong).add_modifier(Modifier::BOLD | Modifier::REVERSED) } else { ground.fg(t.strong).add_modifier(Modifier::BOLD) };
        put_cut(
            buf,
            x,
            y,
            vec![seg(key, ground.fg(t.accent)), mark, seg(names[i].clone(), name_style), seg(format!("  {}", places[i]), ground.fg(t.muted))],
            end,
        );
        let said = match &row.needs {
            Some(why) if why.is_empty() => vec![seg("needs you", ground.fg(t.blocked)), seg(format!("  · {}", did(row)), ground.fg(t.muted))],
            Some(why) => vec![seg("needs you: ", ground.fg(t.blocked)), seg(why.clone(), ground.fg(t.text)), seg(format!("  · {}", did(row)), ground.fg(t.muted))],
            None => vec![seg(did(row), ground.fg(t.text))],
        };
        put_cut(buf, x + 4, y + 1, said, end);
    }
}
