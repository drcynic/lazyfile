//! Rendering.
use crate::app::*;
use crate::dates;
use crate::listing::human_size;
use crate::theme::*;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState};
use std::path::Path;
use std::time::SystemTime;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub fn fg(c: Color) -> Style {
    Style::default().fg(c)
}

/// Cut `s` to `max` columns, with "…" when cut.
pub fn trunc(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0;
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}


/// A path too long for `max` columns, folded in the middle between whole folders: where
/// it starts and where it ends (the name always, from a `/`) take a folder in turn while
/// one fits ("project/build/…/licenses/file.pdf"). The characters to show by index into
/// `path`; None is the "…".
pub fn fold_path(path: &str, max: usize) -> Vec<Option<usize>> {
    let chars: Vec<char> = path.chars().collect();
    let w = |r: &[char]| r.iter().map(|c| c.width().unwrap_or(0)).sum::<usize>();
    if w(&chars) <= max {
        return (0..chars.len()).map(Some).collect();
    }
    let name_start = chars.iter().rposition(|&c| c == '/').map_or(0, |i| i + 1);
    // the name alone fills it: its end, as before ("…name")
    let head_room = max / 4;
    if max < 12 || w(&chars[name_start..]) + 1 >= max - head_room.min(8) {
        let mut start = chars.len();
        while start > 0 && w(&chars[start - 1..]) < max {
            start -= 1;
        }
        return std::iter::once(None).chain((start..chars.len()).map(Some)).collect();
    }
    // the whole name always, with the `/` before it ("…/file.pdf"; the check above leaves
    // room for it and the "…"); then a folder for the start, one for the end, in turn,
    // while one fits. Never a folder cut in two: what is shown is what is there.
    let (mut end, mut start) = (0, name_start.saturating_sub(1));
    let fits = |end: usize, start: usize| w(&chars[..end]) + 1 + w(&chars[start..]) <= max;
    loop {
        let mut grew = false;
        if let Some(i) = chars[end..start].iter().position(|&c| c == '/')
            && fits(end + i + 1, start)
        {
            end += i + 1; // "project/" → "project/build/"
            grew = true;
        }
        if let Some(j) = chars[end..start].iter().rposition(|&c| c == '/')
            && fits(end, end + j)
        {
            start = end + j; // "/licenses/…" → "/doc/licenses/…"
            grew = true;
        }
        if !grew {
            break;
        }
    }
    (0..end).map(Some).chain(std::iter::once(None)).chain((start..chars.len()).map(Some)).collect()
}

/// A path in lines of at most `room` characters, broken after a `/` where it can be (a
/// longer name is broken where it must).
pub fn wrap_path(path: &str, room: usize) -> Vec<String> {
    let mut lines: Vec<String> = vec![String::new()];
    for part in path.split_inclusive('/') {
        let n = part.chars().count();
        let cur = lines.last().map_or(0, |l| l.chars().count());
        if cur > 0 && cur + n > room {
            lines.push(String::new());
        }
        for c in part.chars() {
            if lines.last().is_some_and(|l| l.chars().count() >= room) {
                lines.push(String::new());
            }
            lines.last_mut().expect("one at least").push(c);
        }
    }
    lines
}

/// Cut `s` to `max` columns in the middle ("long…name.txt"), keeping the extension visible.
pub fn trunc_middle(s: &str, max: usize) -> String {
    if s.width() <= max || max < 6 {
        return trunc(s, max);
    }
    let chars: Vec<char> = s.chars().collect();
    let tail_n = (max / 3).max(4);
    let tail: String = chars[chars.len().saturating_sub(tail_n)..].iter().collect();
    let head = trunc(&chars[..chars.len() - tail_n].iter().collect::<String>(), max - tail.width());
    format!("{head}{tail}")
}

pub fn panel_block(color: Color) -> Block<'static> {
    Block::bordered().border_type(BorderType::Rounded).border_style(fg(color))
}

/// Right-aligned "┤ text ├" segments for a border.
pub fn segs(parts: &[(String, Color)], border: Color) -> Line<'static> {
    // set into the bottom rule: " a · b · c " (no brackets), a bit of rule after
    let mut spans = Vec::new();
    for (i, (t, c)) in parts.iter().enumerate() {
        spans.push(Span::styled(if i == 0 { " " } else { " · " }, fg(blend(border, BASE, 0.6))));
        spans.push(Span::styled(t.clone(), fg(*c)));
    }
    if !spans.is_empty() {
        spans.push(Span::raw(" "));
        spans.push(Span::styled("─", fg(border)));
    }
    Line::from(spans).right_aligned()
}

/// `~/…` for paths in the home folder; parted by `/` on every system (Windows takes
/// `C:/Users` as well as `C:\Users`, and one separator keeps titles and paths alike).
pub fn tilde(p: &Path) -> String {
    let t = match dirs::home_dir().and_then(|h| p.strip_prefix(&h).ok().map(|r| r.display().to_string())) {
        Some(rest) if rest.is_empty() => "~".into(),
        Some(rest) => format!("~/{rest}"),
        None => p.display().to_string(),
    };
    if cfg!(windows) {
        // the drive letter as Windows shows it, "C:" (a typed "c:" stays the folder)
        let mut t = t.replace('\\', "/");
        if t.as_bytes().get(1) == Some(&b':') && t.as_bytes()[0].is_ascii_lowercase() {
            t[..1].make_ascii_uppercase();
        }
        t
    } else {
        t
    }
}

pub fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h }
}

pub fn draw(f: &mut Frame, app: &mut App) {
    draw_all(f, app);
    // the window without the focus, like an inactive window: the frames go quiet gray
    // and the cursor bar faint, so the eye sees at once that keys don't go here; the
    // content only a little muted (still readable); and it's said in the footer
    if !app.focused {
        let cursor = cursor_bg();
        for cell in f.buffer_mut().content.iter_mut() {
            let frame = cell.symbol().chars().next().is_some_and(|c| ('\u{2500}'..='\u{257f}').contains(&c));
            if frame {
                cell.fg = blend(OVERLAY0, BASE, 0.45);
            } else {
                cell.fg = unfocused(cell.fg, 0.85);
            }
            cell.bg = if cell.bg == cursor { blend(cursor, BASE, 0.35) } else { unfocused(cell.bg, 0.9) };
        }
        let area = f.area();
        let label = " ○ not focused ";
        let r = Rect { x: area.x, y: area.bottom().saturating_sub(1), width: (label.width() as u16).min(area.width), height: 1.min(area.height) };
        f.render_widget(Paragraph::new(Span::styled(label, fg(unfocused(TEXT, 0.85)).bg(SURFACE0))), r);
        // not half a key hint after it: blank up to the next gap ("  ")
        let buf = f.buffer_mut();
        let mut x = r.right();
        while x + 1 < area.right() && !(buf[(x, r.y)].symbol() == " " && buf[(x + 1, r.y)].symbol() == " ") {
            buf[(x, r.y)].set_symbol(" ");
            x += 1;
        }
    }
}

/// A color as the window without the focus shows it: some of its color gone, and `keep`
/// of the way from the background to it.
pub fn unfocused(c: Color, keep: f32) -> Color {
    let Color::Rgb(r, g, b) = c else { return c };
    let l = (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32).round() as u8;
    blend(blend(c, Color::Rgb(l, l, l), 0.6), BASE, keep)
}

fn draw_all(f: &mut Frame, app: &mut App) {
    let area = f.area();
    app.image_slot = None;
    f.render_widget(Block::default().style(Style::default().bg(BASE).fg(TEXT)), area);
    // the command line (`:`), once opened, sits above the footer
    let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(u16::from(app.cmd_shown)), Constraint::Length(1)]).split(area);
    let (main, cmd_row, footer) = (rows[0], rows[1], rows[2]);
    app.hits.width = area.width;
    app.hits.panel = Rect::default();
    // the history list (Alt+↓) takes its own column beside the sidebar; with two panels,
    // the other list's column
    let history = matches!(app.mode, Mode::History(_));
    // two panels (not while reading a file or searching): the active list wide, the
    // other narrow; the sidebar and the preview at 70% of their width, the preview
    // giving way first, then the sidebar, when that leaves the lists too little
    let two = app.panel_shown() && !app.cmd_output_shown() && main.width >= 80;
    let panel = (two || history) && !app.reading && app.search().is_none() && main.width >= 80 && !app.cmd_output_shown();
    let mut show_preview = main.width >= 100;
    // the command output takes the room a file being read gets
    let wide = app.reading || app.cmd_output_shown();
    let side = (main.width / 5).clamp(22, 34);
    let preview = if show_preview && !wide { main.width as u32 * 30 / 100 + 6 } else { 0 } as u16;
    let mut cons = vec![];
    // which split index holds the list, the other column (panel or history), the preview
    let (list_at, other_at, preview_at);
    if two {
        let mut side2 = side * 7 / 10;
        let mut preview2 = preview * 7 / 10;
        if main.width.saturating_sub(side2 + preview2) < 70 {
            preview2 = 0;
            show_preview = false;
        }
        if main.width.saturating_sub(side2 + preview2) < 60 {
            side2 = 0;
        }
        let lists = main.width - side2 - preview2;
        let active = lists * 65 / 100;
        // where the left column ends, once in place
        let left_to = if app.active_left { active } else { lists - active };
        // sliding there (eased): opening, the sidebar and the preview narrow while the
        // other list grows from nothing; across, the divider moves
        let slide = app.slide.map(|(t, k)| (t.elapsed().as_secs_f32() / crate::app::SLIDE.as_secs_f32(), k)).filter(|(x, _)| *x < 1.0).map(|(x, k)| (1.0 - (1.0 - x).powi(3), k));
        let lerp = |a: u16, b: u16, k: f32| (a as f32 + (b as f32 - a as f32) * k).round() as u16;
        let (side2, preview2, left) = match slide {
            Some((k, crate::app::Slide::Open)) => {
                // from the one-panel widths
                let (s, p) = (lerp(side, side2, k), lerp(preview, preview2, k));
                let lists_now = main.width.saturating_sub(s + p);
                let other = lerp(0, lists - active, k).min(lists_now);
                (s, p, if app.active_left { lists_now - other } else { other })
            }
            Some((k, crate::app::Slide::Across)) => (side2, preview2, lerp(lists - left_to, left_to, k)),
            None => (side2, preview2, left_to),
        };
        show_preview = show_preview || preview2 > 0;
        let lists = main.width.saturating_sub(side2 + preview2);
        cons.push(Constraint::Length(side2));
        cons.extend([Constraint::Length(left), Constraint::Length(lists - left)]);
        (list_at, other_at) = if app.active_left { (1, 2) } else { (2, 1) };
        cons.push(Constraint::Length(preview2));
        preview_at = 3;
    } else {
        if panel {
            // the history: the sidebar gives it all, the list a fifth
            let list = main.width.saturating_sub(side + preview);
            let list4 = list * 4 / 5;
            cons.push(Constraint::Length(0));
            cons.push(Constraint::Length(main.width - list4 - preview));
        } else {
            cons.push(Constraint::Length(side));
        }
        if show_preview && wide {
            // reading: a narrow list (names only), the rest for the file
            let list = (main.width.saturating_sub(side) / 3).max(28);
            cons.extend([Constraint::Length(list), Constraint::Min(40)]);
        } else if show_preview {
            cons.extend([Constraint::Min(30), Constraint::Length(preview)]);
        } else {
            cons.push(Constraint::Min(30));
        }
        let p = usize::from(panel);
        (list_at, other_at, preview_at) = (1 + p, 1, 2 + p);
    }
    // the compare view takes everything but the footer (and the command line)
    if matches!(app.mode, Mode::Compare(_)) {
        draw_compare(f, main, app);
        if app.cmd_shown {
            draw_command_row(f, cmd_row, app);
        }
        draw_footer(f, footer, app);
        draw_toast(f, main, app);
        if app.help {
            draw_help(f, area, app.cfg.vim_keys(), app.cfg.direct_keys(), &app.keymap.shown);
        }
        app.image_slot = None;
        return;
    }
    let split = Layout::horizontal(cons).split(main);
    let cols = [split[0], split[list_at], split.get(preview_at).copied().unwrap_or_default()];
    app.hits.folders.clear();
    app.hits.spaces.clear();
    app.hits.facets.clear();
    app.hits.summary = Rect::default();
    if cols[0].width > 0 {
        draw_sidebar(f, cols[0], app);
    }
    if panel && history {
        draw_history(f, split[other_at], app);
    } else if two {
        draw_panel(f, split[other_at], app);
    }
    if app.search().is_some() {
        draw_search(f, cols[1], app);
    } else {
        draw_list(f, cols[1], app);
    }
    // the active space's (or drive's) row is joined to the list by a line (with two
    // panels: when the active list is the one beside the sidebar)
    if (!panel || (two && app.active_left && !history)) && app.search().is_none() && cols[1].width > 0 && cols[0].width > 0 {
        let here = app.spaces.containing(&app.cwd);
        let row = match here {
            Some(s) => app.hits.spaces.iter().find(|(_, n)| *n == s).map(|(r, _)| *r),
            None => app.drives.iter().position(|d| app.cwd.starts_with(&d.root)).and_then(|d| app.hits.drives.iter().find(|(_, i)| *i == d).map(|(r, _)| *r)),
        };
        let muted = app.reading || matches!(app.mode, Mode::Spaces { .. });
        let border = if !app.selection.is_empty() { YELLOW } else if muted { SURFACE1 } else { LAVENDER };
        if let Some(r) = row {
            let buf = f.buffer_mut();
            for x in r.x + r.width..cols[1].x {
                if let Some(c) = buf.cell_mut((x, r.y)) {
                    c.set_symbol("─").set_fg(border);
                }
            }
            if let Some(c) = buf.cell_mut((cols[1].x, r.y)) {
                c.set_symbol("┤").set_fg(border);
            }
        }
    }
    if show_preview {
        draw_preview(f, cols[2], app);
    }
    if app.cmd_shown {
        draw_command_row(f, cmd_row, app);
    }
    draw_footer(f, footer, app);
    app.hits.rename_preview = Rect::default();
    match &app.mode {
        Mode::Input { .. } => draw_input(f, if show_preview { cols[1] } else { main }, app),
        Mode::Conflict { .. } => draw_conflict(f, main, app),
        Mode::QuitBusy => draw_quit_busy(f, main, app),
        Mode::MultiRename(_) => {}
        _ => {}
    }
    if matches!(app.mode, Mode::MultiRename(_)) {
        draw_multi_rename(f, main, app);
    }
    draw_toast(f, main, app);
    draw_flights(f, app);
    if app.help {
        draw_help(f, area, app.cfg.vim_keys(), app.cfg.direct_keys(), &app.keymap.shown);
    }
    // a directly placed image would cover popups
    if app.help || !matches!(app.mode, Mode::Normal | Mode::Search(_)) {
        app.image_slot = None;
    }
}

mod compare_view;
mod command_line;
mod panels;
mod stats;
mod sidebar;
mod editor_view;
mod list;
mod search_view;
mod preview_view;
mod footer;
mod dialogs;
#[cfg(test)]
mod tests;

use compare_view::*;
use command_line::*;
use panels::*;
use stats::*;
use sidebar::*;
use editor_view::*;
use list::*;
use search_view::*;
use preview_view::*;
use footer::*;
use dialogs::*;
pub use footer::{braille_bar, vim_label};
pub use dialogs::lit_color;
pub use compare_view::grouped;
