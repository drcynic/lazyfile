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
    // the room whole folders leave: more of the end, its folder cut at its start
    // ("…/Wake/" → "…ojects/Wake/"), so every folded name ends at the edge without a gap
    while start > end && fits(end, start - 1) {
        start -= 1;
    }
    (0..end).map(Some).chain(std::iter::once(None)).chain((start..chars.len()).map(Some)).collect()
}

/// How many blank columns go after the `…` of a folded path, so the name ends at the edge of
/// `room` (a safety net: [`fold_path`] fills the room itself, so this is mostly 0).
pub fn fold_pad(path: &str, fold: &[Option<usize>], room: usize) -> usize {
    if fold.first().is_none_or(|a| a.is_none()) || !fold.contains(&None) {
        return 0;
    }
    let chars: Vec<char> = path.chars().collect();
    let width: usize = fold.iter().map(|a| a.map_or(1, |i| chars[i].width().unwrap_or(0))).sum();
    room.saturating_sub(width)
}

/// The folder part of `folder` + `name` in `room` columns, folded as the search folds its
/// paths (whole folders, `…` between, shaded toward it, the name ending at the edge). Empty
/// when the name alone fills the room.
pub fn folder_spans(folder: &str, name: &str, room: usize, style: Style, bg: Color) -> Vec<Span<'static>> {
    let full = format!("{folder}{name}");
    let fold = fold_path(&full, room);
    if fold.first() == Some(&None) {
        return Vec::new();
    }
    let pad = fold_pad(&full, &fold, room);
    let chars: Vec<char> = full.chars().collect();
    let name_at = folder.chars().count();
    let mut out = Vec::new();
    let mut run = String::new();
    for a in &fold {
        match a {
            None => {
                out.push(Span::styled(std::mem::take(&mut run), style));
                out.push(Span::styled("…", fg(SUBTEXT)));
                out.push(Span::raw(" ".repeat(pad)));
            }
            Some(i) if *i < name_at => run.push(chars[*i]),
            _ => {}
        }
    }
    out.push(Span::styled(run, style));
    out.retain(|s| !s.content.is_empty());
    list::shade_cut(out, bg)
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
    app.hits.scrollbars.clear();
    // the compare view takes everything but the footer (and the command line)
    if matches!(app.mode, Mode::Compare(_)) {
        draw_compare(f, main, app);
        if app.cmd_shown {
            draw_command_row(f, cmd_row, app);
        }
        draw_footer(f, footer, app);
        draw_toast(f, main, app);
        app.image_slot = None;
        app.anim.forget();
        return;
    }
    // which panels show and where (`layout.rs`), eased there when that changes
    let input = LayoutInput::of(app, main);
    let target = layout(&input, main);
    let duration = app.cfg.layout_transition();
    let panels = app.anim.frame(&target, main, duration);
    let at = |id| rect_of(&panels, id);
    // the active list, with the selection box below it
    let list = at(input.active()).unwrap_or_default();
    let boxed = at(PanelId::Selection);
    let list_full = boxed.map_or(list, |b| list.union(b));
    let preview = at(PanelId::Preview);
    app.hits.folders.clear();
    app.hits.facets.clear();
    app.hits.summary = Rect::default();
    if let Some(r) = at(PanelId::Sidebar) {
        draw_sidebar(f, r, app);
    }
    if let Some(r) = at(input.other()) {
        draw_panel(f, r, app);
    }
    if let Some(r) = at(PanelId::Jump) {
        draw_history(f, r, app);
    }
    if let Some(r) = at(PanelId::Commands) {
        draw_commands(f, r, app);
    }
    if app.search().is_some() {
        draw_search(f, list_full, app);
    } else {
        draw_list(f, list, app);
        if let Some(b) = boxed {
            draw_selection_box(f, b, app);
        }
    }
    if let Some(r) = preview {
        draw_preview(f, r, app);
    }
    if app.cmd_shown {
        draw_command_row(f, cmd_row, app);
    }
    draw_footer(f, footer, app);
    app.hits.rename_preview = Rect::default();
    match &app.mode {
        Mode::Input { .. } => draw_input(f, list_full, app),
        // docked at the list's bottom (the names it lists stay in view above)
        Mode::Conflict { .. } => draw_conflict(f, list_full, main, app),
        Mode::Names { .. } => draw_names(f, list_full, main, app),
        Mode::KeepFolders { .. } => draw_keep_folders(f, list_full, main, app),
        Mode::KeepOrTrash { .. } => draw_keep_or_trash(f, list_full, main, app),
        Mode::QuitBusy => draw_quit_busy(f, list_full, main, app),
        Mode::MultiRename(_) => {}
        _ => {}
    }
    if matches!(app.mode, Mode::MultiRename(_)) {
        // in the list's place when it has the room (the right column stays), else over all
        let docked = list_full.width >= crate::ui::dialogs::DOCK_W;
        draw_multi_rename(f, if docked { list_full } else { main }, docked, app);
    }
    draw_toast(f, main, app);
    // a directly placed image would cover popups
    if !matches!(app.mode, Mode::Normal | Mode::Search(_)) {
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
pub(crate) mod dialogs;
pub mod layout;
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
use layout::{layout, rect_of, LayoutInput, PanelId};
pub use footer::braille_bar;
pub(crate) use footer::mode_hints;
pub use dialogs::lit_color;
pub use compare_view::grouped;
pub(crate) use command_line::SCROLL_MARGIN;
