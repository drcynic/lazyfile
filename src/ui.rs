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


/// A path too long for `max` columns, folded in the middle: about a quarter for where it
/// starts, the rest for where it ends (the name always, from a `/`). It fills `max`
/// exactly. The characters to show by index into `path`; None is the "…".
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
    // the end: as much as two thirds hold, from a `/` if one is near
    let tail_room = max - 1 - head_room;
    let mut start = chars.len();
    while start > 0 && w(&chars[start - 1..]) <= tail_room {
        start -= 1;
    }
    // the whole name always, with the `/` before it (a long name takes from the start's
    // share; the check above leaves the start a few columns)
    start = start.min(name_start.saturating_sub(1));
    if let Some(slash) = chars[start..name_start].iter().position(|&c| c == '/') {
        start += slash; // "…/licenses/file.pdf"
    }
    // the start: all the rest of the room, so a folded path fills its row (names end
    // flush right, which says at a glance that it was cut)
    let room = max - 1 - w(&chars[start..]);
    let mut end = 0;
    while end < start && w(&chars[..end + 1]) <= room {
        end += 1;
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

/// `~/…` for paths in the home folder.
pub fn tilde(p: &Path) -> String {
    if let Some(h) = dirs::home_dir()
        && let Ok(rest) = p.strip_prefix(&h)
    {
        return if rest.as_os_str().is_empty() { "~".into() } else { format!("~/{}", rest.display()) };
    }
    p.display().to_string()
}

pub fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h }
}

pub fn draw(f: &mut Frame, app: &mut App) {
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
            draw_help(f, area, app.cfg.vim_keys(), &app.keymap.shown);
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
        draw_help(f, area, app.cfg.vim_keys(), &app.keymap.shown);
    }
    // a directly placed image would cover popups
    if app.help || !matches!(app.mode, Mode::Normal | Mode::Search(_)) {
        app.image_slot = None;
    }
}

/// A time apart, roughly: `40s`, `5m`, `3h`, `2d`, `3w`, `4mo`, `2y`.
fn apart(d: std::time::Duration) -> String {
    let s = d.as_secs();
    let (m, h, day) = (60, 3600, 86400);
    match s {
        _ if s < m => format!("{s}s"),
        _ if s < h => format!("{}m", s / m),
        _ if s < day => format!("{}h", s / h),
        _ if s < 14 * day => format!("{}d", s / day),
        _ if s < 60 * day => format!("{}w", s / (7 * day)),
        _ if s < 365 * day => format!("{}mo", s / (30 * day)),
        _ => format!("{}y", s / (365 * day)),
    }
}

/// The differences inside a pair of files, `width` columns wide: text lines with a bar
/// in their side's color (left green, right blue), binary rows in hex with the bytes that
/// differ bright.
fn diff_lines(d: &crate::compare::Diff, width: usize, wrap: bool) -> Vec<Line<'static>> {
    use crate::compare::{DLine, Diff};
    let dim = fg(OVERLAY0);
    // wrapping: whole lines (the paragraph wraps them); else cut at the edge
    let cut = |t: &str, w: usize| -> String {
        let t = t.replace('\t', "    ");
        if wrap { t } else { trunc(&t, w) }
    };
    match d {
        Diff::None(why) => vec![Line::styled(why.clone(), dim)],
        Diff::Text { lines, left_only, right_only, spots } => {
            let mut out = vec![Line::from(vec![
                Span::styled(format!("{left_only} line{}", if *left_only == 1 { "" } else { "s" }), fg(GREEN)),
                Span::styled(" only left · ", dim),
                Span::styled(format!("{right_only} line{}", if *right_only == 1 { "" } else { "s" }), fg(BLUE)),
                Span::styled(" only right", dim),
            ])];
            out.extend(spots_lines(spots, width));
            out.push(Line::raw(""));
            // a run of left lines followed by a run of right ones: the k-th of each are
            // two versions of a line, compared by words
            let mut partner: Vec<Option<usize>> = vec![None; lines.len()];
            let mut i = 0;
            while i < lines.len() {
                let l0 = i;
                while i < lines.len() && matches!(lines[i], DLine::Left(_)) {
                    i += 1;
                }
                let r0 = i;
                while i < lines.len() && matches!(lines[i], DLine::Right(_)) {
                    i += 1;
                }
                for k in 0..(r0 - l0).min(i - r0) {
                    partner[l0 + k] = Some(r0 + k);
                    partner[r0 + k] = Some(l0 + k);
                }
                if i == l0 {
                    i += 1;
                }
            }
            let text_of = |l: &DLine| match l {
                DLine::Left(t) | DLine::Right(t) | DLine::Same(t) => t.replace('\t', "    "),
                DLine::Skipped(_) => String::new(),
            };
            let room = width.saturating_sub(2);
            // a changed line: its changed words bright on a stronger ground; starting
            // shortly before the first change when that would be past the edge
            // the first change of a pair of lines (both start there, so they line up)
            let first_change = |p: &crate::compare::Marked| p.iter().take_while(|(_, k)| !k).map(|(p, _)| p.width()).sum::<usize>();
            let changed_line = |pieces: crate::compare::Marked, first: usize, col: Color| -> Line<'static> {
                let mut skip = if !wrap && first + 8 > room { first.saturating_sub(room / 3) } else { 0 };
                let mut spans = vec![Span::styled("▌ ", fg(col))];
                let mut used = 0;
                if skip > 0 {
                    spans.push(Span::styled("…", fg(OVERLAY0)));
                    used += 1;
                }
                for (p, k) in pieces {
                    let mut p: String = p;
                    if skip > 0 {
                        let n = p.chars().count();
                        let drop = skip.min(n);
                        p = p.chars().skip(drop).collect();
                        skip -= drop;
                        if p.is_empty() {
                            continue;
                        }
                    }
                    if !wrap && used >= room {
                        break;
                    }
                    let p = if wrap { p } else { trunc(&p, room - used) };
                    used += p.width();
                    spans.push(Span::styled(p, if k { fg(TEXT).bold().bg(blend(col, BASE, 0.35)) } else { fg(TEXT) }));
                }
                Line::from(spans).style(Style::default().bg(blend(col, BASE, 0.12)))
            };
            for (i, l) in lines.iter().enumerate() {
                out.push(match (l, partner[i]) {
                    (DLine::Left(_), Some(j)) => {
                        let (a, b) = crate::compare::word_marks(&text_of(l), &text_of(&lines[j]));
                        let first = first_change(&a).min(first_change(&b));
                        changed_line(a, first, GREEN)
                    }
                    (DLine::Right(_), Some(j)) => {
                        let (a, b) = crate::compare::word_marks(&text_of(&lines[j]), &text_of(l));
                        let first = first_change(&a).min(first_change(&b));
                        changed_line(b, first, BLUE)
                    }
                    (DLine::Same(t), _) => Line::from(vec![Span::styled("  ", dim), Span::styled(cut(t, room), fg(SUBTEXT))]),
                    (DLine::Left(t), None) => Line::from(vec![Span::styled("▌ ", fg(GREEN)), Span::styled(cut(t, room), fg(TEXT))]).style(Style::default().bg(blend(GREEN, BASE, 0.12))),
                    (DLine::Right(t), None) => Line::from(vec![Span::styled("▌ ", fg(BLUE)), Span::styled(cut(t, room), fg(TEXT))]).style(Style::default().bg(blend(BLUE, BASE, 0.12))),
                    (DLine::Skipped(n), _) => Line::styled(format!("  ⋯ {n} same lines"), dim.italic()),
                });
            }
            out
        }
        Diff::Binary { rows, differing, left_len, right_len, spots, .. } => {
            let mut out = vec![
                Line::from(vec![Span::styled(format!("{differing} byte{}", if *differing == 1 { "" } else { "s" }), fg(PEACH)), Span::styled(" differ", dim)]),
            ];
            out.extend(spots_lines(spots, width));
            out.push(Line::raw(""));
            // a hex dump, the two sides stacked: the address once, the left bytes and
            // their text, then under them the right ones; the bytes that differ bright.
            // 16 bytes a row when there's room, else 8
            let digits = format!("{:x}", (*left_len).max(*right_len).max(1)).len().max(4);
            let k = if width >= digits + 1 + 16 * 3 + 16 { 16 } else { 8 };
            let text_of = |x: u8| if x.is_ascii_graphic() || x == b' ' { x as char } else { '.' };
            // a gap in the addresses: an empty line
            let mut next: Option<u64> = None;
            for row in rows {
                for (part, (a, b)) in row.left.chunks(k).zip(row.right.chunks(k)).enumerate() {
                    if a == b {
                        continue;
                    }
                    let at = row.offset + (part * k) as u64;
                    if next.is_some_and(|n| n != at) {
                        out.push(Line::raw(""));
                    }
                    next = Some(at + k as u64);
                    for (first, side, other, c) in [(true, a, b, GREEN), (false, b, a, BLUE)] {
                        let lead = if first { format!("{:0digits$x} ", row.offset + (part * k) as u64) } else { " ".repeat(digits + 1) };
                        let mut spans = vec![Span::styled(lead, dim)];
                        let style = |i: usize, x: &u8| if other.get(i) != Some(x) { fg(c).bold() } else { fg(OVERLAY0) };
                        for (i, x) in side.iter().enumerate() {
                            spans.push(Span::styled(format!("{x:02x} "), style(i, x)));
                        }
                        spans.push(Span::raw(" ".repeat((k - side.len()) * 3)));
                        for (i, x) in side.iter().enumerate() {
                            spans.push(Span::styled(text_of(*x).to_string(), style(i, x)));
                        }
                        out.push(Line::from(spans));
                    }
                }
            }
            out
        }
    }
}

/// Two folders, short: as many last parts as tell them apart, one parent before those
/// (`…/` when more was cut). Each as (the parent part, the telling part).
fn telling_apart(a: &Path, b: &Path) -> ((String, String), (String, String)) {
    let parts = |p: &Path| -> Vec<String> { tilde(p).split('/').filter(|s| !s.is_empty()).map(String::from).collect() };
    let (pa, pb) = (parts(a), parts(b));
    let max = pa.len().max(pb.len()).max(1);
    let k = (1..=max).find(|&k| pa[pa.len().saturating_sub(k)..] != pb[pb.len().saturating_sub(k)..]).unwrap_or(max);
    let side = |p: &[String]| -> (String, String) {
        let own_at = p.len().saturating_sub(k);
        let parent_at = own_at.saturating_sub(1);
        let mut parent = String::new();
        if parent_at > 0 {
            parent.push_str("…/");
        } else if p.first().is_some_and(|f| f != "~") {
            parent.push('/');
        }
        for x in &p[parent_at..own_at] {
            parent.push_str(x);
            parent.push('/');
        }
        (parent, p[own_at..].join("/"))
    };
    (side(&pa), side(&pb))
}

/// Bytes with a space between thousands: `1 834 567`.
fn grouped(n: u64) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// A value that differs: the left one over the right one, from the first character that
/// changes to the end in bold (so the smaller units below the change stand out too).
fn changed_pair(label: &str, l: &str, r: &str) -> Vec<Line<'static>> {
    let (lc, rc): (Vec<char>, Vec<char>) = (l.chars().collect(), r.chars().collect());
    let first = lc.iter().zip(&rc).take_while(|(a, b)| a == b).count();
    let line = |lead: &str, mine: &[char]| -> Line<'static> {
        let cut = first.min(mine.len());
        Line::from(vec![
            Span::styled(lead.to_string(), fg(OVERLAY0)),
            Span::styled(mine[..cut].iter().collect::<String>(), fg(TEXT)),
            Span::styled(mine[cut..].iter().collect::<String>(), fg(TEXT).bold()),
        ])
    };
    vec![line(label, &lc), line(&" ".repeat(label.chars().count()), &rc)]
}

/// Where in a file the changes are, as two lines of braille: a dot (peach, the upper
/// line's bottom row) over each spot that changed, right on the file's length as dots
/// (dim, the lower line's top row); two columns a character.
fn spots_lines(spots: &[bool], width: usize) -> [Line<'static>; 2] {
    let cols = width.max(1) * 2;
    let n = spots.len().max(1);
    let changed = |c: usize| {
        let (a, b) = (c * n / cols, ((c + 1) * n / cols).max(c * n / cols + 1).min(n));
        spots[a..b].iter().any(|&s| s)
    };
    // the bottom dots of the left and the right column
    let marks: String = (0..width)
        .map(|i| {
            let bits = (if changed(2 * i) { 0x40 } else { 0 }) | (if changed(2 * i + 1) { 0x80 } else { 0 });
            if bits == 0 { ' ' } else { char::from_u32(0x2800 + bits).unwrap_or(' ') }
        })
        .collect();
    [Line::styled(marks.trim_end().to_string(), fg(PEACH)), Line::styled("⠉".repeat(width), fg(SURFACE1))]
}

/// The color of a compare state.
fn state_color(s: crate::compare::State) -> Color {
    match s {
        crate::compare::State::Same => OVERLAY0,
        crate::compare::State::Left => GREEN,
        crate::compare::State::Right => BLUE,
        crate::compare::State::Differs => PEACH,
    }
}

/// `:compare`: the list of pairs, the options and counts on top, the focused pair's
/// facts on the right (at the width of the two panels' preview; hidden when narrow).
fn draw_compare(f: &mut Frame, area: Rect, app: &mut App) {
    use crate::compare::State;
    let dates_c = lit_style(app, Lit::CompareDates, SUBTEXT);
    let shown_c = lit_style(app, Lit::CompareShown, SUBTEXT);
    let (magnitude_sizes, underline, wrap) = (app.cfg.magnitude_sizes(), app.cfg.size_underline, app.wrap);
    let Mode::Compare(c) = &mut app.mode else { return };
    // the focused pair on the right: narrow, or (→, reading its differences) wide
    let facts_w = if c.reading { area.width * 60 / 100 } else if area.width >= 110 { (area.width as u32 * 30 / 100 * 7 / 10 + 6) as u16 } else { 0 };
    let list_area = Rect { width: area.width - facts_w, ..area };
    let facts_area = Rect { x: area.x + list_area.width, width: facts_w, ..area };
    // where the wheel scrolls the differences (none when the pane is hidden)
    app.hits.preview = facts_area;
    let border = LAVENDER;
    // the top rule: ⇄ in the middle, each folder against it (the left one ending there,
    // the right one starting there): one parent (dim) and the part that tells the two
    // apart (bright)
    let (lname, rname) = telling_apart(&c.left, &c.right);
    let named = |(parent, own): (String, String), col: Color| vec![Span::styled(parent, fg(blend(col, BASE, 0.55))), Span::styled(own, fg(col).bold())];
    let top_rule = {
        let w = list_area.width.saturating_sub(2) as usize;
        let mid = " ⇄ ";
        let room = w.saturating_sub(mid.width() + 2) / 2;
        let fit = |(parent, own): (String, String)| -> (String, String) {
            if parent.width() + own.width() <= room {
                (parent, own)
            } else {
                (String::new(), trunc_middle(&own, room))
            }
        };
        let (l, r) = (fit(lname), fit(rname));
        let lw = l.0.width() + l.1.width();
        let rw = r.0.width() + r.1.width();
        let line_c = fg(border);
        let left_fill = (w.saturating_sub(mid.width()) / 2).saturating_sub(lw + 1);
        let mut v = vec![Span::styled("─".repeat(left_fill), line_c), Span::raw(" ")];
        v.extend(named(l, GREEN));
        v.push(Span::styled(mid, fg(PEACH).bold()));
        v.extend(named(r, BLUE));
        v.push(Span::raw(" "));
        let used = left_fill + 1 + lw + mid.width() + rw + 1;
        v.push(Span::styled("─".repeat(w.saturating_sub(used)), line_c));
        Line::from(v)
    };
    let mut bottom: Vec<(String, Color)> = Vec::new();
    if let Some(o) = &c.outcome {
        if !o.skipped.is_empty() {
            bottom.push((format!("skipped {}", o.skipped.len()), MAUVE));
        }
        if !o.unreadable.is_empty() {
            bottom.push((format!("{} unreadable", o.unreadable.len()), RED));
        }
        bottom.push((if c.view.is_empty() { "no differences".into() } else { format!("{}/{}", c.cursor + 1, c.view.len()) }, OVERLAY0));
    }
    let t = c.tally();
    let mut sync_sum: Option<(crate::app::SyncPlan, bool)> = None;
    if c.outcome.is_some() {
        // the counts that belong to neither side
        if t.differ > t.newer_left + t.newer_right {
            bottom.insert(0, (format!("≠ {} differ, neither newer", t.differ - t.newer_left - t.newer_right), state_color(State::Differs)));
        }
        bottom.insert(0, (format!("= {} same", t.same), OVERLAY0));
        // what a sync would copy each way: the chosen rows (yellow), else all that could
        // go (dim)
        let chosen = c.plan(false);
        let any = chosen[0].0 + chosen[1].0 > 0;
        sync_sum = Some((if any { chosen } else { c.plan(true) }, any));
    }
    // the options in the bottom rule, on the left
    let rule = fg(blend(border, BASE, 0.6));
    let options = Line::from(vec![
        Span::styled("─ ", fg(border)),
        Span::styled("by ", fg(OVERLAY0)),
        Span::styled(if c.opts.quick { "size and date" } else { "content" }, dates_c),
        Span::styled(" (b)", fg(OVERLAY0)),
        Span::styled(" · ", rule),
        Span::styled("showing ", fg(OVERLAY0)),
        Span::styled(c.show.label(), shown_c),
        Span::styled(" (f) ", fg(OVERLAY0)),
    ]);
    // in the middle of the bottom rule, under the arrows: what goes each way, mirrored
    // (the chosen rows, yellow; with none chosen, what could go, dim)
    let sync_line = sync_sum.filter(|([r, l], _)| r.0 + l.0 > 0).map(|([(rn, rb, _), (ln, lb, _)], any)| {
        let col = if any { YELLOW } else { OVERLAY0 };
        let left = if rn > 0 { format!(" {rn} · {} ▶ ", human_size(rb)) } else { " ".into() };
        let right = if ln > 0 { format!(" ◀ {ln} · {} ", human_size(lb)) } else { " ".into() };
        // the shorter half filled with rule, so the middle is the middle
        let w = left.width().max(right.width());
        let rule = |n: usize| Span::styled("─".repeat(n), fg(border));
        Line::from(vec![rule(w - left.width()), Span::styled(left, fg(col)), Span::styled("┊", fg(blend(border, BASE, 0.6))), Span::styled(right.clone(), fg(col)), rule(w - right.width())]).centered()
    });
    let mut block = panel_block(border).title(top_rule).title_bottom(options);
    if let Some(l) = sync_line {
        block = block.title_bottom(l);
    }
    let block = block.title_bottom(segs(&bottom, border));
    let inner = block.inner(list_area);
    f.render_widget(block, list_area);
    if inner.height < 2 {
        return;
    }
    // each folder over its half, with its counts at the half's end: only there, and newer
    // there (with the marks the rows use)
    {
        let half = (inner.width as usize).saturating_sub(5) / 2;
        // what would go across, mirrored: "3 new ▶  28 newer ≠▶" on the left (copied
        // over: missing there / replacing an older one), "◀≠ 0 newer  ◀ 55 new" on the right
        let counts = |only: usize, newer: usize, left: bool| -> Vec<Span<'static>> {
            if c.outcome.is_none() {
                return Vec::new();
            }
            let col = if left { GREEN } else { BLUE };
            let n = |k: usize| fg(if k == 0 { OVERLAY0 } else { col });
            if left {
                vec![
                    Span::styled(format!("{only}"), n(only)),
                    Span::styled(" new ", fg(OVERLAY0)),
                    Span::styled("▶   ", n(only)),
                    Span::styled(format!("{newer}"), n(newer)),
                    Span::styled(" newer ", fg(OVERLAY0)),
                    Span::styled("≠▶", n(newer)),
                ]
            } else {
                vec![
                    Span::styled("◀≠ ", n(newer)),
                    Span::styled(format!("{newer}"), n(newer)),
                    Span::styled(" newer   ", fg(OVERLAY0)),
                    Span::styled("◀ ", n(only)),
                    Span::styled(format!("{only}"), n(only)),
                    Span::styled(" new", fg(OVERLAY0)),
                ]
            }
        };
        // both against the middle: the left ones end there, the right ones start there
        let mut line = vec![Span::raw(" ")];
        let left = counts(t.only_left, t.newer_left, true);
        let lw: usize = left.iter().map(|s| s.content.width()).sum();
        line.push(Span::raw(" ".repeat(half.saturating_sub(lw))));
        line.extend(left);
        line.push(Span::raw("    "));
        line.extend(counts(t.only_right, t.newer_right, false));
        f.render_widget(Paragraph::new(Line::from(line)), Rect { height: 1, ..inner });
    }
    let list = Rect { y: inner.y + 1, height: inner.height - 1, ..inner };
    app.hits.list = list;
    let Some(o) = &c.outcome else {
        let n = c.seen.load(std::sync::atomic::Ordering::Relaxed);
        f.render_widget(Paragraph::new(Line::styled(format!(" comparing… {n} items"), fg(OVERLAY0))), list);
        return;
    };
    // scrolled so the cursor shows
    let h = list.height as usize;
    if c.cursor < c.offset {
        c.offset = c.cursor;
    } else if c.cursor >= c.offset + h {
        c.offset = c.cursor + 1 - h;
    }
    // on the border beside the rows only, so the rounded corners stay
    scrollbar(f, Rect { y: list.y, height: list.height, ..list_area }, c.view.len(), h, c.offset, border);
    // two equal halves (name, size, date) and the state between them; the dates go
    // when a half gets narrow
    const MID: usize = 4;
    let w = list.width as usize;
    let half = w.saturating_sub(MID + 1) / 2;
    let dated = half >= 48;
    let now = SystemTime::now();
    // sizes as in the list; dates shaded by age as in the list, over both sides at once
    let metas = || o.rows.iter().flat_map(|r| [r.left.as_ref(), r.right.as_ref()]).flatten();
    let size_w = if magnitude_sizes { 8 } else { metas().map(|m| m.size).max().unwrap_or(0).to_string().len().max(4) + 1 };
    let ages = metas().filter_map(|m| m.modified).map(|t| crate::dates::log_age(t, now));
    let ages = ages.fold(None, |acc: Option<(f64, f64)>, a| Some(acc.map_or((a, a), |(lo, hi)| (lo.min(a), hi.max(a)))));
    let fresh = |t: Option<SystemTime>| match (t, ages) {
        (Some(t), Some((lo, hi))) if hi > lo => 0.6 - 0.3 * ((crate::dates::log_age(t, now) - lo) / (hi - lo)) as f32,
        (Some(_), _) => 0.6,
        _ => 0.3,
    };
    let cols_w = if dated { size_w + 1 + 17 } else { size_w + 1 };
    let name_w = half.saturating_sub(cols_w + 1);
    // one half: the name (folder part dimmed), size, date. `ghost`: not there, but would
    // be copied there: the name very faint. `tone`: how strong (faded when the same).
    // `role`: 1 copied from here (chosen: selection yellow), 2 replaced by the copy
    // (crossed out), 0 neither
    let side = |rel: &str, dir: bool, m: Option<&crate::compare::Meta>, ghost: bool, tone: f32, accent: Color, role: u8| -> Vec<Span<'static>> {
        let name = if dir { format!("{rel}/") } else { rel.to_string() };
        let shown = trunc_middle(&name, name_w);
        // the folder part dim: up to the last / still shown (also when shortened)
        let cut = if shown == name { crate::compare::folder_of(rel).len() + usize::from(rel.contains('/')) } else { shown.trim_end_matches('/').rfind('/').map_or(0, |i| i + 1) };
        let (head, tail) = shown.split_at(cut);
        let pad = " ".repeat(name_w.saturating_sub(shown.width()) + 1);
        let Some(m) = m else {
            if !ghost {
                return vec![Span::raw(" ".repeat(half))];
            }
            let faint = fg(blend(TEXT, BASE, 0.12));
            return vec![Span::styled(format!("{head}{tail}"), faint), Span::raw(pad), Span::raw(" ".repeat(cols_w))];
        };
        let name_c = if role == 1 { YELLOW } else if dir { BLUE } else { accent };
        let mut v = shade_cut(vec![
            Span::styled(head.to_string(), fg(blend(OVERLAY0, BASE, tone))),
            Span::styled(tail.to_string(), { let st = fg(blend(name_c, BASE, tone)); if dir { st.bold() } else { st } }),
        ], BASE);
        v.push(Span::raw(pad));
        let shade = |c: Color| blend(c, BASE, tone);
        v.extend(if magnitude_sizes { size_magnitude(m.size, false, dir, size_w, 1.0, shade) } else { size_spans(m.size, false, size_w, if dir { 0.5 } else { 1.0 }, underline, shade) });
        v.push(Span::raw(" "));
        if dated {
            let date = if m.is_dir && m.files > 0 { format!("{} files", m.files) } else { m.modified.map(|t| crate::dates::list(t, now)).unwrap_or_default() };
            v.push(Span::styled(format!("{date:<16} "), fg(blend(TEXT, BASE, fresh(m.modified) * tone))));
        }
        if role == 2 {
            for s in v.iter_mut().filter(|s| !s.content.trim().is_empty()) {
                s.style = s.style.add_modifier(Modifier::CROSSED_OUT);
            }
        }
        v
    };
    let armed = c.asking.is_some();
    let mut lines = Vec::new();
    for (row, &i) in c.view.iter().enumerate().skip(c.offset).take(h) {
        let r = &o.rows[i];
        let cursor = row == c.cursor;
        let dir = r.is_dir();
        let both = r.left.is_some() && r.right.is_some();
        // the same: faded; differing: in full
        let tone = if r.state == State::Same { 0.45 } else { 1.0 };
        // which way it goes (as proposed, or set by hand: then peach)
        let go = c.dir(r);
        let by_hand = go != r.proposed();
        use crate::compare::Dir;
        // the name that goes across bright, the one it would replace clearly dimmer
        let older = blend(SUBTEXT, BASE, 0.55);
        let (lc, rc) = match go {
            Dir::ToRight => (TEXT, older),
            Dir::ToLeft => (older, TEXT),
            Dir::Skip => (TEXT, TEXT),
        };
        // state and direction in one: ≠▶ different, to the right; ▶ only left, to the
        // right; a row without a direction: ≠, or · when it's on one side only. Not
        // chosen: the direction small and dim
        let chosen = go != Dir::Skip && c.chosen.contains(&r.rel);
        let (to_r, to_l) = if chosen { ('▶', '◀') } else { ('▸', '◂') };
        let mid: String = match (go, r.state, both) {
            (_, State::Same, _) => " = ".into(),
            (Dir::ToRight, _, true) => format!(" ≠{to_r}"),
            (Dir::ToLeft, _, true) => format!("{to_l}≠ "),
            (Dir::ToRight, _, false) => format!("  {to_r}"),
            (Dir::ToLeft, _, false) => format!("{to_l}  "),
            (Dir::Skip, _, true) => " ≠ ".into(),
            (Dir::Skip, _, false) => " · ".into(),
        };
        // the arrow: hot (peach) while the sync is armed; else its side's color, mauve
        // when set by hand; dim when not chosen
        let arrow_c = match go {
            _ if chosen && armed => PEACH,
            _ if by_hand => MAUVE,
            Dir::ToLeft => state_color(State::Right),
            _ => state_color(State::Left),
        };
        let arrow_k = if chosen { tone } else { 0.45 };
        // chosen: the source in selection yellow, what it would replace crossed out
        let (lrole, rrole) = match go {
            Dir::ToRight if chosen => (1, 2),
            Dir::ToLeft if chosen => (2, 1),
            _ => (0, 0),
        };
        let mut spans = vec![Span::styled(if cursor { "▌" } else { " " }, fg(LAVENDER))];
        spans.extend(side(&r.rel, dir, r.left.as_ref(), go == Dir::ToLeft && r.left.is_none(), tone, lc, lrole));
        for ch in mid.chars() {
            let st = match ch {
                '≠' => fg(blend(PEACH, BASE, tone)),
                '▶' | '◀' | '▸' | '◂' => fg(blend(arrow_c, BASE, arrow_k)).bold(),
                _ => fg(blend(state_color(State::Same), BASE, tone)),
            };
            spans.push(Span::styled(ch.to_string(), st));
        }
        spans.push(Span::raw(" "));
        spans.extend(side(&r.rel, dir, r.right.as_ref(), go == Dir::ToRight && r.right.is_none(), tone, rc, rrole));
        let mut line = Line::from(spans);
        if cursor {
            line = line.style(Style::default().bg(SURFACE0));
        }
        lines.push(line);
    }
    f.render_widget(Paragraph::new(lines), list);
    // a file on one side only: its preview, as in the list (nothing to compare)
    let alone = c.focused().is_some_and(|r| r.left.is_none() != r.right.is_none() && r.left.as_ref().or(r.right.as_ref()).is_some_and(|m| !m.is_dir));
    if facts_area.width > 0 && alone {
        return draw_preview(f, facts_area, app);
    }
    // the focused pair's facts
    if facts_area.width > 0 {
        let mut fl: Vec<Line> = Vec::new();
        if let Some(r) = c.focused() {
            let dim = fg(OVERLAY0);
            fl.push(Line::from(Span::styled(r.rel.rsplit('/').next().unwrap_or(&r.rel).to_string(), fg(LAVENDER).bold())));
            fl.push(Line::raw(""));
            // size and date: once when the same; else left over right, the characters
            // that change bright
            let exact = |m: &crate::compare::Meta| if m.is_dir && m.files > 0 { format!("{} files", m.files) } else { grouped(m.size) };
            let when = |m: &crate::compare::Meta| m.modified.map(crate::dates::long).unwrap_or_default();
            let short = |m: &crate::compare::Meta| human_size(m.size);
            match (&r.left, &r.right) {
                (Some(l), Some(rt)) => {
                    if l.size == rt.size {
                        fl.push(Line::from(vec![Span::styled("Size      ", dim), Span::styled(short(l), fg(TEXT)), Span::styled(format!("  ({})", exact(l)), dim)]));
                    } else {
                        // the short sizes padded alike, so the brackets line up
                        let w = short(l).len().max(short(rt).len());
                        let (el, er) = (exact(l), exact(rt));
                        let ew = el.len().max(er.len());
                        fl.extend(changed_pair("Size      ", &format!("{:<w$}  ({el:>ew$})", short(l)), &format!("{:<w$}  ({er:>ew$})", short(rt))));
                    }
                    let (wl, wr) = (when(l), when(rt));
                    if wl == wr {
                        fl.push(Line::from(vec![Span::styled("Modified  ", dim), Span::styled(wl, fg(TEXT))]));
                    } else {
                        fl.extend(changed_pair("Modified  ", &wl, &wr));
                    }
                }
                (Some(m), None) | (None, Some(m)) => {
                    let c = if r.left.is_some() { GREEN } else { BLUE };
                    fl.push(Line::from(vec![Span::styled("Size      ", dim), Span::styled(short(m), fg(c)), Span::styled(format!("  ({})", exact(m)), dim)]));
                    fl.push(Line::from(vec![Span::styled("Modified  ", dim), Span::styled(when(m), fg(c))]));
                }
                (None, None) => {}
            }
            fl.push(Line::raw(""));
            let verdict = match (r.state, &r.left, &r.right) {
                (State::Same, ..) if r.same_content => "the same contents, only the date differs".to_string(),
                (State::Same, ..) => "the same".to_string(),
                (State::Left, Some(_), None) => "only on the left".into(),
                (State::Right, None, Some(_)) => "only on the right".into(),
                (s @ (State::Left | State::Right), Some(l), Some(rt)) => {
                    let gap = match (l.modified, rt.modified) {
                        (Some(a), Some(b)) => apart(a.duration_since(b).unwrap_or_else(|e| e.duration())),
                        _ => String::new(),
                    };
                    format!("{} is newer by {gap}", if s == State::Left { "left" } else { "right" })
                }
                _ => "they differ, neither is newer".into(),
            };
            fl.push(Line::styled(verdict, fg(state_color(r.state)).bold()));
            // the differences inside: below the facts; reading, in place of them
            let width = facts_w.saturating_sub(3) as usize;
            let both_files = r.left.as_ref().is_some_and(|m| !m.is_dir) && r.right.as_ref().is_some_and(|m| !m.is_dir);
            if both_files && r.state != State::Same {
                let body = match c.diffs.get(&r.rel) {
                    Some(d) => diff_lines(d, width, wrap),
                    _ => vec![Line::styled("reading both…", dim)],
                };
                if c.reading {
                    let head = fl[0].clone();
                    let verdict_line = fl[fl.len() - 1].clone();
                    let room = (facts_area.height as usize).saturating_sub(4);
                    c.diff_scroll = c.diff_scroll.min(body.len().saturating_sub(room));
                    fl = vec![head, verdict_line, Line::raw("")];
                    fl.extend(body.into_iter().skip(c.diff_scroll));
                } else {
                    // the wheel scrolls it here too
                    let room = (facts_area.height as usize).saturating_sub(fl.len() + 2);
                    c.diff_scroll = c.diff_scroll.min(body.len().saturating_sub(room));
                    fl.push(Line::raw(""));
                    fl.extend(body.into_iter().skip(c.diff_scroll));
                }
            }
        }
        f.render_widget(Paragraph::new(fl).wrap(ratatui::widgets::Wrap { trim: false }), Rect { x: facts_area.x + 2, width: facts_area.width.saturating_sub(3), y: facts_area.y + 1, height: facts_area.height.saturating_sub(1) });
    }
}

/// The command line: `:`, what's typed, and how the last command went.
fn draw_command_row(f: &mut Frame, area: Rect, app: &App) {
    use crate::command::Status;
    let focused = matches!(app.mode, Mode::Command);
    f.render_widget(Block::default().style(Style::default().bg(if focused { SURFACE0 } else { MANTLE })), area);
    let status = app.cmd.run.as_ref().map(|r| {
        let secs = r.ended.unwrap_or_else(std::time::Instant::now).duration_since(r.started).as_secs_f32();
        let took = if secs < 10.0 { format!("{secs:.1}s") } else { format!("{secs:.0}s") };
        match &r.status {
            Status::Running => Span::styled(format!("⟳ {} · {took} ", trunc(&r.command, 30)), fg(YELLOW)),
            Status::Exited(0) => Span::styled(format!("✓ {} · {took} ", trunc(&r.command, 30)), fg(blend(GREEN, BASE, 0.7))),
            Status::Exited(c) => Span::styled(format!("exit {c} · {} ", trunc(&r.command, 30)), fg(RED)),
            Status::Stopped => Span::styled(format!("stopped · {} ", trunc(&r.command, 30)), fg(RED)),
            Status::Failed(_) => Span::styled(format!("couldn't run {} ", trunc(&r.command, 30)), fg(RED)),
        }
    });
    let right_w = status.as_ref().map_or(0, |s| s.width()) as u16;
    // a prompt: for a shell command (`!`), the folder it runs in
    let shell = app.cmd.input.text().trim_start().starts_with('!');
    let dir = if shell { format!(" {}", trunc_start(&tilde(&app.cwd), (area.width / 3) as usize)) } else { String::new() };
    let mut spans = vec![Span::styled(dir.clone(), fg(if focused { SUBTEXT } else { OVERLAY0 })), Span::styled(" :", fg(if focused { PEACH } else { OVERLAY0 }).bold())];
    let room = (area.width as usize).saturating_sub(right_w as usize + dir.width() + 3);
    if focused {
        spans.extend(input_line(&app.cmd.input, room).spans);
    } else if app.cmd.input.chars.is_empty() {
        spans.push(Span::styled("a command, or ! and a shell command", fg(blend(OVERLAY0, BASE, 0.6)).italic()));
    } else {
        spans.push(Span::styled(trunc(&app.cmd.input.text(), room), fg(OVERLAY0)));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
    if let Some(s) = status
        && right_w < area.width
    {
        let r = Rect { x: area.x + area.width - right_w, width: right_w, ..area };
        f.render_widget(Paragraph::new(s), r);
    }
}

/// The commands, in the preview area while typing one: name, keys, what it does; the
/// chosen one marked (Enter runs it, Tab completes it); its arguments once it's typed.
fn draw_command_list(f: &mut Frame, area: Rect, app: &mut App) {
    let list = app.cmd_list();
    let naming = crate::command::naming(&app.cmd.input.text()).is_some();
    let vim = app.cfg.vim_keys();
    let head = if naming || list.len() != 1 { "Commands" } else { "Command" };
    f.render_widget(
        Paragraph::new(Line::from(vec![Span::styled(head, fg(PEACH).bold()), Span::styled("  ! runs a shell command", fg(OVERLAY0))])),
        Rect { height: 1, ..area },
    );
    f.render_widget(Paragraph::new(Line::styled("─".repeat(area.width as usize), fg(SURFACE1))), Rect { y: area.y + 1, height: 1, ..area });
    let body = Rect { y: area.y + 2, height: area.height.saturating_sub(2), ..area };
    app.hits.preview = body;
    if list.is_empty() {
        f.render_widget(Paragraph::new(Line::styled("no such command", fg(OVERLAY0).italic())), body);
        return;
    }
    let keys_of = |a: &crate::keymap::Action| {
        let mut ks: Vec<String> = app.keymap.shown.iter().filter(|(_, n)| *n == a.name).map(|(k, _)| k.clone()).collect();
        let own = a.shown_key(vim);
        if !own.is_empty() {
            ks.push(own.to_string());
        }
        ks.join(" ")
    };
    let name_w = list.iter().map(|a| a.name.len()).max().unwrap_or(0) + 2;
    let key_w = list.iter().map(|a| keys_of(a).width()).max().unwrap_or(0).min(14) + 2;
    let h = body.height as usize;
    let pick = if naming || app.cmd.listing { Some(app.cmd.pick.min(list.len() - 1)) } else { None };
    let start = pick.map_or(0, |p| (p + 1).saturating_sub(h));
    let mut lines: Vec<Line> = Vec::new();
    app.hits.commands.clear();
    for (i, a) in list.iter().enumerate().skip(start).take(h) {
        let chosen = pick == Some(i);
        app.hits.commands.push((Rect { y: body.y + lines.len() as u16, height: 1, ..body }, a.name));
        let what_w = (body.width as usize).saturating_sub(name_w + key_w + 2);
        let mut l = Line::from(vec![
            Span::styled(if chosen { "▌" } else { " " }, fg(LAVENDER)),
            Span::styled(format!("{:<name_w$}", a.name), if chosen { fg(TEXT).bold() } else { fg(SUBTEXT) }),
            Span::styled(format!("{:<key_w$}", trunc(&keys_of(a), key_w - 2)), fg(LAVENDER)),
            Span::styled(trunc(a.what, what_w), fg(OVERLAY0)),
        ]);
        if chosen {
            l = l.style(Style::default().bg(SURFACE0));
        }
        lines.push(l);
    }
    // typing the arguments: what they are
    if !naming
        && list.len() == 1
        && let Some(u) = crate::command::usage(list[0].name)
    {
        lines.push(Line::raw(""));
        lines.push(Line::from(vec![Span::styled(" arguments  ", fg(OVERLAY0)), Span::styled(u, fg(SUBTEXT))]));
    }
    f.render_widget(Paragraph::new(lines), body);
}

/// The last command's output, in the preview area while the command line has the focus.
fn draw_command_output(f: &mut Frame, area: Rect, app: &mut App) {
    let Some(r) = &app.cmd.run else { return };
    let mut head = vec![Span::styled("$ ", fg(PEACH).bold()), Span::styled(r.command.clone(), fg(TEXT).bold())];
    if r.dir != app.cwd {
        head.push(Span::styled(format!("  in {}", tilde(&r.dir)), fg(OVERLAY0)));
    }
    f.render_widget(Paragraph::new(Line::from(head)), Rect { height: 1, ..area });
    let rule = Rect { y: area.y + 1, height: 1, ..area };
    f.render_widget(Paragraph::new(Line::styled("─".repeat(area.width as usize), fg(SURFACE1))), rule);
    let body = Rect { y: area.y + 2, height: area.height.saturating_sub(2), ..area };
    let h = body.height as usize;
    let w = body.width.max(1) as usize;
    let end = r.lines.len().saturating_sub(r.scroll);
    // wrapping (Alt+Z): as many lines from the end as fill the rows when wrapped
    let start = if app.cmd.wrap {
        let mut rows = 0;
        let mut i = end;
        while i > 0 {
            let need = r.lines[i - 1].width().div_ceil(w).max(1);
            if rows + need > h {
                break;
            }
            rows += need;
            i -= 1;
        }
        i
    } else {
        end.saturating_sub(h)
    };
    let mut lines: Vec<Line> = r.lines[start..end].iter().map(|l| Line::styled(l.clone(), fg(SUBTEXT))).collect();
    let widths: Vec<usize> = lines.iter().map(|l| l.width()).collect();
    if r.lines.is_empty() {
        let note = match &r.status {
            crate::command::Status::Running => "running…".to_string(),
            crate::command::Status::Failed(e) => e.clone(),
            _ => "(no output)".to_string(),
        };
        lines.push(Line::styled(note, fg(OVERLAY0).italic()));
    }
    let para = Paragraph::new(lines);
    f.render_widget(if app.cmd.wrap { para.wrap(ratatui::widgets::Wrap { trim: false }) } else { para }, body);
    if !app.cmd.wrap {
        // a faint › where a line goes on past the edge
        for (i, _) in widths.iter().enumerate().filter(|(_, lw)| **lw > w) {
            if let Some(c) = f.buffer_mut().cell_mut((body.x + body.width - 1, body.y + i as u16)) {
                c.set_symbol("›").set_fg(OVERLAY0);
            }
        }
    }
    // on the panel's edge, as for a file
    scrollbar(f, Rect { x: body.x.saturating_sub(2), width: body.width + 4, ..body }, r.lines.len(), h, start, SURFACE1);
    app.hits.preview = body;
}

/// The other list of two panels (narrow): the folder M and C send to, names only. No frame: a
/// line on its left, joined to its space's row in the sidebar.
fn draw_panel(f: &mut Frame, area: Rect, app: &mut App) {
    let slot = app.panel_slot();
    let Some(p) = &app.panel else { return };
    let ic = icons();
    // framed like the active list, in quiet colors; its space as a tab in the title
    let line_c = SURFACE1;
    let mut title = vec![Span::raw(" ")];
    title.extend(path_title_of(app, &p.dir, area.width as usize * 3 / 4, true));
    title.push(Span::raw(" "));
    let block = panel_block(line_c).title(Line::from(title));
    let rows = block.inner(area);
    f.render_widget(block, area);
    app.hits.panel_close = Rect::default();
    // the connection: from the space's (or drive's) number to the frame, when it's the
    // column beside the sidebar
    let row = slot.filter(|_| !app.active_left).and_then(|s| {
        app.hits.spaces.iter().find(|(_, n)| *n == s).map(|(r, _)| *r).or_else(|| {
            let d = app.drives.iter().position(|d| d.slot == Some(s))?;
            app.hits.drives.iter().find(|(_, i)| *i == d).map(|(r, _)| *r)
        })
    });
    if let Some(r) = row.filter(|r| r.y > area.y && r.y + 1 < area.y + area.height) {
        let buf = f.buffer_mut();
        for x in r.x + r.width..area.x {
            if let Some(c) = buf.cell_mut((x, r.y)) {
                c.set_symbol("─").set_fg(line_c);
            }
        }
        if let Some(c) = buf.cell_mut((area.x, r.y)) {
            c.set_symbol("┤").set_fg(line_c);
        }
    }
    let w = rows.width as usize;
    app.hits.panel = area;
    if let Some(e) = &p.error {
        f.render_widget(Paragraph::new(Line::styled(format!("{} {e}", ic.warn), fg(RED))), rows);
        return;
    }
    // its own filter (kept from when it was the active list)
    let shown: Vec<&crate::listing::Entry> = p.entries.iter().filter(|e| crate::filter::matches(&e.name, &p.filter).is_some()).collect();
    if shown.is_empty() {
        f.render_widget(Paragraph::new(Line::styled(if p.filter.is_empty() { "empty" } else { "no match" }, fg(OVERLAY0))), rows);
        return;
    }
    let h = rows.height as usize;
    // its cursor stays in view
    let focus_at = p.focus.as_ref().and_then(|n| shown.iter().position(|e| e.name == *n));
    let mut offset = p.offset.min(shown.len().saturating_sub(h));
    if let Some(at) = focus_at {
        if at < offset {
            offset = at;
        } else if at >= offset + h {
            offset = at + 1 - h;
        }
    }
    let fade_out = across(app);
    let now = SystemTime::now();
    let lines: Vec<Line> = shown
        .iter()
        .enumerate()
        .skip(offset)
        .take(h)
        .map(|(i, e)| {
            // one column in from the frame; as in the list: the icon, names gray with a
            // hint of their kind, folders bold, the extension shaded, hidden ones dimmed
            let w = w.saturating_sub(1);
            let label = if e.is_dir { format!("{}/", e.name) } else { e.name.clone() };
            let icon = file_icon(&e.name, e.kind);
            let icon_w = icon.width() + 1;
            let dim = |c: Color| if e.hidden { blend(c, BASE, 0.55) } else { c };
            let mut style = fg(dim(name_tint(e.kind)));
            if e.is_dir {
                style = style.bold();
            }
            // where its cursor is: a quiet bar (it isn't the active list)
            let mut bg = BASE;
            if Some(i) == focus_at {
                bg = blend(SURFACE1, BASE, 0.6);
            }
            // arrivals glow, as in the list
            if let Some(t) = app.flash.get(&e.path) {
                let k = 1.0 - t.elapsed().as_secs_f32() / FLASH.as_secs_f32();
                bg = blend(GREEN, BASE, 0.45 * k.max(0.0));
            }
            let lead = |room: usize| {
                let mut v = vec![Span::raw(" "), Span::styled(format!("{icon} "), fg(dim(kind_color(e.kind))))];
                let names = name_spans(&label, e.is_dir, room, style, bg);
                let used: usize = names.iter().map(|s| s.width()).sum();
                v.extend(names);
                v.push(Span::raw(" ".repeat(room.saturating_sub(used))));
                // a little quieter than the active list
                fade_spans(&mut v, bg, 0.85);
                v
            };
            let mut row = lead(w.saturating_sub(icon_w));
            // two panels switching: this list was the wide one; its size and date fade
            // out while there's room for them
            if let Some(k) = fade_out.filter(|_| w >= icon_w + 9 + 2 + 16 + 12) {
                let b = if e.is_dir { match app.sizes.get(&e.path) { crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => Some(b), _ => None } } else { Some(e.size) };
                let mut right = b.map_or_else(|| vec![Span::raw(" ".repeat(9))], |b| size_cell(&app.cfg, b, false, e.is_dir, 9, |c| c));
                right.push(Span::raw("  "));
                right.push(Span::styled(format!("{:>16}", e.modified.map(|t| dates::list(t, now)).unwrap_or_default()), fg(blend(TEXT, BASE, 0.5))));
                fade_spans(&mut right, BASE, 1.0 - k);
                row = lead(w - icon_w - 9 - 2 - 16);
                row.extend(right);
            }
            Line::from(row).style(Style::default().bg(bg))
        })
        .collect();
    f.render_widget(Paragraph::new(lines), rows);
    scrollbar(f, Rect { y: rows.y, height: rows.height, ..area }, shown.len(), h, offset, line_c);
}

/// Alt+↓: the folders visited, newest first, in the other panel's column, one row
/// each: name, then where it is (shaded). The first row is where the list was opened.
fn draw_history(f: &mut Frame, area: Rect, app: &mut App) {
    let Mode::History(h) = &app.mode else { return };
    let (cursor, filter, send, origin) = (h.cursor, h.filter.clone(), h.send, h.origin.clone());
    let what = match h.sources.as_slice() {
        [one] => one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        many => format!("{} items", many.len()),
    };
    let items = app.history_shown();
    let accent = if send.is_some() { PEACH } else { LAVENDER };
    let line_c = blend(accent, BASE, 0.55);
    let lx = area.x;
    let buf = f.buffer_mut();
    for y in area.y..area.y + area.height {
        if let Some(c) = buf.cell_mut((lx, y)) {
            c.set_symbol("│").set_fg(line_c);
        }
    }
    let inner = Rect { x: lx + 2, y: area.y, width: area.width.saturating_sub(3), height: area.height };
    let w = inner.width as usize;
    let head = match send {
        Some(true) => format!("Move {what} to"),
        Some(false) => format!("Copy {what} to"),
        None => "History".into(),
    };
    let mut title = vec![Span::styled(trunc(&head, w), fg(accent).bold())];
    if !filter.is_empty() {
        title.push(Span::styled(format!(" {filter}"), fg(if items.is_empty() { RED } else { PEACH }).bold()));
    }
    f.render_widget(Paragraph::new(Line::from(title)), Rect { height: 1, ..inner });
    f.render_widget(Paragraph::new(Line::styled("─".repeat(w), fg(blend(accent, BASE, 0.35)))), Rect { y: inner.y + 1, height: 1, ..inner });
    let rows = Rect { y: inner.y + 2, height: inner.height.saturating_sub(2), ..inner };
    if items.is_empty() {
        f.render_widget(Paragraph::new(Line::styled("no match", fg(OVERLAY0))), rows);
        return;
    }
    let h = (rows.height as usize).max(1);
    let offset = cursor.saturating_sub(h - 1);
    let mut lines: Vec<Line> = Vec::new();
    for (i, p) in items.iter().enumerate().skip(offset).take(h) {
        // the path, ending in the folder: where it is shaded, the name bright; the first
        // row (where the list was opened) says so
        let name = format!("{}/", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string()));
        let bg = if i == cursor { cursor_bg() } else { BASE };
        let here = if *p == origin {
            " here"
        } else if i == 0 && crate::app::is_typed_path(&filter) && !p.is_dir() {
            if p.parent().is_some_and(|q| q.is_dir()) && send.is_some() { " new folder" } else { " not found" }
        } else {
            ""
        };
        let name = trunc(&name, w.saturating_sub(here.width()));
        let parent_full = crate::app::history_parent(p);
        let room = w.saturating_sub(name.width() + here.width());
        let parent = if room > 2 { trunc_start(&parent_full, room) } else { String::new() };
        let pad = w.saturating_sub(parent.width() + name.width() + here.width());
        // the filter's matches in the shown text, underlined in orange (as in the list)
        let full = format!("{parent_full}{name}");
        let ranges = if crate::app::is_typed_path(&filter) { Vec::new() } else { crate::filter::matches(&full, &filter).unwrap_or_default() };
        let cut = parent_full.chars().count() - parent.chars().count();
        let dim = fg(blend(OVERLAY0, bg, 0.85));
        let bright = fg(if i == cursor { TEXT } else { SUBTEXT }).bold();
        let mut spans: Vec<Span> = Vec::new();
        for (j, c) in parent.chars().chain(name.chars()).enumerate() {
            let at = if j < parent.chars().count() && cut > 0 && j == 0 { usize::MAX } else { j + cut };
            let base = if j < parent.chars().count() { dim } else { bright };
            let st = if ranges.iter().any(|&(a, b)| at >= a && at < b) { base.fg(PEACH).underlined() } else { base };
            match spans.last_mut() {
                Some(l) if l.style == st => l.content.to_mut().push(c),
                _ => spans.push(Span::styled(c.to_string(), st)),
            }
        }
        spans.push(Span::styled(here, dim.italic()));
        spans.push(Span::raw(" ".repeat(pad)));
        lines.push(Line::from(spans).style(Style::default().bg(bg)));
    }
    f.render_widget(Paragraph::new(lines), rows);
}

/// Files flying from the list into a space: a yellow label easing out along the way.
fn draw_flights(f: &mut Frame, app: &App) {
    let area = f.area();
    for fl in &app.flights {
        let t = fl.start.elapsed().as_secs_f32() / FLIGHT.as_secs_f32();
        if t >= 1.0 {
            continue;
        }
        let Some((to, _)) = app.hits.spaces.iter().find(|(_, s)| *s == fl.slot) else { continue };
        let e = 1.0 - (1.0 - t).powi(3); // ease out
        let lerp = |a: u16, b: u16| (a as f32 + (b as f32 - a as f32) * e).round() as u16;
        let (x, y) = (lerp(fl.from.0, to.x + 1), lerp(fl.from.1, to.y));
        let label = format!(" {} ", trunc(&fl.label, 24));
        let w = (label.width() as u16).min(area.width.saturating_sub(x));
        if w == 0 || y >= area.height {
            continue;
        }
        let r = Rect { x, y, width: w, height: 1 };
        f.render_widget(Clear, r);
        let color = if fl.copy { TEAL } else { YELLOW };
        f.render_widget(Paragraph::new(Line::styled(label, Style::default().fg(BASE).bg(color).bold())), r);
    }
}

// ----- left: path -----

fn draw_sidebar(f: &mut Frame, area: Rect, app: &mut App) {
    let ic = icons();
    let inner = Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area };
    let header = Line::from(vec![
        Span::styled(format!("{} ", ic.app), fg(BLUE)),
        Span::styled("lazyfile", fg(BLUE).bold()),
        Span::styled(format!(" {}", crate::VERSION), fg(SURFACE1)),
    ]);
    f.render_widget(Paragraph::new(header), Rect { height: 1, ..inner });
    let body = Rect { y: inner.y + 2, height: inner.height.saturating_sub(2), ..inner };
    // spaces on top, then the summary of a search, then the selection
    let used = app.spaces.used().len() as u16;
    let searching = app.search().is_some();
    // drives below the spaces: a gap, the heading, one row each
    let drives_h = if app.drives.is_empty() { 0 } else { (app.drives.len() as u16 + 2).min(body.height / 3) };
    let spaces_h = if app.selection.is_empty() && !searching { body.height - drives_h } else { (used.max(2) + 1).min(body.height / 3) };
    draw_spaces(f, Rect { height: spaces_h, ..body }, app);
    app.hits.drives.clear();
    if drives_h > 0 {
        let used_h = (used.max(if used == 0 { 2 } else { 0 }) + 1).min(spaces_h);
        let y = body.y + used_h + 1;
        let h = drives_h.min((body.y + body.height).saturating_sub(y));
        draw_drives(f, Rect { y, height: h, ..body }, app);
    }
    let mut y = body.y + spaces_h + drives_h + 1;
    let bottom = body.y + body.height;
    if searching && y < bottom {
        let sel_h = if app.selection.is_empty() { 0 } else { (app.selection_dirs().len() as u16 + 2).min((bottom - y) / 3) };
        let h = bottom - y - sel_h;
        let used = draw_search_summary(f, Rect { y, height: h, ..body }, app);
        app.hits.summary = Rect { y, height: used, ..body };
        y += used + 1;
    }
    if !app.selection.is_empty() && y < bottom {
        draw_selection(f, Rect { y, height: bottom - y, ..body }, app);
    }
}

/// Colors for the extension bar, in order (the rest is gray).
const EXT_COLORS: [Color; 6] = [BLUE, PEACH, GREEN, MAUVE, TEAL, PINK];

/// While searching: what the matches are made of. Extensions and size rows are
/// filters: click to narrow the list, click again to widen it. Returns the rows used.
/// (row, columns or the whole row, what a click does)
type Click = (u16, Option<(u16, u16)>, Facet);

/// What files are made of, to draw: extensions (most first) and size buckets.
struct StatsView<'a> {
    exts: &'a [(String, usize, u64)],
    sizes: [usize; crate::search::SIZE_BUCKETS],
    /// Four steps per bucket, when known: four thin bars per row.
    fine: Option<&'a [usize]>,
    ext_active: Option<&'a str>,
    size_active: Option<usize>,
    /// List every extension, not only the most common.
    all_exts: bool,
    /// Offer "show N more" / "show less".
    more: bool,
    /// First row shown while all are listed.
    ext_offset: usize,
}

/// The extension bar and list, and the size histogram, in at most `height` rows of
/// `width` columns; with the clickable rows.
fn stats_lines(v: &StatsView, width: usize, height: usize) -> (Vec<Line<'static>>, Vec<Click>) {
    let ext_total: usize = v.exts.iter().map(|e| e.1).sum();
    let Some(total) = std::num::NonZeroUsize::new(ext_total) else { return (Vec::new(), Vec::new()) };
    let buckets = match (v.sizes.iter().position(|&n| n > 0), v.sizes.iter().rposition(|&n| n > 0)) {
        (Some(a), Some(b)) => b - a + 1,
        _ => 0,
    };
    // wide enough: extensions and sizes side by side
    let two = width >= 44;
    let (ew, sw) = if two { ((width - 2) / 2, width - 2 - (width - 2) / 2) } else { (width, width) };
    let ext_room = if two { height.saturating_sub(1).max(buckets + 1) } else { height.saturating_sub(1 + 2 + buckets) };
    let (elines, eclicks) = ext_lines(v, ew, ext_room, total);
    let (slines, sclicks) = size_lines(v, sw);
    let mut lines: Vec<Line<'static>> = vec![Line::raw("")];
    let mut clicks: Vec<Click> = Vec::new();
    if two {
        // whole-row clicks become column clicks; line styles (the active row) move to the spans
        let flat = |l: &Line<'static>, w: usize| -> Vec<Span<'static>> {
            let mut spans: Vec<Span<'static>> = l.spans.iter().map(|sp| Span::styled(sp.content.clone(), l.style.patch(sp.style))).collect();
            let used: usize = spans.iter().map(|sp| sp.width()).sum();
            spans.push(Span::styled(" ".repeat(w.saturating_sub(used)), l.style));
            spans
        };
        for i in 0..elines.len().max(slines.len()) {
            let mut spans = elines.get(i).map(|l| flat(l, ew)).unwrap_or_else(|| vec![Span::raw(" ".repeat(ew))]);
            spans.push(Span::raw("  "));
            if let Some(l) = slines.get(i) {
                spans.extend(flat(l, sw));
            }
            lines.push(Line::from(spans));
        }
        clicks.extend(eclicks.into_iter().map(|(r, x, f)| (r + 1, Some(x.unwrap_or((0, ew as u16))), f)));
        clicks.extend(sclicks.into_iter().map(|(r, x, f)| (r + 1, Some(x.map(|(a, w)| (a + ew as u16 + 2, w)).unwrap_or((ew as u16 + 2, sw as u16))), f)));
    } else {
        let top = lines.len() as u16;
        clicks.extend(eclicks.into_iter().map(|(r, x, f)| (r + top, x, f)));
        lines.extend(elines);
        lines.push(Line::raw(""));
        let top = lines.len() as u16;
        clicks.extend(sclicks.into_iter().map(|(r, x, f)| (r + top, x, f)));
        lines.extend(slines);
    }
    lines.truncate(height);
    clicks.retain(|c| (c.0 as usize) < lines.len());
    (lines, clicks)
}

/// The extension bar and list in `width` columns and at most `height` rows.
fn ext_lines(v: &StatsView, width: usize, height: usize, total: std::num::NonZeroUsize) -> (Vec<Line<'static>>, Vec<Click>) {
    let dim = |a: f32| fg(blend(TEXT, BASE, a));
    let ext_total = total.get();
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut clicks: Vec<Click> = Vec::new();
    let color_of = |k: usize| if k < EXT_COLORS.len() { blend(EXT_COLORS[k], BASE, 0.8) } else { blend(TEXT, BASE, 0.3) };
    let label = |e: &str| if e.is_empty() { "(none)".to_string() } else { format!(".{e}") };
    lines.push(section_title("Extensions", width as u16, None));
    // the bar: each extension's share of the files, like GitHub's language bar
    let colored = v.exts.len().min(EXT_COLORS.len());
    let mut cells: Vec<Span> = Vec::new();
    let (mut used, mut acc) = (0usize, 0usize);
    let bar_y = lines.len() as u16;
    for (k, e) in v.exts.iter().take(colored).enumerate() {
        acc += e.1;
        let end = (acc * width + ext_total / 2) / total;
        if end > used {
            cells.push(Span::styled("▆".repeat(end - used), fg(color_of(k))));
            clicks.push((bar_y, Some((used as u16, (end - used) as u16)), Facet::Ext(e.0.clone())));
            used = end;
        }
    }
    if used < width {
        cells.push(Span::styled("▆".repeat(width - used), dim(0.3)));
    }
    lines.push(Line::from(cells));
    // the rows: the most common, or all of them; the active one always
    let room = height.saturating_sub(lines.len() + usize::from(v.more)).max(3);
    let limit = if v.all_exts { room } else { colored.min(room) };
    // all listed: scrolled by the wheel
    let from = if v.all_exts { v.ext_offset.min(v.exts.len().saturating_sub(limit)) } else { 0 };
    let mut rows: Vec<usize> = (from..v.exts.len().min(from + limit)).collect();
    if let Some(k) = v.ext_active.and_then(|x| v.exts.iter().position(|e| e.0 == x))
        && !rows.contains(&k)
    {
        rows.pop();
        rows.push(k);
    }
    let count_w = rows.iter().map(|&k| v.exts[k].1.to_string().width()).max().unwrap_or(1);
    for k in rows.iter().copied() {
        let e = &v.exts[k];
        let active = v.ext_active == Some(e.0.as_str());
        let pct = format!("{:>3}%", (e.1 * 100 + ext_total / 2) / total);
        let count = format!("{:>count_w$}", e.1);
        let room = width.saturating_sub(2 + pct.width() + 1 + count.width() + 1);
        let name = trunc(&label(&e.0), room);
        let pad = width.saturating_sub(2 + name.width() + pct.width() + 1 + count.width());
        let mut line = Line::from(vec![
            Span::styled(if active { "▌ " } else { "● " }, fg(if active { PEACH } else { color_of(k) })),
            Span::styled(name, if active { fg(TEXT).bold() } else { fg(SUBTEXT) }),
            Span::raw(" ".repeat(pad)),
            Span::styled(pct, dim(0.6)),
            Span::styled(format!(" {count}"), fg(TEXT)),
        ]);
        if active {
            line = line.style(Style::default().bg(SURFACE0));
        }
        clicks.push((lines.len() as u16, None, Facet::Ext(e.0.clone())));
        lines.push(line);
    }
    let hidden = v.exts.len().saturating_sub(rows.len());
    if v.more && (hidden > 0 || v.all_exts) {
        let text = if v.all_exts {
            if hidden > 0 { format!("  show less · {} of {} (scroll)", rows.len(), v.exts.len()) } else { "  show less".to_string() }
        } else {
            format!("  show {hidden} more")
        };
        clicks.push((lines.len() as u16, None, Facet::MoreExts));
        lines.push(Line::styled(text, fg(blend(PEACH, BASE, 0.8))));
    }
    (lines, clicks)
}

/// Up to four thin bars in one row of braille, one per dot row, top to bottom: two dots
/// per column across, scaled to `max`.
fn fine_bar(steps: &[usize], max: usize, width: usize) -> String {
    // dot bits by row: left column 0x01 0x02 0x04 0x40, right column 0x08 0x10 0x20 0x80
    const LEFT: [u32; 4] = [0x01, 0x02, 0x04, 0x40];
    const RIGHT: [u32; 4] = [0x08, 0x10, 0x20, 0x80];
    let halves: Vec<usize> = steps.iter().map(|&n| (n * width * 2).div_ceil(max.max(1))).collect();
    let cols = halves.iter().copied().max().unwrap_or(0).div_ceil(2);
    (0..cols)
        .map(|c| {
            let mut bits = 0u32;
            for (row, &h) in halves.iter().enumerate().take(4) {
                if h > 2 * c {
                    bits |= LEFT[row];
                }
                if h > 2 * c + 1 {
                    bits |= RIGHT[row];
                }
            }
            char::from_u32(0x2800 + bits).unwrap_or(' ')
        })
        .collect()
}

/// The size histogram, a bar per factor of ten, in `width` columns.
fn size_lines(v: &StatsView, width: usize) -> (Vec<Line<'static>>, Vec<Click>) {
    let dim = |a: f32| fg(blend(TEXT, BASE, a));
    let mut lines: Vec<Line<'static>> = vec![section_title("Sizes", width as u16, None)];
    let mut clicks: Vec<Click> = Vec::new();
    let mut first = v.sizes.iter().position(|&n| n > 0).unwrap_or(0);
    let mut last = v.sizes.iter().rposition(|&n| n > 0).unwrap_or(0);
    if let Some(b) = v.size_active {
        first = first.min(b);
        last = last.max(b);
    }
    let max = v.sizes.iter().copied().max().unwrap_or(1).max(1);
    // four steps per row when they add up (else one bar per row)
    const N: usize = crate::search::FINE_STEPS;
    let fine = v.fine.filter(|f| f.len() == v.sizes.len() * N && (0..v.sizes.len()).all(|b| f[b * N..b * N + N].iter().sum::<usize>() == v.sizes[b]));
    let fine_max = fine.map_or(1, |f| f.iter().copied().max().unwrap_or(1).max(1));
    let count_w = v.sizes.iter().map(|&n| n.to_string().width()).max().unwrap_or(1);
    for (b, &n) in v.sizes.iter().enumerate().take(last + 1).skip(first) {
        let active = v.size_active == Some(b);
        let count = format!("{:>count_w$}", n);
        let bar_w = width.saturating_sub(6 + 1 + count_w);
        // dotted (braille), two steps per column: lighter than solid blocks
        let bar = match fine {
            Some(f) => fine_bar(&f[b * N..b * N + N], fine_max, bar_w),
            None => {
                let halves = (n * bar_w * 2).div_ceil(max);
                format!("{}{}", "⣿".repeat(halves / 2), if halves % 2 == 1 { "⡇" } else { "" })
            }
        };
        let pad = width.saturating_sub(6 + bar.width() + count.width());
        let mut line = Line::from(vec![
            Span::styled(format!("{:>5} ", crate::search::SIZE_LABELS[b]), if active { fg(PEACH).bold() } else { dim(0.6) }),
            Span::styled(bar, fg(blend(magnitude_color((b + 1) / 3), BASE, 0.7))),
            Span::raw(" ".repeat(pad)),
            Span::styled(count, fg(TEXT)),
        ]);
        if active {
            line = line.style(Style::default().bg(SURFACE0));
        }
        clicks.push((lines.len() as u16, None, Facet::Size(b)));
        lines.push(line);
    }
    (lines, clicks)
}

fn draw_search_summary(f: &mut Frame, area: Rect, app: &mut App) -> u16 {
    let Some(s) = app.search() else { return 0 };
    if area.height < 3 {
        return 0;
    }
    let sum = &s.summary;
    let width = area.width as usize;
    let dim = |a: f32| fg(blend(TEXT, BASE, a));
    let mut clicks: Vec<Click> = Vec::new();
    let mut lines = vec![section_title("Matches", area.width, None)];
    lines.push(Line::from(vec![Span::styled(sum.files.to_string(), fg(TEXT).bold()), Span::styled(" files · ", dim(0.6)), Span::styled(human_size(sum.bytes), fg(TEXT).bold())]));
    if s.ext_filter.is_none() && s.size_filter.is_none() {
        lines.push(Line::from(vec![Span::styled(sum.dirs.to_string(), fg(TEXT).bold()), Span::styled(" folders", dim(0.6))]));
    } else {
        lines.push(Line::styled("filtered: click to widen", fg(PEACH)));
    }
    let view = StatsView {
        exts: &sum.exts,
        sizes: sum.sizes,
        fine: Some(&sum.fine),
        ext_active: s.ext_filter.as_deref(),
        size_active: s.size_filter,
        all_exts: s.all_exts,
        more: true,
        ext_offset: s.ext_offset,
    };
    let top = lines.len() as u16;
    let (more_lines, more_clicks) = stats_lines(&view, width, (area.height as usize).saturating_sub(lines.len()));
    // extension rows on screen (whole-row clicks), for the wheel to stop at the end
    let ext_rows = more_clicks.iter().filter(|c| c.1.is_none() && matches!(c.2, Facet::Ext(_))).count();
    lines.extend(more_lines);
    clicks.extend(more_clicks.into_iter().map(|(r, x, f)| (r + top, x, f)));
    lines.truncate(area.height as usize);
    let h = lines.len() as u16;
    f.render_widget(Paragraph::new(lines), area);
    app.hits.ext_rows = ext_rows;
    for (row, span, facet) in clicks {
        if row < h {
            let (x, w) = span.map(|(x, w)| (area.x + x, w)).unwrap_or((area.x, area.width));
            app.hits.facets.push((Rect { x, y: area.y + row, width: w, height: 1 }, facet));
        }
    }
    h
}

/// The selection, by folder: how many items in each, the total size. Click a folder to go there.
fn draw_selection(f: &mut Frame, area: Rect, app: &mut App) {
    if area.height < 2 {
        return;
    }
    let width = area.width as usize;
    let mut by_dir: std::collections::BTreeMap<std::path::PathBuf, usize> = Default::default();
    for p in &app.selection {
        *by_dir.entry(p.parent().map(|d| d.to_path_buf()).unwrap_or_default()).or_default() += 1;
    }
    // sizes of files (folders are counted by the size scanner when it knows them)
    let mut bytes = 0u64;
    let mut known = true;
    for p in app.selection.iter().take(2000) {
        match std::fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() => match app.sizes.get(p) {
                crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => bytes += b,
                _ => known = false,
            },
            Ok(m) => bytes += m.len(),
            Err(_) => {}
        }
    }
    known &= app.selection.len() <= 2000;
    // the count is in the list's frame; here the total size
    let total = format!(" {}{}", if known { "" } else { "≥" }, human_size(bytes));
    let title = "Selection";
    let rule = width.saturating_sub(title.width() + total.width() + 1);
    let mut lines = vec![Line::from(vec![
        Span::styled(title, fg(YELLOW).bold()),
        Span::styled(format!(" {}", "─".repeat(rule)), fg(SURFACE1)),
        Span::styled(total, fg(YELLOW)),
    ])];
    let room = area.height as usize - 1;
    let n = by_dir.len();
    for (k, (dir, count)) in by_dir.iter().enumerate() {
        if lines.len() > room || (lines.len() == room && k + 1 < n) {
            lines.push(Line::styled(format!(" … {} more folders", n - k), fg(OVERLAY0).italic()));
            break;
        }
        let y = area.y + lines.len() as u16;
        let here = *dir == app.cwd;
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| tilde(dir));
        let num = format!(" {count}");
        let shown = trunc(&name, width.saturating_sub(1 + num.width()));
        let pad = width.saturating_sub(1 + shown.width() + num.width());
        lines.push(Line::from(vec![
            Span::styled(if here { "▌" } else { " " }, fg(YELLOW)),
            Span::styled(shown, if here { fg(TEXT).bold() } else { fg(SUBTEXT) }),
            Span::raw(" ".repeat(pad)),
            Span::styled(num, fg(YELLOW)),
        ]));
        app.hits.folders.push((Rect { x: area.x, y, width: area.width, height: 1 }, dir.clone()));
    }
    f.render_widget(Paragraph::new(lines), area);
}

fn draw_spaces(f: &mut Frame, area: Rect, app: &mut App) {
    if area.height < 2 {
        return;
    }
    let picking = match &app.mode {
        Mode::Spaces { cursor, then } => Some((*cursor, *then)),
        _ => None,
    };
    let title = match picking {
        Some((_, Some('m'))) => Line::from(vec![Span::styled("Move to space… ", fg(PEACH).bold()), Span::styled("1-9", fg(LAVENDER).bold())]),
        Some((_, Some('e'))) => Line::from(vec![Span::styled("Eject drive… ", fg(PEACH).bold()), Span::styled("1-9", fg(LAVENDER).bold())]),
        Some((_, Some(_))) => Line::from(vec![Span::styled("Copy to space… ", fg(PEACH).bold()), Span::styled("1-9", fg(LAVENDER).bold())]),
        Some(_) => Line::from(vec![Span::styled("Spaces ", fg(PEACH).bold()), Span::styled("1-9 go · ⇧↑↓ reorder", fg(OVERLAY0))]),
        None => {
            // the key that opens the picker, as a keycap on the rule
            let rule = (area.width as usize).saturating_sub(6 + 1 + 5 + 1);
            Line::from(vec![
                Span::styled("Spaces", fg(BLUE)),
                Span::styled(format!(" {} ", "─".repeat(rule)), fg(SURFACE1)),
                Span::styled(" tab ", Style::default().fg(BASE).bg(OVERLAY0).bold()),
            ])
        }
    };
    let mut lines = vec![title];
    let sel_dirs = app.selection_dirs();
    let width = area.width as usize;
    let used = app.spaces.used();
    if used.is_empty() {
        lines.push(Line::styled(" W makes this folder a space", fg(OVERLAY0).italic()));
        lines.push(Line::styled(" move/copy targets join", fg(OVERLAY0).italic()));
    }
    let active = app.spaces.containing(&app.cwd);
    for (row, i) in used.into_iter().enumerate() {
        let sp = app.spaces.get(i).expect("slot").clone();
        let y = area.y + lines.len() as u16;
        if y >= area.y + area.height {
            break;
        }
        let is_active = active == Some(i);
        let exists = sp.root.is_dir();
        let under_cursor = picking.is_some_and(|(c, _)| c == row);
        let bar = Span::styled(if is_active { "▌" } else { " " }, fg(LAVENDER));
        let name_style = if !exists {
            fg(RED).add_modifier(Modifier::CROSSED_OUT)
        } else if is_active {
            fg(LAVENDER).bold()
        } else {
            fg(SUBTEXT)
        };
        // where you are inside it, dim: "photos ▸ 2024/raw"
        let inside = sp.at.as_ref().and_then(|a| a.strip_prefix(&sp.root).ok()).map(|r| r.display().to_string()).filter(|r| !r.is_empty());
        let pin = if sp.pinned { format!(" {}", icons().pin) } else { String::new() };
        let dot = if sel_dirs.iter().any(|d| d.starts_with(&sp.root)) { " ●" } else { "" };
        let key = format!(" {} ", i + 1);
        let room = width.saturating_sub(1 + key.width() + 1 + pin.width() + dot.width());
        let name = trunc(&sp.name(), room);
        let mut spans = vec![bar, Span::styled(name.clone(), name_style)];
        let mut used_w = 1 + name.width();
        if let Some(rel) = inside {
            let left = room.saturating_sub(name.width() + 3);
            if left > 2 {
                let t = format!(" ▸ {}", trunc_start(&rel, left));
                used_w += t.width();
                spans.push(Span::styled(t, fg(OVERLAY0)));
            }
        }
        spans.push(Span::styled(pin.clone(), fg(OVERLAY0)));
        spans.push(Span::styled(dot, fg(YELLOW)));
        used_w += pin.width() + dot.width();
        // the keycap on the right, like the panel numbers in lazyissue
        let pad = width.saturating_sub(used_w + key.width());
        spans.push(Span::raw(" ".repeat(pad)));
        let target = app.panel_slot() == Some(i) && app.panel_shown();
        let (kf, kb) = if under_cursor {
            (BASE, PEACH)
        } else if is_active {
            // the line to the list marks it: not inverted
            (LAVENDER, BASE)
        } else if target {
            (PEACH, BASE)
        } else if picking.is_some() {
            (TEXT, SURFACE1)
        } else {
            (OVERLAY0, BASE)
        };
        spans.push(Span::styled(key, Style::default().fg(kf).bg(kb).bold()));
        let mut line = Line::from(spans);
        if under_cursor {
            line = line.style(Style::default().bg(SURFACE0));
        }
        // a file just landed here: the row glows yellow and fades
        if let Some(fl) = app.flights.iter().filter(|fl| fl.slot == i).find(|fl| fl.start.elapsed() >= FLIGHT) {
            let k = 1.0 - (fl.start.elapsed() - FLIGHT).as_secs_f32() / LANDING.as_secs_f32();
            line = line.style(Style::default().bg(blend(if fl.copy { TEAL } else { YELLOW }, BASE, 0.35 * k.max(0.0))));
        }
        // a space that just came to be: the row pulses green three times, fading
        if let Some((_, t)) = app.space_born.filter(|(s, _)| *s == i) {
            let x = t.elapsed().as_secs_f32() / crate::app::BORN.as_secs_f32();
            if x < 1.0 {
                let pulse = 0.5 + 0.5 * (x * 3.0 * std::f32::consts::TAU).cos();
                let k = 0.75 * pulse * (1.0 - x * 0.6);
                line = line.style(Style::default().bg(blend(GREEN, BASE, k)).fg(if pulse > 0.5 { BASE } else { TEXT }));
            }
        }
        lines.push(line);
        app.hits.spaces.push((Rect { x: area.x, y, width: area.width, height: 1 }, i));
    }
    f.render_widget(Paragraph::new(lines), area);
}

/// Removable drives: name and free space, colored when it runs low. A click goes there.
fn draw_drives(f: &mut Frame, area: Rect, app: &mut App) {
    if area.height < 2 {
        return;
    }
    let width = area.width as usize;
    // in the picker: how to eject
    let hint = if matches!(app.mode, Mode::Spaces { .. }) { " e eject" } else { "" };
    let rule = width.saturating_sub(7 + hint.width());
    let mut lines = vec![Line::from(vec![Span::styled("Drives", fg(BLUE)), Span::styled(hint, fg(OVERLAY0)), Span::styled(format!(" {}", "─".repeat(rule)), fg(SURFACE1))])];
    let low = app.cfg.drive_low_free;
    let picking = matches!(app.mode, Mode::Spaces { .. });
    // the picker's cursor runs on from the spaces into the drives
    let cursor_slot = match app.mode {
        Mode::Spaces { cursor, .. } => app.picker_slots().get(cursor).copied(),
        _ => None,
    };
    // "free" after the sizes only when every name keeps some room (icon, bar, keycap: 6)
    let say_free = app.drives.iter().all(|d| width.saturating_sub(6 + crate::listing::rough_size(d.free).width() + 6) >= d.label.width().min(8));
    for (i, d) in app.drives.iter().enumerate() {
        let y = area.y + lines.len() as u16;
        if y >= area.y + area.height {
            break;
        }
        let here = app.cwd.starts_with(&d.root);
        let share = d.free_share();
        let free_color = if share < low / 3.0 {
            RED
        } else if share < low {
            PEACH
        } else {
            OVERLAY0
        };
        let icon = format!("{} ", icons().drive);
        // its borrowed space number, as a keycap like the spaces'
        let key = d.slot.map(|n| format!(" {} ", n + 1)).unwrap_or_default();
        // read-only: free space doesn't matter, that it can't be written does
        let free = if d.read_only {
            (if say_free { " read-only" } else { " ro" }).to_string()
        } else {
            format!(" {}{}", crate::listing::rough_size(d.free), if say_free { " free" } else { "" })
        };
        let free_color = if d.read_only { OVERLAY0 } else { free_color };
        let room = width.saturating_sub(1 + icon.width() + free.width() + key.width());
        let name = trunc(&d.label, room);
        let pad = room.saturating_sub(name.width());
        let under_cursor = cursor_slot.is_some() && d.slot == cursor_slot;
        let target = d.slot.is_some() && app.panel_slot() == d.slot && app.panel_shown();
        let (kf, kb) = if under_cursor {
            (BASE, PEACH)
        } else if here {
            (LAVENDER, BASE)
        } else if target {
            (PEACH, BASE)
        } else if picking {
            (TEXT, SURFACE1)
        } else {
            (OVERLAY0, BASE)
        };
        let mut line = Line::from(vec![
            Span::styled(if here { "▌" } else { " " }, fg(LAVENDER)),
            Span::styled(icon, fg(if here { LAVENDER } else { TEAL })),
            Span::styled(name, if here { fg(LAVENDER).bold() } else { fg(SUBTEXT) }),
            Span::raw(" ".repeat(pad)),
            Span::styled(free, if free_color == OVERLAY0 { fg(free_color) } else { fg(free_color).bold() }),
            Span::styled(key, Style::default().fg(kf).bg(kb).bold()),
        ]);
        let rect = Rect { x: area.x, y, width: area.width, height: 1 };
        if under_cursor {
            line = line.style(Style::default().bg(SURFACE0));
        }
        if let Some(n) = d.slot {
            // files just landed here: the row glows and fades
            if let Some(fl) = app.flights.iter().filter(|fl| fl.slot == n).find(|fl| fl.start.elapsed() >= FLIGHT) {
                let k = 1.0 - (fl.start.elapsed() - FLIGHT).as_secs_f32() / LANDING.as_secs_f32();
                line = line.style(Style::default().bg(blend(if fl.copy { TEAL } else { YELLOW }, BASE, 0.35 * k.max(0.0))));
            }
            // a space number like any: flights land here, clicks go here
            app.hits.spaces.push((rect, n));
        }
        lines.push(line);
        app.hits.drives.push((rect, i));
    }
    f.render_widget(Paragraph::new(lines), area);
}

/// Quick edit: the file's lines with numbers, highlighted, changed lines marked on the
/// left (peach changed, green added, a red mark where lines were removed).
fn draw_editor(f: &mut Frame, area: Rect, app: &mut App) {
    let wrap_style = lit_style(app, Lit::Wrap, OVERLAY0);
    let Mode::Edit(ed) = &mut app.mode else { return };
    if area.height < 4 || area.width < 12 {
        return;
    }
    let name = ed.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let kind = kind_of(&name, false);
    let mut head = vec![
        Span::styled(format!("{} ", file_icon(&name, kind)), fg(kind_color(kind))),
        Span::styled(trunc(&name, (area.width as usize).saturating_sub(24)), fg(LAVENDER).bold()),
        Span::styled("  editing", fg(PEACH)),
    ];
    head.push(Span::styled(if ed.wrap { "  wrap" } else { "  no wrap" }, wrap_style));
    if ed.saving {
        head.push(Span::styled("  saving…", fg(YELLOW)));
    } else if ed.dirty() {
        head.push(Span::styled("  ● changed", fg(YELLOW)));
    }
    f.render_widget(Paragraph::new(Line::from(head)), Rect { height: 1, ..area });
    // the text, below a gap; the last row asks when leaving with changes
    let ask = ed.leaving || ed.finding.is_some();
    let text_area = Rect { y: area.y + 2, height: area.height - 2 - u16::from(ask), ..area };
    let digits = ed.lines.len().to_string().len().max(2);
    let gutter = 1 + digits + 1;
    let text_w = (text_area.width as usize).saturating_sub(gutter);
    ed.origin = (text_area.x + gutter as u16, text_area.y);
    let (rows, (cx, cy)) = ed.view(text_area.height as usize, text_w);
    let row = ed.row;
    let (marks, removed) = ed.marks();
    let last = ed.lines.len().saturating_sub(1);
    let cur_bg = blend(SURFACE0, BASE, 0.6);
    let out: Vec<Line> = rows
        .into_iter()
        .map(|r| {
            let n = r.line;
            let (bar, color) = match marks.get(n) {
                Some(crate::editor::Mark::Changed) => ("▎", PEACH),
                Some(crate::editor::Mark::Added) => ("▎", GREEN),
                // removed lines were just before this one (or after the last)
                _ if r.first && (removed == Some(n) || (removed == Some(n + 1) && n == last)) => ("▔", RED),
                _ => (" ", BASE),
            };
            // the number on a line's first row only; wrapped rows get a faint mark
            let num = if r.first { format!("{:>digits$} ", n + 1) } else { format!("{:>digits$} ", "·") };
            let mut spans = vec![Span::styled(bar, fg(color)), Span::styled(num, fg(if n == row { OVERLAY0 } else { SURFACE1 }))];
            spans.extend(r.text.spans);
            let line = Line::from(spans);
            if n == row { line.style(Style::default().bg(cur_bg)) } else { line }
        })
        .collect();
    f.render_widget(Paragraph::new(out), text_area);
    app.hits.preview = text_area;
    let x = (text_area.x as usize + gutter).saturating_add(cx);
    let y = (text_area.y as usize).saturating_add(cy);
    if let Some(text) = &ed.finding {
        let (cur, total) = ed.find_count();
        let count = match (total, text.is_empty()) {
            (_, true) => String::new(),
            (0, _) => "  no match".into(),
            _ => format!("  {cur}/{total}"),
        };
        let q = Line::from(vec![
            Span::styled("Find ", fg(PEACH).bold()),
            Span::styled(text.clone(), fg(TEXT)),
            Span::styled(count, fg(if total == 0 { RED } else { OVERLAY0 })),
            Span::styled("   ↓↑ next/previous  esc close", fg(OVERLAY0)),
        ]);
        let row = Rect { y: area.y + area.height - 1, height: 1, ..area };
        f.render_widget(Paragraph::new(q), row);
        f.set_cursor_position((row.x.saturating_add(5).saturating_add(text.width() as u16), row.y));
    } else if !ask {
        if cy != usize::MAX {
            f.set_cursor_position((x as u16, y as u16));
        }
    } else {
        let q = Line::from(vec![
            Span::styled("Save changes? ", fg(PEACH).bold()),
            Span::styled("y", fg(LAVENDER).bold()),
            Span::styled(" save  ", fg(OVERLAY0)),
            Span::styled("n", fg(LAVENDER).bold()),
            Span::styled(" discard  ", fg(OVERLAY0)),
            Span::styled("other key", fg(LAVENDER).bold()),
            Span::styled(" keep editing", fg(OVERLAY0)),
        ]);
        f.render_widget(Paragraph::new(q), Rect { y: area.y + area.height - 1, height: 1, ..area });
    }
}

/// Cut from the start: "…/dev/project".
pub fn trunc_start(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut out: Vec<char> = Vec::new();
    let mut w = 1;
    for &c in chars.iter().rev() {
        let cw = c.width().unwrap_or(0);
        if w + cw > max {
            break;
        }
        out.push(c);
        w += cw;
    }
    out.reverse();
    format!("…{}", out.into_iter().collect::<String>())
}

fn section_title(name: &str, width: u16, count: Option<usize>) -> Line<'static> {
    let right = count.map(|c| format!(" {c}")).unwrap_or_default();
    let rule = (width as usize).saturating_sub(name.width() + right.width() + 1);
    Line::from(vec![
        Span::styled(name.to_string(), fg(BLUE)),
        Span::styled(format!(" {}", "─".repeat(rule)), fg(SURFACE1)),
        Span::styled(right, fg(OVERLAY0)),
    ])
}

// ----- center: list -----

const SELECT_TINT: f32 = 0.16;
/// The cursor row: a clear lavender tint and a bar on the left.
const CURSOR_TINT: f32 = 0.24;

fn cursor_bg() -> Color {
    blend(LAVENDER, BASE, CURSOR_TINT)
}

/// The mark at the start of a row: yellow when selected, lavender for the cursor.
fn row_mark(selected: bool, cursor: bool) -> Span<'static> {
    match (selected, cursor) {
        (true, _) => Span::styled("▌", fg(YELLOW)),
        (false, true) => Span::styled("▌", fg(LAVENDER)),
        _ => Span::raw(" "),
    }
}

fn draw_list(f: &mut Frame, area: Rect, app: &mut App) {
    let selecting = !app.selection.is_empty();
    // reading a file: the focus is in the preview
    // muted while the focus is elsewhere: reading a file, picking a space, in the history
    let muted = app.reading || matches!(app.mode, Mode::Spaces { .. } | Mode::History(_));
    // inside an archive: its own color (it isn't a real folder)
    let base = if app.archive.is_some() { PEACH } else { LAVENDER };
    let border = if selecting { YELLOW } else if muted { SURFACE1 } else { base };
    let ic = icons();
    let mut title = vec![Span::styled(" ", fg(border))];
    if app.archive.is_some() {
        title.push(Span::styled(format!("{} ", file_icon("a.zip", crate::theme::Kind::Archive)), fg(PEACH)));
    }
    title.extend(path_title(app, area.width as usize * 3 / 4));
    title.push(Span::raw(" "));
    // in a git repository: its branch, ahead / behind its upstream
    if let Some(g) = app.git.as_deref()
        && let Some(b) = &g.branch
    {
        let mut s = format!("⎇ {b}");
        if g.ahead > 0 {
            s.push_str(&format!(" ↑{}", g.ahead));
        }
        if g.behind > 0 {
            s.push_str(&format!(" ↓{}", g.behind));
        }
        title.push(Span::styled(s, fg(blend(MAUVE, BASE, 0.8))));
        if g.changed() > 0 {
            title.push(Span::styled(format!(" · {} changed", g.changed()), fg(blend(PEACH, BASE, 0.7))));
        }
        if g.ignored(&app.cwd) {
            title.push(Span::styled(" · ignored", fg(blend(TEXT, BASE, 0.45)).italic()));
        }
        title.push(Span::raw(" "));
    }
    if !app.filter.is_empty() || app.filtering {
        let none = !app.filter.is_empty() && app.match_count() == 0;
        title.push(Span::styled(format!("{} ", ic.filter), fg(if none { RED } else { PEACH })));
        title.push(Span::styled(app.filter.clone(), fg(if none { RED } else { PEACH }).bold()));
        // keys = "vim": typing into it after /
        if app.filtering {
            title.push(Span::styled(" ", Style::default().bg(PEACH)));
        }
        title.push(Span::raw(" "));
    }
    let mut bottom: Vec<(String, Color)> = Vec::new();
    if selecting {
        let dirs = app.selection_dirs().len();
        let s = if dirs > 1 { format!("{} selected in {dirs} folders", app.selection.len()) } else { format!("{} selected", app.selection.len()) };
        bottom.push((s, YELLOW));
    }
    let mut sort = format!("by {}", app.sort.key.label());
    if app.sort.reverse {
        sort.push_str(" ↑");
    }
    bottom.push((sort, lit_color(app, Lit::Sort, OVERLAY0)));
    if app.show_hidden {
        bottom.push(("hidden shown".into(), lit_color(app, Lit::Hidden, OVERLAY0)));
    }
    if app.sizes.busy() {
        bottom.push(("⟳ sizes".into(), OVERLAY0));
    }
    let count = if app.filter.is_empty() { format!("{}/{}", app.cursor + 1, app.view.len()) } else { format!("{} match", app.match_count()) };
    // the count changes with hidden files: lit with them
    bottom.push((if app.view.is_empty() { "empty".into() } else { count }, lit_color(app, Lit::Hidden, OVERLAY0)));
    let mut block = panel_block(border).title(Line::from(title)).title_bottom(segs(&bottom, border));
    // bottom left: the free space of the drive this folder is on (colored as it runs low,
    // like the drives in the sidebar); left out when the frame is too narrow for both
    if let Some((free, total)) = app.free_space() {
        let text = format!("{} free", crate::listing::rough_size(free));
        let used: usize = bottom.iter().map(|(t, _)| t.width() + 3).sum::<usize>() + 3;
        if (area.width as usize) > used + text.width() + 6 {
            let share = if total == 0 { 1.0 } else { free as f64 / total as f64 };
            let low = app.cfg.drive_low_free;
            let c = if share < low / 3.0 {
                RED
            } else if share < low {
                PEACH
            } else {
                OVERLAY0
            };
            block = block.title_bottom(Line::from(vec![Span::styled("─ ", fg(border)), Span::styled(text, fg(c)), Span::raw(" ")]).left_aligned());
        }
    }
    let inner = block.inner(area);
    f.render_widget(block, area);
    let list = Rect { x: inner.x, width: inner.width, ..inner };
    app.hits.list = list;

    if let Some(e) = &app.error {
        f.render_widget(Paragraph::new(Line::styled(format!("  {} {e}", ic.warn), fg(RED))), list);
        return;
    }
    if app.view.is_empty() && app.loading.is_some() {
        f.render_widget(Paragraph::new(Line::styled("  reading…", fg(OVERLAY0).italic())), list);
        return;
    }
    if app.view.is_empty() {
        f.render_widget(Paragraph::new(Line::styled("  (empty folder)", fg(OVERLAY0).italic())), list);
        return;
    }

    let h = list.height as usize;
    // keep the cursor in view with a margin of 2 rows (unless the wheel scrolled away)
    let margin = 2.min(h / 4);
    if app.follow {
        if app.cursor < app.offset + margin {
            app.offset = app.cursor.saturating_sub(margin);
        } else if app.cursor + margin >= app.offset + h {
            app.offset = (app.cursor + margin + 1).saturating_sub(h);
        }
    }
    app.offset = app.offset.min(app.view.len().saturating_sub(h));
    app.hits.list_offset = app.offset;
    scrollbar(f, Rect { y: list.y, height: list.height, ..area }, app.view.len(), h, app.offset, border);

    // sizes in bytes, shaded by size relative to the biggest item in this folder
    let size_of = |e: &crate::listing::Entry| -> Option<u64> {
        if !e.is_dir || app.archive.is_some() {
            return Some(e.size);
        }
        match app.sizes.get(&e.path) {
            crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => Some(b),
            _ => None,
        }
    };
    let max_size = app.view.iter().filter_map(|&i| size_of(&app.entries[i])).max().unwrap_or(0);
    let size_w = if app.cfg.magnitude_sizes() { 9 } else { max_size.to_string().len().max(4) + 1 };
    let now = SystemTime::now();
    // dates are shaded by age relative to this folder: its newest item brightest
    let ages = app.view.iter().filter_map(|&i| app.entries[i].modified).map(|t| dates::log_age(t, now));
    let ages = ages.fold(None, |acc: Option<(f64, f64)>, a| Some(acc.map_or((a, a), |(lo, hi)| (lo.min(a), hi.max(a)))));
    // two panels switching: the size and date fade in as this list widens
    let fade = if app.panel_shown() { across(app).unwrap_or(1.0) } else { 1.0 };
    let ctx = RowCtx { now, size_w, ages, fade, max_size: app.cfg.size_bars.then_some(max_size).filter(|&m| m > 0) };
    let w = list.width as usize;
    let mut lines = Vec::with_capacity(h);
    // each row's columns at the right (size, bar, date): they stay put in a transition
    let mut fixed_w = Vec::with_capacity(h);
    for r in app.offset..(app.offset + h).min(app.view.len()) {
        let (line, fixed) = list_row(app, r, w, &ctx);
        lines.push(line);
        fixed_w.push(fixed);
    }
    app.list_shot = lines.clone();
    let turn = app.turn.as_ref().map(|t| (t.start.elapsed().as_secs_f32() / app.turn_len().as_secs_f32(), t.deeper));
    match turn {
        Some((t, deeper)) if t < 1.0 => draw_turn(f, list, app, lines, &fixed_w, t, deeper),
        _ => {
            app.turn = None;
            f.render_widget(Paragraph::new(lines), list);
        }
    }
}

/// Into or out of a folder, `t` of the way (0…1): the old rows fade out where they
/// were; the new names slide in from the right (deeper) or the left and fade in. The
/// columns at the right (`fixed_w` per row: size, bar, date) stay put: a character
/// that differs from the old one there fades in (or the old one out), the rest just
/// is.
fn draw_turn(f: &mut Frame, list: Rect, app: &App, lines: Vec<Line<'static>>, fixed_w: &[usize], t: f32, deeper: bool) {
    const COLS: f32 = 8.0;
    let k = 1.0 - (1.0 - t).powi(3); // where they are: ease out
    // how visible: evenly over the whole time going in; going up, the folder you come
    // back to is there at once (only the one you leave fades)
    let a = t;
    let shown = if deeper { a } else { 1.0 };
    let old: Vec<Line<'static>> = app
        .turn
        .as_ref()
        .map(|turn| {
            turn.old
                .iter()
                .cloned()
                .map(|mut l| {
                    fade_spans(&mut l.spans, BASE, 1.0 - a);
                    if let Some(bg) = l.style.bg {
                        l.style = l.style.bg(blend(bg, BASE, 1.0 - a));
                    }
                    l
                })
                .collect()
        })
        .unwrap_or_default();
    f.render_widget(Paragraph::new(old), list);
    // the new rows, drawn aside, then laid over the old ones where they show anything
    let mut buf = ratatui::buffer::Buffer::empty(list);
    ratatui::widgets::Widget::render(Paragraph::new(lines), list, &mut buf);
    let shift = ((1.0 - k) * COLS).round() as i32 * if deeper { 1 } else { -1 };
    let fade_in = |c: &mut ratatui::buffer::Cell, by: f32| {
        if let Color::Rgb(..) = c.fg {
            c.fg = blend(c.fg, BASE, by);
        }
        if let Color::Rgb(..) = c.bg {
            c.bg = blend(c.bg, BASE, by);
        }
    };
    // (a cell with a ground of its own, the cursor's, counts: its ground fades in too)
    let blank = |c: &ratatui::buffer::Cell| c.symbol() == " " && matches!(c.bg, Color::Reset | BASE);
    let out = f.buffer_mut();
    let right = list.x + list.width;
    for (i, y) in (list.y..list.y + list.height).enumerate() {
        let fixed = right - (fixed_w.get(i).copied().unwrap_or(0) as u16).min(list.width);
        // the names: sliding, up to where the fixed columns start
        for x in list.x..fixed {
            let mut c = buf[(x, y)].clone();
            let tx = x as i32 + shift;
            if tx < list.x as i32 || tx >= fixed as i32 || blank(&c) {
                continue;
            }
            fade_in(&mut c, shown);
            out[(tx as u16, y)] = c;
        }
        // the fixed columns: the same character stays, another one fades in
        for x in fixed..right {
            let mut c = buf[(x, y)].clone();
            let same = out[(x, y)].symbol() == c.symbol();
            if blank(&c) && !same {
                continue; // the old one fading out shows
            }
            if !same {
                fade_in(&mut c, shown);
            }
            out[(x, y)] = c;
        }
    }
}

/// A scrollbar on the right border of `area`, only when `total` rows overflow `view`.
fn scrollbar(f: &mut Frame, area: Rect, total: usize, view: usize, offset: usize, border: Color) {
    if total <= view {
        return;
    }
    let mut sb = ScrollbarState::new(total.saturating_sub(view)).position(offset).viewport_content_length(view);
    f.render_stateful_widget(
        Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(Some("│"))
            .thumb_symbol("┃")
            .track_style(fg(border))
            .thumb_style(fg(border).bold()),
        area,
        &mut sb,
    );
}

struct RowCtx {
    now: SystemTime,
    /// How much of the size and date shows (1: all; less while two panels switch and
    /// this list became the wide one).
    fade: f32,
    /// Width of the size column.
    size_w: usize,
    /// The newest and oldest item of the folder, as [`dates::log_age`].
    ages: Option<(f64, f64)>,
    /// The biggest item's size: the size bars are drawn against it (None: no bars).
    max_size: Option<u64>,
}

/// Where a shortened name was cut (`…`), made easy to spot: the three characters
/// before it fade towards it, like text running under an edge.
fn shade_cut(spans: Vec<Span<'static>>, bg: Color) -> Vec<Span<'static>> {
    let mut chars: Vec<(char, Style)> = spans.iter().flat_map(|s| s.content.chars().map(move |c| (c, s.style))).collect();
    let Some(at) = chars.iter().position(|&(c, _)| c == '…') else { return spans };
    for (k, keep) in [(1, 0.3), (2, 0.55), (3, 0.8)] {
        if let Some((c, st)) = at.checked_sub(k).and_then(|i| chars.get_mut(i))
            && !c.is_whitespace()
            && let Some(Color::Rgb(..)) = st.fg
        {
            st.fg = st.fg.map(|f| blend(f, bg, keep));
        }
    }
    // back into runs of one style
    let mut out: Vec<Span<'static>> = Vec::new();
    for (c, st) in chars {
        match out.last_mut() {
            Some(s) if s.style == st => s.content.to_mut().push(c),
            _ => out.push(Span::styled(c.to_string(), st)),
        }
    }
    out
}

/// Columns of the size bar.
const BAR_W: usize = 5;

/// `part` of `whole` as a bar of `width` columns, in eighths (▏ … █); empty where none.
fn size_bar(part: u64, whole: u64, width: usize) -> String {
    let eighths = if whole == 0 { 0 } else { ((part as f64 / whole as f64) * (width * 8) as f64).round() as usize };
    let mut s = "█".repeat(eighths / 8);
    if eighths % 8 > 0 {
        s.push([' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'][eighths % 8]);
    }
    format!("{s:<width$}")
}

/// The list's title: where you are. In a space: its keycap and name, then the folders
/// inside it (`3 photos ▸ 2024/raw`); elsewhere the path from `~` or `/`. Folders at
/// 80 %, separators at 50 %, the shown folder bold.
fn path_title(app: &App, max: usize) -> Vec<Span<'static>> {
    let muted = app.reading || matches!(app.mode, Mode::Spaces { .. });
    path_title_of(app, &app.cwd, max, muted)
}

/// The title for a list of `dir`: its space (or drive) as a tab, then the path in it;
/// `muted`: in quiet colors (the other of two panels, or while reading).
fn path_title_of(app: &App, dir: &Path, max: usize, muted: bool) -> Vec<Span<'static>> {
    let dim = |a: f32| blend(TEXT, BASE, a);
    let mut head: Vec<Span<'static>> = Vec::new();
    // the space or drive the folder is in (the deeper one, when a space is on a drive)
    let space = app.spaces.containing(dir).and_then(|i| app.spaces.get(i)).map(|s| (s.root.clone(), s.name()));
    let drive = app.drives.iter().filter(|d| dir.starts_with(&d.root)).max_by_key(|d| d.root.as_os_str().len()).map(|d| (d.root.clone(), d.label.clone()));
    let place = match (space, drive) {
        (Some(s), Some(d)) => Some(if d.0.as_os_str().len() > s.0.as_os_str().len() { d } else { s }),
        (s, d) => s.or(d),
    };
    let (parts, last_is_head): (Vec<String>, bool) = match place {
        Some((root, name)) => {
            let rel: Vec<String> = dir.strip_prefix(&root).map(|r| r.iter().map(|c| c.to_string_lossy().into_owned()).collect()).unwrap_or_default();
            // the space's name as a tab: dark on its color, with a pointed end (its
            // number is in the sidebar, joined to this panel by a line)
            let tab = if muted { SURFACE1 } else { blend(LAVENDER, BASE, 0.75) };
            head.push(Span::styled(format!(" {name} "), Style::default().fg(BASE).bg(tab).bold()));
            head.push(Span::styled(icons().point, fg(tab)));
            if !rel.is_empty() {
                head.push(Span::raw(" "));
            }
            let empty = rel.is_empty();
            (rel, empty)
        }
        None => {
            let t = tilde(dir);
            let mut parts: Vec<String> = t.split('/').map(|p| p.to_string()).collect();
            if t.starts_with('/') {
                // "/" itself, or the root before the first folder
                parts[0] = String::new();
            }
            (parts, false)
        }
    };
    let head_w: usize = head.iter().map(|s| s.width()).sum();
    let sep = || Span::styled("/", fg(dim(0.5)));
    if last_is_head {
        return head;
    }
    // an absolute path starts with "" for the root
    let absolute = parts.first().is_some_and(|p| p.is_empty());
    let parts: Vec<String> = if absolute { parts.into_iter().skip(1).filter(|p| !p.is_empty()).collect() } else { parts };
    // drop leading folders until it fits: "…/raw"
    let room = max.saturating_sub(head_w + 1);
    let width = |ps: &[String]| ps.iter().map(|p| p.width()).sum::<usize>() + ps.len().saturating_sub(1);
    let mut from = 0;
    while from + 1 < parts.len() && width(&parts[from..]) + usize::from(absolute || from > 0) + if from > 0 { 1 } else { 0 } > room {
        from += 1;
    }
    let mut spans = head;
    if from > 0 {
        spans.push(Span::styled("…", fg(dim(0.5))));
        spans.push(sep());
    } else if absolute {
        spans.push(if parts.is_empty() { Span::styled("/", fg(TEXT).bold()) } else { sep() });
    }
    let n = parts.len();
    for (k, p) in parts[from..].iter().enumerate() {
        if k > 0 {
            spans.push(sep());
        }
        if from + k + 1 == n {
            spans.push(Span::styled(trunc(p, room), fg(TEXT).bold()));
            // a trailing slash: it's a folder
            spans.push(sep());
        } else {
            spans.push(Span::styled(p.clone(), fg(dim(0.8))));
        }
    }
    spans
}

/// A size cell in the configured format.
fn size_cell(cfg: &crate::config::Config, bytes: u64, estimate: bool, folder: bool, width: usize, shade: impl Fn(Color) -> Color) -> Vec<Span<'static>> {
    // folders: in parentheses, (12.3G); exact bytes have none, so they're dimmed instead
    if cfg.magnitude_sizes() {
        size_magnitude(bytes, estimate, folder, width, 1.0, shade)
    } else {
        size_spans(bytes, estimate, width, if folder { 0.5 } else { 1.0 }, cfg.size_underline, shade)
    }
}

/// A size with one decimal and a unit (`942`, `12.3k`, `1.2M`, `456.0G`): the decimal
/// points line up, which scans better than significant digits.
/// Returns the number and the unit index (0 bytes, 1 k, 2 M, 3 G, 4 T, 5 P).
pub fn magnitude(bytes: u64) -> (String, usize) {
    if bytes < 1000 {
        return (bytes.to_string(), 0);
    }
    let mut unit = 0;
    let mut v = bytes as f64;
    while v >= 1000.0 && unit < 5 {
        v /= 1000.0;
        unit += 1;
    }
    let fmt = |v: f64| format!("{v:.1}");
    let mut s = fmt(v);
    // 999.97k rounds to "1000.0": that is 1.0M
    if s.parse::<f64>().is_ok_and(|x| x >= 1000.0) && unit < 5 {
        unit += 1;
        s = fmt(v / 1000.0);
    }
    (s, unit)
}

/// The color of a size's magnitude, as in eza: the bigger the unit, the stronger.
fn magnitude_color(unit: usize) -> Color {
    match unit {
        0 => blend(TEXT, BASE, 0.45),
        1 => blend(TEXT, BASE, 0.7),
        2 => TEXT,
        3 => blend(PEACH, TEXT, 0.65),
        _ => blend(RED, TEXT, 0.7),
    }
}

/// A size with one decimal, right aligned in `width`, colored by magnitude;
/// the unit letter dimmer. `k` scales the brightness (folders: 0.5). With `bracket` the
/// size is put in parentheses, `(12.3G)`, which don't move the number: the last column
/// is kept for the closing one, and bytes put it where the unit goes.
fn size_magnitude(bytes: u64, estimate: bool, bracket: bool, width: usize, k: f32, shade: impl Fn(Color) -> Color) -> Vec<Span<'static>> {
    let (num, unit) = magnitude(bytes);
    let letter = ["", "k", "M", "G", "T", "P"][unit];
    let color = blend(magnitude_color(unit), BASE, k);
    let faint = fg(shade(blend(color, BASE, 0.6)));
    // number, unit column, bracket column
    let text_w = usize::from(estimate) + num.len() + 2;
    let mut spans = vec![Span::raw(" ".repeat(width.saturating_sub(text_w + usize::from(bracket))))];
    if bracket {
        spans.push(Span::styled("(", faint));
    }
    if estimate {
        spans.push(Span::styled("~", faint));
    }
    spans.push(Span::styled(num, fg(shade(color))));
    let tail = match (letter.is_empty(), bracket) {
        (true, true) => ") ".to_string(),
        (true, false) => "  ".to_string(),
        (false, true) => format!("{letter})"),
        (false, false) => format!("{letter} "),
    };
    spans.push(Span::styled(tail, faint));
    spans
}

/// A size in bytes, right aligned in `width`, without separators. Each digit's brightness
/// is its place in its group of three (hundreds 100 %, tens 80 %, ones 70 %), times the
/// group's (80 % for the last group, 5 % more per group towards the front), times `k`
/// (folders: 0.5). With `underline`, the hundreds digit of each group is underlined.
fn size_spans(bytes: u64, estimate: bool, width: usize, k: f32, underline: bool, shade: impl Fn(Color) -> Color) -> Vec<Span<'static>> {
    let digits = bytes.to_string();
    let n = digits.len();
    let mut spans = Vec::new();
    spans.push(Span::raw(" ".repeat(width.saturating_sub(n + usize::from(estimate)))));
    if estimate {
        spans.push(Span::styled("~", fg(shade(blend(TEXT, BASE, 0.6 * k)))));
    }
    for (i, c) in digits.chars().enumerate() {
        let pos = n - 1 - i; // 0 for the ones
        let place = [0.7, 0.8, 1.0][pos % 3];
        let group = (0.8 + 0.05 * (pos / 3) as f32).min(1.0);
        let mut st = fg(shade(blend(TEXT, BASE, place * group * k)));
        if underline && pos % 3 == 2 {
            st = st.underlined();
        }
        spans.push(Span::styled(c.to_string(), st));
    }
    spans
}

/// The color of a file name: gray, with a hint of the kind's color.
pub fn name_tint(kind: crate::theme::Kind) -> Color {
    use crate::theme::Kind;
    match kind {
        Kind::Dir | Kind::Text | Kind::Other => TEXT,
        k => blend(kind_color(k), TEXT, 0.35),
    }
}

/// Where the extension starts in a file name ("photo.jpg" → 5); None for ".bashrc" or "Makefile".
fn ext_start(name: &str) -> Option<usize> {
    name.rfind('.').filter(|&i| i > 0 && i + 1 < name.len())
}

/// Where `name`'s extension starts in `shown` (the name, maybe cut in the middle), in
/// characters: None when there's none or the cut took it.
fn ext_in(name: &str, shown: &str) -> Option<usize> {
    let ext = &name[ext_start(name)?..];
    shown.ends_with(ext).then(|| shown.chars().count() - ext.chars().count()).filter(|&i| i > 0)
}

/// A name in `style`, its extension (with the dot) at 80 % toward `bg`; cut in the
/// middle to `room` columns, the cut shaded.
fn name_spans(name: &str, is_dir: bool, room: usize, style: Style, bg: Color) -> Vec<Span<'static>> {
    let shown = trunc_middle(name, room);
    let mut spans = match (!is_dir).then(|| ext_in(name, &shown)).flatten() {
        Some(at) => {
            let cut = shown.char_indices().nth(at).map_or(shown.len(), |(b, _)| b);
            let ext_fg = style.fg.map_or(SUBTEXT, |c| blend(c, BASE, 0.8));
            vec![Span::styled(shown[..cut].to_string(), style), Span::styled(shown[cut..].to_string(), style.fg(ext_fg))]
        }
        None => vec![Span::styled(shown.clone(), style)],
    };
    if shown != name {
        spans = shade_cut(spans, bg);
    }
    spans
}

/// A row of the list, and how wide its columns at the right are (size, bar, date).
fn list_row(app: &App, r: usize, w: usize, ctx: &RowCtx) -> (Line<'static>, usize) {
    let now = ctx.now;
    let e = app.row(r).expect("row in view");
    let matched = app.is_match(r);
    let dim = !app.filter.is_empty() && !matched;
    let selected = app.selection.contains(&e.path);
    let cursor = r == app.cursor;
    let mut bg = match (selected, cursor) {
        (true, true) => blend(YELLOW, BASE, 0.30),
        (true, false) => blend(YELLOW, BASE, SELECT_TINT),
        (false, true) => cursor_bg(),
        (false, false) => BASE,
    };
    // new or changed files flash green and fade out
    if let Some(t) = app.flash.get(&e.path) {
        let k = 1.0 - t.elapsed().as_secs_f32() / FLASH.as_secs_f32();
        bg = blend(GREEN, bg, 0.45 * k.max(0.0));
    }
    // the filter shades non-matching rows to about 20 %
    let shade = |c: Color| if dim { blend(c, BASE, 0.22) } else { c };
    // names gray with a hint of the kind's color (folders bold and plain gray)
    let icon_color = if e.broken { RED } else { kind_color(e.kind) };
    let name_base = if e.broken {
        RED
    } else if selected {
        YELLOW
    } else {
        name_tint(e.kind)
    };
    // git: ignored items dimmed like hidden ones; changes marked beside the size
    let git = app.git.as_deref();
    let ignored = git.is_some_and(|g| g.ignored(&e.path));
    // hidden at 55 %; ignored by git: labeled, and at 75 % (icon too) where the ignoring
    // starts (inside an ignored folder every row is: dimming them all says nothing)
    let ignored_here = ignored && !git.is_some_and(|g| g.ignored(&app.cwd));
    let name_color = shade(if e.hidden && !selected {
        blend(name_base, BASE, 0.55)
    } else if ignored_here && !selected {
        blend(name_base, BASE, 0.75)
    } else {
        name_base
    });

    let size_w = ctx.size_w;
    // inside an archive a folder's size comes from its index
    let known = if e.is_dir && app.archive.is_none() { app.sizes.get(&e.path) } else { crate::sizes::Size::Exact(e.size) };
    let bytes = match known {
        crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => Some(b),
        _ => None,
    };
    let size = match known {
        crate::sizes::Size::Exact(b) => size_cell(&app.cfg, b, false, e.is_dir, size_w, shade),
        crate::sizes::Size::Estimate(b) => size_cell(&app.cfg, b, true, true, size_w, shade),
        crate::sizes::Size::Scanning => vec![Span::styled(format!("{:>size_w$}", "…"), fg(shade(blend(TEXT, BASE, 0.3))))],
        crate::sizes::Size::Unknown => vec![Span::raw(" ".repeat(size_w))],
    };
    let date = e.modified.map(|t| dates::list(t, now)).unwrap_or_default();
    // dates at 60 %, fading with age down to 30 %
    // newest in the folder 60 %, oldest 30 %
    let fresh = match (e.modified, ctx.ages) {
        (Some(t), Some((lo, hi))) if hi > lo => 0.6 - 0.3 * ((dates::log_age(t, now) - lo) / (hi - lo)) as f32,
        (Some(_), _) => 0.6,
        _ => 0.3,
    };
    // reading a file (or too narrow for the columns, beside command output): names only
    let right_w = if app.reading || w < size_w + 2 + 16 + 1 + 24 { 0 } else { size_w + 2 + 16 + 1 };
    // the size bar, when there's room for it too
    let bar_w = match ctx.max_size {
        Some(_) if right_w > 0 && w >= right_w + BAR_W + 1 + 32 => BAR_W + 1,
        _ => 0,
    };
    // the git mark: two columns, in a repository
    let git_w = if right_w > 0 && git.is_some() { 2 } else { 0 };
    let right_w = right_w + bar_w + git_w;

    let icon = file_icon(&e.name, e.kind);
    let mut spans = vec![
        row_mark(selected, cursor),
        Span::styled(format!("{icon} "), fg(shade(if ignored_here { blend(icon_color, BASE, 0.75) } else { icon_color }))),
    ];
    let mut name = e.name.clone();
    if e.is_dir {
        name.push('/');
    }
    // an empty folder says so; one with only (empty) folders below, once counted, too
    let hint = if e.empty {
        Some("  (empty)")
    } else if e.is_dir && matches!(app.sizes.get(&e.path), crate::sizes::Size::Exact(_)) && app.sizes.files(&e.path) == Some(0) {
        Some("  (no files)")
    } else if let Some(Some(what)) = app.enterable.get(&e.path) {
        Some(match *what {
            "snapshot" => "  (snapshot)",
            _ => "  (zip)",
        })
    } else if ignored_here || (ignored && e.is_dir) {
        // (files inside an ignored folder: the title says it, not every row)
        Some("  (ignored)")
    } else {
        None
    };
    let name_room = w.saturating_sub(right_w + 1 + icon.width() + 1 + 1 + hint.map_or(0, |h| h.width()) + usize::from(app.enterable.contains_key(&e.path)));
    let shown = trunc_middle(&name, name_room);
    let mut style = fg(name_color);
    if e.is_dir {
        style = style.add_modifier(Modifier::BOLD);
    }
    // the extension (with its dot) at 80 %; the filter's matched characters underlined
    // (only when the name wasn't cut)
    let ext_style = style.fg(blend(name_color, BASE, 0.8));
    let ext_at = if e.is_dir { None } else { ext_in(&name, &shown) };
    let ranges: &[(usize, usize)] = match app.matches.get(r).and_then(|m| m.as_ref()) {
        Some(rg) if shown == name => rg,
        _ => &[],
    };
    let mut run = String::new();
    let mut run_style = style;
    for (i, c) in shown.chars().enumerate() {
        let base = if ext_at.is_some_and(|x| i >= x) { ext_style } else { style };
        let st = if ranges.iter().any(|&(a, b)| i >= a && i < b) { base.fg(PEACH).underlined() } else { base };
        if st != run_style && !run.is_empty() {
            spans.push(Span::styled(std::mem::take(&mut run), run_style));
        }
        run_style = st;
        run.push(c);
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, run_style));
    }
    if shown != name {
        spans = shade_cut(spans, bg);
    }
    // an archive or snapshot: it opens as a folder
    if app.enterable.contains_key(&e.path) {
        spans.push(Span::styled("/", fg(shade(blend(MAUVE, bg, 0.7)))));
    }
    if e.is_symlink {
        spans.push(Span::styled(format!(" {}", icons().link), fg(shade(OVERLAY0))));
    }
    if let Some(h) = hint {
        // over the row's own background (the cursor's, a selection's), so it reads on any
        spans.push(Span::styled(h, fg(shade(blend(TEXT, bg, 0.4))).italic()));
    }
    if e.is_dir && app.has_selection_below(&e.path) {
        spans.push(Span::styled(" ●", fg(YELLOW)));
    }
    let used: usize = spans.iter().map(|s| s.width()).sum();
    let pad = w.saturating_sub(used + right_w);
    spans.push(Span::raw(" ".repeat(pad)));
    if app.reading {
        return (Line::from(spans).style(Style::default().bg(bg)), 0);
    }
    let mut right = Vec::new();
    if git_w > 0 {
        use crate::git::Level;
        right.push(match git.and_then(|g| g.mark(&e.path, e.is_dir)) {
            Some(m) => {
                let c = match m.level {
                    Level::Conflict => RED,
                    Level::Changed => PEACH,
                    Level::Untracked => TEAL,
                    Level::Staged => GREEN,
                };
                Span::styled(format!("{} ", m.ch), fg(shade(c)).bold())
            }
            None => Span::raw("  "),
        });
    }
    right.extend(size);
    // the size bar, right of the size
    if bar_w > 0 {
        let bar = bytes.zip(ctx.max_size).map_or_else(|| " ".repeat(BAR_W), |(b, m)| size_bar(b, m, BAR_W));
        right.push(Span::raw(" "));
        // over the row's own ground (the cursor's, a selection's): lighter than it, always
        right.push(Span::styled(bar, fg(shade(blend(if e.is_dir { BLUE } else { SUBTEXT }, bg, 0.18)))));
    }
    right.push(Span::raw("  "));
    right.push(Span::styled(format!("{date:>16} "), fg(shade(blend(TEXT, BASE, fresh)))));
    fade_spans(&mut right, bg, ctx.fade);
    let fixed: usize = right.iter().map(|s| s.content.width()).sum();
    spans.extend(right);
    (Line::from(spans).style(Style::default().bg(bg)), fixed)
}

/// How far two panels are in switching sides (eased, 0 to 1); None when they aren't.
fn across(app: &App) -> Option<f32> {
    let (t, kind) = app.slide?;
    let x = t.elapsed().as_secs_f32() / crate::app::SLIDE.as_secs_f32();
    (kind == crate::app::Slide::Across && x < 1.0).then(|| 1.0 - (1.0 - x).powi(3))
}

/// Fade spans toward the background `bg`: `k` 1 as they are, 0 gone.
fn fade_spans(spans: &mut [Span<'static>], bg: Color, k: f32) {
    if k >= 1.0 {
        return;
    }
    for s in spans {
        if let Some(c) = s.style.fg {
            s.style = s.style.fg(blend(c, bg, k));
        }
    }
}

fn draw_search(f: &mut Frame, area: Rect, app: &mut App) {
    let selecting = !app.selection.is_empty();
    let (sort_c, matching_style) = (lit_color(app, Lit::Sort, OVERLAY0), lit_style(app, Lit::Matching, OVERLAY0));
    let s = match (&mut app.mode, &mut app.parked_search) {
        (Mode::Search(s), _) => s,
        (_, Some(s)) => s,
        _ => return,
    };
    let ic = icons();
    let border = PEACH;
    let filters: Vec<String> = s.ext_filter.iter().map(|e| if e.is_empty() { "no extension".to_string() } else { format!(".{e}") }).chain(s.size_filter.map(|b| format!("{}–{}", crate::search::SIZE_LABELS[b], crate::search::SIZE_LABELS.get(b + 1).unwrap_or(&"")))).collect();
    // "12345 files" before narrowing, "123/12345 files" after
    let narrowed = !s.input.text().trim().is_empty() || !filters.is_empty() || s.grepping();
    let count = if narrowed { format!("{}/{} files", s.hits.len(), s.paths.len()) } else { format!("{} files", s.paths.len()) };
    let mut bottom = if s.checking() {
        vec![(format!("{count} · from the index, checking…"), OVERLAY0)]
    } else if !s.done {
        vec![(format!("{count} · listing…"), OVERLAY0)]
    } else if s.capped() {
        vec![(count, OVERLAY0), ("limit reached".to_string(), PEACH)]
    } else {
        vec![(count, OVERLAY0)]
    };
    if s.grepping() && !s.grep_done {
        bottom.push(("searching inside…".to_string(), PEACH));
    }
    bottom.insert(0, (if s.sort.is_some() { format!("by {}", s.sort_label()) } else { s.sort_label().to_string() }, sort_c));
    if !filters.is_empty() {
        bottom.insert(0, (filters.join(" · "), PEACH));
    }
    if selecting {
        bottom.insert(0, (format!("{} selected", app.selection.len()), YELLOW));
    }
    // never hidden in silence: how many in all, last (at the right end), a click opens
    // the list of what hides them
    app.hits.hidden_count = None;
    if s.hidden_total() > 0 || !s.skipped().is_empty() {
        let text = if s.hidden_total() > 0 { format!("{} hidden {}", s.hidden_total(), if s.hidden_open { "▾" } else { "▴" }) } else { format!("skipped {}", if s.hidden_open { "▾" } else { "▴" }) };
        let tw = text.width() as u16;
        // right-aligned, before " ─" and the corner
        app.hits.hidden_count = Some(Rect { x: (area.x + area.width).saturating_sub(3 + tw), y: area.y + area.height - 1, width: tw, height: 1 });
        bottom.push((text, MAUVE));
    }
    let block = panel_block(border)
        .title(Line::from(vec![
            Span::styled(format!(" {} Search below ", ic.search), fg(PEACH).bold()),
            Span::styled(format!("{} ", trunc(&tilde(&s.root), 40)), fg(TEXT)),
            if s.bad_regex {
                Span::styled("regex: invalid ", fg(RED))
            } else {
                Span::styled(if s.fuzzy { "fuzzy " } else if s.regex { "regex " } else { "text " }, matching_style)
            },
        ]))
        .title_bottom(segs(&bottom, border));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height < 3 {
        return;
    }
    let w = inner.width as usize;
    // the name query, and under it the text to look for inside files (Tab switches)
    let field = |inp: &crate::input::TextInput, focused: bool, room: usize| -> Vec<Span<'static>> {
        if focused { input_line(inp, room).spans } else { vec![Span::styled(trunc(&inp.text(), room), fg(SUBTEXT))] }
    };
    // one line: the name query on the left, the content query (or its hint) on the right
    let right_w = if s.in_grep || s.grepping() { (w / 2).max(20).min(w.saturating_sub(10)) } else { 28.min(w / 2) };
    let left_w = w.saturating_sub(right_w);
    let mut q = vec![Span::styled(format!(" {} ", ic.search), fg(if s.in_grep { OVERLAY0 } else { PEACH }))];
    q.extend(field(&s.input, !s.in_grep, left_w.saturating_sub(5)));
    f.render_widget(Paragraph::new(Line::from(q)), Rect { height: 1, width: left_w as u16, ..inner });
    let content = if s.in_grep || s.grepping() {
        let mut c = vec![Span::styled("≡ ", fg(if s.in_grep { PEACH } else { OVERLAY0 })), Span::styled("containing ", fg(OVERLAY0))];
        c.extend(field(&s.grep, s.in_grep, right_w.saturating_sub(14)));
        Line::from(c)
    } else {
        Line::from(vec![Span::styled("tab", fg(blend(LAVENDER, BASE, 0.6)).bold()), Span::styled(" search inside files", fg(blend(OVERLAY0, BASE, 0.7)))]).right_aligned()
    };
    f.render_widget(Paragraph::new(content), Rect { x: inner.x + left_w as u16, width: right_w.saturating_sub(1) as u16, height: 1, ..inner });
    // what's hidden: a section under the list, opened by a click on "· n hidden" in the
    // bottom border; a click on a row shows those again
    app.hits.hidden_chips.clear();
    let skipped = s.skipped();
    let mut section: Vec<(Line<'static>, Option<usize>)> = Vec::new();
    if s.hidden_open && (!s.hidden.is_empty() || !skipped.is_empty()) {
        let word_w = s.hidden.iter().map(|h| h.0.width()).max().unwrap_or(0).min(w / 2);
        for (k, (word, n, standing)) in s.hidden.iter().enumerate() {
            // from the config (search_hide): mauve; typed after `|`: peach
            let c = if *standing { MAUVE } else { PEACH };
            let word = trunc(word, word_w);
            section.push((
                Line::from(vec![
                    Span::styled(format!("  {word}{} ", " ".repeat(word_w.saturating_sub(word.width()))), fg(c)),
                    Span::styled(format!("{n:>8} hits "), fg(OVERLAY0)),
                    Span::styled("× show", fg(blend(OVERLAY0, BASE, 0.6))),
                ]),
                Some(k),
            ));
        }
        // the config's search_skip: never read, so no counts and nothing to click
        if !skipped.is_empty() {
            section.push((Line::styled(format!("  skipped {} (not read)", skipped.join(" ")), fg(blend(OVERLAY0, BASE, 0.7))), None));
        }
    }
    let list_h = inner.height - 2;
    let section_h = if section.is_empty() { 0 } else { (section.len() as u16 + 1).min(list_h / 2) };
    if section_h > 0 {
        let top = inner.y + 2 + list_h - section_h;
        let label = format!(" hidden ({}) ", s.hidden_total());
        let rule = format!("──{label}{}", "─".repeat(w.saturating_sub(label.width() + 2)));
        f.render_widget(Paragraph::new(Line::styled(rule, fg(blend(border, BASE, 0.5)))), Rect { y: top, height: 1, ..inner });
        for (row, (line, k)) in section.into_iter().take(section_h as usize - 1).enumerate() {
            let r = Rect { y: top + 1 + row as u16, height: 1, ..inner };
            if let Some(k) = k {
                app.hits.hidden_chips.push((r, k));
            }
            f.render_widget(Paragraph::new(line), r);
        }
    }
    let list = Rect { y: inner.y + 2, height: list_h - section_h, ..inner };
    let h = list.height as usize;
    let size_w = if app.cfg.magnitude_sizes() { 9 } else { 13 };
    if s.follow {
        if s.cursor < s.offset {
            s.offset = s.cursor;
        } else if s.cursor >= s.offset + h {
            s.offset = s.cursor + 1 - h;
        }
    }
    s.offset = s.offset.min(s.hits.len().saturating_sub(h));
    scrollbar(f, Rect { y: list.y, height: list.height, ..area }, s.hits.len(), h, s.offset, border);
    let mut lines = Vec::new();
    let shown: Vec<(usize, usize)> = s.hits.iter().copied().enumerate().skip(s.offset).take(h).collect();
    for (row, i) in shown {
        let idx = s.positions(i).to_vec();
        let i = &i;
        let (path, is_dir, file_size) = &s.paths[*i];
        let file_size = *file_size;
        let full = s.root.join(path);
        let selected = app.selection.contains(&full);
        let cursor = row == s.cursor;
        let bg = match (selected, cursor) {
            (true, true) => blend(YELLOW, BASE, 0.30),
            (true, false) => blend(YELLOW, BASE, SELECT_TINT),
            (false, true) => cursor_bg(),
            _ => BASE,
        };
        let name_start = path.rfind('/').map(|i| i + 1).unwrap_or(0);
        let kind = kind_of(&path[name_start..], *is_dir);
        let mut spans = vec![row_mark(selected, cursor), Span::styled(format!("{} ", file_icon(&path[name_start..], kind)), fg(kind_color(kind)))];
        // the size: files from the listing, folders when counted already
        // reading a file: names only
        let size = if app.reading {
            Vec::new()
        } else if *is_dir {
            match app.sizes.get(&full) {
                crate::sizes::Size::Exact(b) => size_cell(&app.cfg, b, false, true, size_w, |c| c),
                crate::sizes::Size::Estimate(b) => size_cell(&app.cfg, b, true, true, size_w, |c| c),
                _ => Vec::new(),
            }
        } else {
            size_cell(&app.cfg, file_size, false, false, size_w, |c| c)
        };
        let mut room = if size.is_empty() { w.saturating_sub(4) } else { w.saturating_sub(4 + size_w + 1) };
        // the matching line of a content search, after the path
        let snippet = s.grep_hits.get(i).map(|(line, text)| (format!("  {line}: "), text.clone()));
        if snippet.is_some() {
            room = room.min((path.chars().count()).max(room / 2));
        }
        // folders end in "/" like in the list
        let room = room.saturating_sub(usize::from(*is_dir));
        // long paths fold in the middle: where they start, …, where they end
        let chars: Vec<char> = path.chars().collect();
        let name_at = path[..name_start].chars().count();
        for at in fold_path(path, room) {
            let Some(at) = at else {
                spans.push(Span::styled("…", fg(SUBTEXT)));
                continue;
            };
            let c = chars[at];
            let orig = at as u32;
            let in_name = at >= name_at;
            let color = if selected {
                YELLOW
            } else if in_name {
                name_tint(kind)
            } else {
                OVERLAY0
            };
            // separators at about half of their part's color (on the row's own background,
            // or they vanish in the cursor bar)
            let base = if c == '/' {
                fg(blend(color, bg, 0.6))
            } else if in_name && *is_dir && !selected {
                fg(TEXT).bold()
            } else {
                fg(color)
            };
            let st = if idx.binary_search(&orig).is_ok() { base.fg(PEACH).underlined() } else { base };
            spans.push(Span::styled(c.to_string(), st));
        }
        spans = shade_cut(spans, bg);
        if *is_dir {
            spans.push(Span::styled("/", fg(blend(if selected { YELLOW } else { TEXT }, BASE, 0.5))));
        }
        if let Some((num, text)) = snippet {
            let used: usize = spans.iter().map(|s| s.width()).sum();
            let left = w.saturating_sub(used + if size.is_empty() { 0 } else { size_w + 1 } + 1);
            if left > num.width() + 3 {
                spans.push(Span::styled(num.clone(), fg(blend(TEXT, BASE, 0.4))));
                spans.push(Span::styled(trunc(&text, left - num.width()), fg(blend(TEXT, BASE, 0.75))));
            }
        }
        if !size.is_empty() {
            let used: usize = spans.iter().map(|s| s.width()).sum();
            spans.push(Span::raw(" ".repeat(w.saturating_sub(used + size_w + 1))));
            spans.extend(size);
        }
        lines.push(Line::from(spans).style(Style::default().bg(bg)));
    }
    if lines.is_empty() {
        let msg = if s.done { "  nothing found" } else { "  looking…" };
        lines.push(Line::styled(msg, fg(OVERLAY0).italic()));
    }
    f.render_widget(Paragraph::new(lines), list);
    app.hits.list = list;
}

// ----- right: preview -----

fn draw_preview(f: &mut Frame, area: Rect, app: &mut App) {
    app.hits.preview = Rect::default();
    app.hits.preview_facets.clear();
    let panel = area;
    // no frame: the room goes to the content; rows line up with the list's
    let inner = Rect { x: area.x + 2, y: area.y + 1, width: area.width.saturating_sub(4), height: area.height.saturating_sub(2) };
    if let Some(p) = &app.picker {
        let fs = p.font_size();
        app.preview_px = (inner.width as u32 * fs.width as u32, inner.height as u32 * fs.height as u32);
    }
    let area = inner;
    if app.cmd_list_shown() {
        return draw_command_list(f, area, app);
    }
    if app.cmd_output_shown() {
        return draw_command_output(f, area, app);
    }
    if matches!(app.mode, Mode::Edit(_)) {
        // editing: the panel gets the focus outline (the list's is dimmed while reading)
        f.render_widget(panel_block(LAVENDER), panel);
        draw_editor(f, area, app);
        return;
    }
    let Some(e) = app.preview_entry() else { return };
    let width = area.width as usize;
    let mut lines = vec![Line::from(vec![
        Span::styled(format!("{} ", file_icon(&e.name, e.kind)), fg(kind_color(e.kind))),
        Span::styled(trunc(&e.name, width.saturating_sub(3)), fg(if app.reading { LAVENDER } else { TEXT }).bold()),
    ])];
    let kv = |k: &str, v: String| {
        Line::from(vec![Span::styled(format!("{k:<10}"), fg(OVERLAY0)), Span::styled(trunc(&v, width.saturating_sub(10)), fg(SUBTEXT))])
    };
    lines.push(Line::raw(""));
    // a search hit: its whole folder, wrapped (the list folds long paths in the middle)
    if matches!(app.mode, Mode::Search(_))
        && let Some(dir) = e.path.parent()
    {
        let text = format!("{}/", tilde(dir).trim_end_matches('/'));
        let room = width.saturating_sub(10).max(10);
        for (n, part) in wrap_path(&text, room).into_iter().enumerate() {
            let label = if n == 0 { "Folder" } else { "" };
            // the separators shaded, as in the list
            let mut spans = vec![Span::styled(format!("{label:<10}"), fg(OVERLAY0))];
            for piece in part.split_inclusive('/') {
                let (name, slash) = piece.strip_suffix('/').map_or((piece, ""), |n| (n, "/"));
                spans.push(Span::styled(name.to_string(), fg(SUBTEXT)));
                if !slash.is_empty() {
                    spans.push(Span::styled("/", fg(blend(SUBTEXT, BASE, 0.5))));
                }
            }
            lines.push(Line::from(spans));
        }
    }
    if !e.is_dir {
        // small files: just the bytes ("102 bytes", not "102 (102 bytes)")
        let short = human_size(e.size);
        if short == e.size.to_string() {
            lines.push(kv("Size", format!("{} {}", e.size, if e.size == 1 { "byte" } else { "bytes" })));
        } else {
            // the exact count shaded, like the age after the date
            let mut l = kv("Size", short);
            l.spans.push(Span::styled(format!(" ({} bytes)", group_digits(e.size)), fg(OVERLAY0)));
            lines.push(l);
        }
    } else {
        match app.sizes.get(&e.path) {
            crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => {
                match app.sizes.files(&e.path) {
                    // nothing below: no "0 in 0 files"
                    Some(0) => lines.push(kv("Total", "no files below".into())),
                    files => {
                        // "7.0G in 10561 files", the little words shaded
                        let mut spans = vec![Span::styled(format!("{:<10}", "Total"), fg(OVERLAY0)), Span::styled(crate::sizes::label(app.sizes.get(&e.path)), fg(SUBTEXT))];
                        if let Some(n) = files {
                            spans.push(Span::styled(" in ", fg(OVERLAY0)));
                            spans.push(Span::styled(n.to_string(), fg(SUBTEXT)));
                            spans.push(Span::styled(if n == 1 { " file" } else { " files" }, fg(OVERLAY0)));
                        } else {
                            // the part counted so far
                            spans.push(Span::styled(" so far, counting…", fg(OVERLAY0)));
                        }
                        // from the drive's index, not counted yet: how old that is
                        if let Some(t) = app.sizes.index_age(&e.path) {
                            spans.push(Span::styled(format!(" · index {}", dates::ago(t, std::time::SystemTime::now())), fg(OVERLAY0)));
                        }
                        lines.push(Line::from(spans));
                    }
                }
                let _ = b;
            }
            crate::sizes::Size::Scanning => lines.push(kv("Total", "counting…".into())),
            crate::sizes::Size::Unknown => {}
        }
        // on a drive with an index: how far it is
        if let Some((state, saved)) = app.sizes.index_state(&e.path) {
            use crate::sizes::IndexState;
            let ago = saved.map(|t| format!(" · saved {}", dates::ago(t, std::time::SystemTime::now()))).unwrap_or_default();
            lines.push(kv(
                "Index",
                match state {
                    IndexState::Complete => format!("complete{ago}"),
                    IndexState::Filling => "unfinished, filling in the gaps…".into(),
                    IndexState::Unfinished => "unfinished · :index_drive counts it".into(),
                },
            ));
        }
    }
    if let Some(t) = e.modified {
        let ago = dates::ago(t, std::time::SystemTime::now());
        let mut l = kv("Modified", dates::long(t));
        if width > 10 + 19 + ago.width() + 3 {
            l.spans.push(Span::styled(format!(" ({ago})"), fg(OVERLAY0)));
        }
        lines.push(l);
    }
    if e.is_symlink {
        let target = std::fs::read_link(&e.path).map(|t| t.display().to_string()).unwrap_or_default();
        lines.push(kv(if e.broken { "Broken" } else { "Link to" }, target));
    }
    let preview = app.preview.clone().filter(|p| p.path == e.path);
    if let Some(p) = &preview {
        for (k, v) in &p.facts {
            lines.push(kv(k, v.clone()));
        }
    }
    // a folder: what everything below it is made of (collected by the size scanner)
    if e.is_dir
        && let Some(st) = app.sizes.stats(&e.path)
        && st.sizes.iter().any(|&n| n > 0)
    {
        let exts = st.sorted_exts();
        let mut sizes = [0usize; crate::search::SIZE_BUCKETS];
        for (a, b) in sizes.iter_mut().zip(st.sizes) {
            *a = b as usize;
        }
        let fine: Vec<usize> = st.fine.iter().map(|&b| b as usize).collect();
        let view = StatsView { exts: &exts, sizes, fine: Some(&fine), ext_active: None, size_active: None, all_exts: false, more: false, ext_offset: 0 };
        // the room it needs, leaving a few rows for the folder's contents
        let room = (area.height as usize).saturating_sub(lines.len() + 6);
        let (more, clicks) = stats_lines(&view, width, room);
        // a click on an extension or size searches this folder for those files
        let top = lines.len() as u16;
        for (row, span, facet) in clicks {
            let (x, w) = span.map(|(x, w)| (area.x + x, w)).unwrap_or((area.x, area.width));
            app.hits.preview_facets.push((Rect { x, y: area.y + top + row, width: w, height: 1 }, facet));
        }
        lines.extend(more);
    }
    // an archive: what's inside, drawn like a folder's stats
    if let Some(p) = &preview
        && let Some((exts, sizes)) = &p.stats
    {
        let view = StatsView { exts, sizes: *sizes, fine: None, ext_active: None, size_active: None, all_exts: false, more: false, ext_offset: 0 };
        let room = (area.height as usize).saturating_sub(lines.len() + 6);
        lines.extend(stats_lines(&view, width, room).0);
    }
    // a thin rule between the facts and the content
    lines.push(Line::styled("─".repeat(width), fg(SURFACE1)));
    let head = lines.len() as u16;
    f.render_widget(Paragraph::new(lines), area);
    let body = Rect { y: area.y + head, height: area.height.saturating_sub(head), ..area };
    if body.height == 0 {
        return;
    }
    let Some(p) = preview else {
        f.render_widget(Paragraph::new(Line::styled("…", fg(OVERLAY0))), body);
        return;
    };
    match &p.body {
        crate::preview::Body::Text(t) => {
            // the wheel over it scrolls
            let h = body.height as usize;
            let at = app.preview_offset(&e.path).min(t.len().saturating_sub(h));
            app.hits.preview = body;
            app.hits.preview_lines = t.len();
            // a content search hit: its line marked
            let mark = app.grep_line(&e.path).map(|l| p.shown_line(l.saturating_sub(1) as usize));
            let mut shown: Vec<Line> = t.iter().enumerate().skip(at).take(h).map(|(n, l)| if Some(n) == mark { l.clone().style(Style::default().bg(blend(PEACH, BASE, 0.18))) } else { l.clone() }).collect();
            // ... and the searched text, wherever it shows, as in the paths
            let grep = app.search().filter(|_| mark.is_some()).map(|s| s.grep.text().to_string()).filter(|g| !g.is_empty());
            if let Some(re) = grep.and_then(|g| regex::RegexBuilder::new(&regex::escape(&g)).case_insensitive(true).build().ok()) {
                shown = shown.into_iter().map(|l| mark_matches(l, &re)).collect();
            }
            // Markdown: list items and quotes wrap under their text, rules span the width
            if p.line_map.is_some() && app.wrap {
                shown = crate::markdown::hang_wrap(shown, body.width as usize);
            }
            // long lines wrap, like in quick edit (Alt+Z switches both)
            let widths: Vec<usize> = shown.iter().map(|l| l.width()).collect();
            let para = Paragraph::new(shown);
            let para = if app.wrap { para.wrap(ratatui::widgets::Wrap { trim: false }) } else { para };
            f.render_widget(para, body);
            // not wrapping: a faint › where a line goes on past the edge
            if !app.wrap && body.width > 0 {
                for (i, _) in widths.iter().enumerate().filter(|(i, w)| **w > body.width as usize && (*i as u16) < body.height) {
                    if let Some(c) = f.buffer_mut().cell_mut((body.x + body.width - 1, body.y + i as u16)) {
                        c.set_symbol("›").set_fg(OVERLAY0);
                    }
                }
            }
            scrollbar(f, Rect { y: body.y, height: body.height, ..panel }, t.len(), h, at, SURFACE1);
        }
        crate::preview::Body::Image(img) => match app.image_mode {
            // a PDF: the wheel over it turns pages
            _ if p.pages.is_some_and(|n| n > 1) && {
                app.hits.preview = body;
                false
            } => {}
            ImageMode::Direct if p.png.is_some() => app.image_slot = Some((e.path.clone(), body)),
            ImageMode::Protocol if app.images.iter().any(|(q, _)| *q == e.path) => {
                if let Some(proto) = app.image_for(&e.path) {
                    f.render_stateful_widget(ratatui_image::StatefulImage::default(), body, proto);
                }
            }
            _ => {
                f.render_widget(Paragraph::new(Line::styled(format!("[image {}×{}]", img.width(), img.height()), fg(OVERLAY0))), body);
            }
        },
        crate::preview::Body::None => {}
    }
}

/// The parts of `line` that `re` matches in peach, underlined (across span borders).
fn mark_matches(line: Line<'static>, re: &regex::Regex) -> Line<'static> {
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    let found: Vec<(usize, usize)> = re.find_iter(&text).map(|m| (m.start(), m.end())).filter(|(a, b)| a < b).collect();
    if found.is_empty() {
        return line;
    }
    let mut spans = Vec::new();
    let mut at = 0;
    for span in line.spans {
        let end = at + span.content.len();
        // cut the span where matches start and end
        let mut cuts = vec![at, end];
        for &(a, b) in &found {
            cuts.extend([a, b].into_iter().filter(|&c| c > at && c < end));
        }
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            let piece = &span.content[w[0] - at..w[1] - at];
            let hit = found.iter().any(|&(a, b)| w[0] >= a && w[1] <= b);
            let style = if hit { span.style.fg(PEACH).underlined() } else { span.style };
            spans.push(Span::styled(piece.to_string(), style));
        }
        at = end;
    }
    Line { spans, ..line }
}

/// 1234567 → "1 234 567".
pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

// ----- footer, toast, help -----

fn draw_footer(f: &mut Frame, area: Rect, app: &mut App) {
    f.render_widget(Block::default().style(Style::default().bg(MANTLE)), area);
    // the compare view asking about a sync
    if let Mode::Compare(c) = &app.mode
        && let Some(q) = &c.asking
    {
        let line = Line::from(vec![
            Span::styled(format!(" {} {q} ", icons().warn), fg(BASE).bg(PEACH).bold()),
            Span::styled("  y/enter", fg(LAVENDER).bold()),
            Span::styled(" yes   ", fg(OVERLAY0)),
            Span::styled("any other key", fg(LAVENDER).bold()),
            Span::styled(" cancel", fg(OVERLAY0)),
        ]);
        f.render_widget(Paragraph::new(line), area);
        return;
    }
    if let Mode::Confirm { question, request, dont_ask } = &app.mode {
        let color = if matches!(request, crate::ops::Request::Delete { .. }) { RED } else { PEACH };
        let mut spans = vec![Span::styled(format!(" {} {question} ", icons().warn), fg(BASE).bg(color).bold()), Span::styled("  y/enter", fg(LAVENDER).bold()), Span::styled(" yes   ", fg(OVERLAY0))];
        if *dont_ask {
            spans.push(Span::styled("a", fg(LAVENDER).bold()));
            spans.push(Span::styled(" yes, don't ask again for folders   ", fg(OVERLAY0)));
        }
        spans.push(Span::styled("any other key", fg(LAVENDER).bold()));
        spans.push(Span::styled(" cancel", fg(OVERLAY0)));
        let line = Line::from(spans);
        f.render_widget(Paragraph::new(line), area);
        return;
    }
    let mut stop_at: Option<u16> = None;
    let right: Line = if let Some(p) = &app.progress {
        // label, a bar of braille dots, percent, the item now; how to stop it
        let mut spans = vec![Span::styled(format!("⟳ {} ", p.label), fg(YELLOW))];
        if p.total > 0 {
            spans.push(Span::styled(braille_bar(p.done as f64 / p.total as f64, 10), fg(YELLOW)));
            spans.push(Span::styled(format!(" {}%", (p.done * 100 / p.total).min(100)), fg(YELLOW)));
        }
        if !p.current.is_empty() {
            spans.push(Span::styled(format!(" · {}", trunc(&p.current, 24)), fg(OVERLAY0)));
        }
        stop_at = Some(spans.iter().map(|s| s.width() as u16).sum::<u16>() + 2);
        spans.push(Span::raw("  "));
        spans.push(Span::styled("ctrl-c", fg(LAVENDER).bold()));
        spans.push(Span::styled(" stop ", fg(OVERLAY0)));
        Line::from(spans)
    } else if !app.undo.is_empty() {
        // how many steps back there are; just after an operation it lights up, fading
        let key = if app.cfg.vim_keys() { "u" } else { "U" };
        let n = app.undo.len();
        let count = if n > 1 { format!(" ({n})") } else { String::new() };
        let text = format!(" {key} undo{count}: {} ", trunc(&app.undo.last().map(|b| b.label.clone()).unwrap_or_default(), 30));
        Line::from(Span::styled(text, lit_style(app, Lit::Undo, OVERLAY0)))
    } else {
        Line::raw("")
    };
    let sending = if let Mode::History(h) = &app.mode { Some(h.send) } else { None };
    let hints: &[(&str, &str)] = if sending == Some(Some(true)) {
        &[("type", "filter"), (".. ~/ /", "a path"), ("tab", "complete"), ("↑↓", "look"), ("enter", "move there, come back"), ("esc", "cancel")]
    } else if sending == Some(Some(false)) {
        &[("type", "filter"), (".. ~/ /", "a path"), ("tab", "complete"), ("↑↓", "look"), ("enter", "copy there, come back"), ("esc", "cancel")]
    } else if sending.is_some() {
        &[("type", "filter"), ("↑↓", "look"), ("enter", "stay"), ("esc", "back")]
    } else if let Mode::Spaces { .. } = app.mode {
        &[("1-9", "go"), ("m/c 1-9", "move/copy here"), ("↑↓ enter", "pick"), ("→", "other panel"), ("⇧↑↓ J K", "reorder"), ("p", "pin"), ("x", "remove"), ("u", "undo remove"), ("esc", "close")]
    } else if app.reading && matches!(app.mode, Mode::Normal | Mode::Search(_)) {
        // what ↑↓ do depends on what's shown: scroll text, turn pages, seek in a video
        match app.preview.as_ref().and_then(|p| p.pages.map(|_| crate::theme::kind_of(&p.path.to_string_lossy(), false))) {
            Some(crate::theme::Kind::Video) => &[("↑↓ pgup pgdn", "seek"), ("⇧↑↓", "other file"), ("←", "back to the list"), ("enter", "open")],
            Some(_) => &[("↑↓ pgup pgdn", "turn pages"), ("⇧↑↓", "other file"), ("←", "back to the list"), ("enter", "open")],
            None if app.cfg.external_editor() => &[("↑↓ pgup pgdn", "scroll"), ("⇧↑↓", "other file"), ("→ E", "$EDITOR"), ("alt-z", "wrap"), ("←", "back to the list"), ("enter", "open")],
            None => &[("↑↓ pgup pgdn", "scroll"), ("⇧↑↓", "other file"), ("→", "edit"), ("E", "$EDITOR"), ("alt-z", "wrap"), ("←", "back to the list"), ("enter", "open")],
        }
    } else if let Mode::Compare(_) = app.mode {
        match &app.mode {
            Mode::Compare(c) if c.reading => &[("↑↓ pgup pgdn", "scroll"), ("⇧↑↓", "other pair"), ("w", "wrap"), ("← esc", "back to the list")],
            _ => &[("↑↓", "move"), ("→", "differences"), ("space a", "choose"), ("< >", "direction"), ("c", "sync"), ("f", "filter"), ("b", "content / quick"), ("F5", "again"), ("w", "wrap"), ("ctrl-x", "swap"), ("esc", "back")],
        }
    } else if let Mode::Edit(_) = app.mode {
        &[("ctrl-s", "save"), ("esc", "done"), ("⇧↑↓ alt-⇧←→ ctrl-l", "select"), ("ctrl-c/x/v", "copy"), ("ctrl-z/y", "undo/redo"), ("ctrl-f", "find"), ("alt-↑↓", "move line"), ("alt-z", "wrap")]
    } else if let Mode::Search(_) = app.mode {
        &[("type", "search"), ("tab", "names/inside files"), ("ctrl-f", "fuzzy"), ("ctrl-r", "regex"), ("↑↓", "move"), ("enter", "open"), ("spc", "select"), ("esc", "go there"), ("bksp", "back")]
    } else if let Mode::MultiRename(_) = app.mode {
        &[("enter", "rename"), ("tab", "field"), ("pgup pgdn", "scroll"), ("alt-e", "extension"), ("alt-r", "regex"), ("ctrl-e", "$EDITOR"), ("esc", "cancel")]
    } else if let Mode::Command = app.mode {
        if app.cmd.running() {
            &[("ctrl-c", "stop"), ("pgup pgdn", "scroll"), ("alt-z", "wrap"), ("alt-enter", "in the terminal"), ("esc", "back to the list")]
        } else if app.cmd_list_shown() && !app.cmd_matches().is_empty() {
            &[("enter", "run"), ("tab", "complete"), ("↑↓", "choose"), ("!", "shell command"), ("esc", "back to the list")]
        } else if app.cmd_list_shown() {
            &[("enter", "run"), ("↑↓", "history"), ("!", "shell command"), ("esc", "back to the list")]
        } else {
            &[("enter", "run here"), ("alt-enter", "in the terminal"), ("↑↓", "history"), ("pgup pgdn", "scroll"), ("alt-z", "wrap"), ("esc", "back to the list")]
        }
    } else if let Mode::Input { .. } = app.mode {
        &[("enter", "ok"), ("esc", "cancel"), ("tab", "complete"), ("ctrl-u", "clear")]
    } else if let Mode::Conflict { .. } = app.mode {
        &[("k/enter", "keep both"), ("o", "overwrite"), ("s", "skip"), ("esc", "cancel")]
    } else if app.filtering {
        &[("type", "filter"), ("↑↓", "matches"), ("enter →", "open"), ("esc", "clear"), ("bksp", "delete")]
    } else if !app.filter.is_empty() {
        &[("type", "filter"), ("↑↓", "matches"), ("enter", "open"), ("spc", "select"), ("esc", "clear filter")]
    } else if !app.selection.is_empty() && app.selection_dirs().iter().all(|d| *d == app.cwd) {
        // everything selected is here: M and C ask where to
        &[("M", "move to…"), ("C", "copy to…"), ("P", "copy paths"), ("^⇧1-9", "move to space"), ("R", "rename"), ("D", "trash"), ("spc", "select"), ("esc", "clear selection"), ("A", "all"), ("?", "help")]
    } else if !app.selection.is_empty() {
        &[("M", "move here"), ("C", "copy here"), ("P", "copy paths"), ("^⇧1-9", "move to space"), ("D", "trash"), ("esc", "clear selection"), ("?", "help")]
    } else {
        &[("type", "filter"), ("spc", "select"), ("←", "up"), ("→", "enter/read"), ("tab", "spaces"), ("R", "rename"), ("N", "new folder"), ("D", "trash"), ("U", "undo"), ("?", "help")]
    };
    let mut hints: Vec<(String, String)> = hints.iter().map(|(k, d)| (k.to_string(), d.to_string())).collect();
    // keys = "vim": / filters, h and l move, commands without Shift
    if app.cfg.vim_keys() && matches!(app.mode, Mode::Normal) && !app.filtering {
        for (k, _) in hints.iter_mut() {
            *k = match k.as_str() {
                "←" => "h ←".into(),
                "→" => "l →".into(),
                "↑↓" => "jk".into(),
                _ => vim_label(k),
            };
        }
    }
    // two panels: M and C go to the other list, Tab switches, Shift+Tab the spaces
    if app.panel.is_some() && matches!(app.mode, Mode::Normal) && app.filter.is_empty() && !app.reading {
        let to = app.panel_name();
        hints.retain(|(k, _)| k != "M" && k != "C" && k != "tab");
        hints.splice(0..0, [("M".into(), format!("move → {to}")), ("C".into(), format!("copy → {to}")), ("tab".into(), "switch".into()), ("^x".into(), "swap sides".into()), ("⇧tab".into(), "spaces".into()), ("esc".into(), "one panel".into())]);
        if !app.selection.is_empty() {
            // Esc clears the selection first
            hints.retain(|(k, d)| !(k == "esc" && d == "one panel"));
        }
    }
    let room = (area.width as usize).saturating_sub(right.width() + 1);
    let mut spans = vec![Span::raw(" ")];
    let mut used = 1;
    for (k, d) in &hints {
        let (key, desc) = (Span::styled(k.clone(), fg(LAVENDER).bold()), Span::styled(format!(" {d}  "), fg(OVERLAY0)));
        let wid = key.width() + desc.width();
        if used + wid > room {
            break;
        }
        used += wid;
        spans.push(key);
        spans.push(desc);
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
    let w = right.width() as u16;
    app.hits.stop = Rect::default();
    if w > 0 && w < area.width {
        let r = Rect { x: area.x + area.width - w, width: w, ..area };
        if let Some(at) = stop_at {
            // "ctrl-c stop" is clickable
            app.hits.stop = Rect { x: r.x + at, width: w.saturating_sub(at), ..r };
        }
        f.render_widget(Paragraph::new(right).style(Style::default().bg(MANTLE)), r);
    }
}

/// A progress bar of braille dots: two steps per cell, the rest as a faint track.
pub fn braille_bar(share: f64, cells: usize) -> String {
    let steps = (share.clamp(0.0, 1.0) * (cells * 2) as f64).round() as usize;
    (0..cells)
        .map(|i| match steps.saturating_sub(i * 2) {
            0 => '⣀',
            1 => '⡇',
            _ => '⣿',
        })
        .collect()
}

/// A key as the help and the footer show it with keys = "vim": the Shift commands
/// without Shift (`.` for hidden files, `G` is the last row there), / filters.
pub fn vim_label(k: &str) -> String {
    match k {
        "type" => return "/".into(),
        "/  ctrl-f" => return "ctrl-f".into(),
        "← →" => return "h l  ← →".into(),
        "↑↓ PgUp PgDn" => return "j k  ↑↓ PgUp PgDn".into(),
        "Home End" => return "gg G  Home End".into(),
        "shift-↑↓" => return "J K  shift-↑↓".into(),
        "shift-1…9" => return "1…9  shift-1…9".into(),
        "alt-← →" => return "H L  alt-h l".into(),
        "alt-↓" => return "alt-j  alt-↓".into(),
        _ => {}
    }
    let parts: Vec<String> = k
        .split("  ")
        .map(|part| {
            part.split(' ')
                .filter_map(|t| match t {
                    "G" => None,
                    "H" => Some(".".to_string()),
                    "J" | "K" => Some(t.to_string()),
                    t if t.len() == 1 && t.as_bytes()[0].is_ascii_uppercase() => Some(t.to_ascii_lowercase()),
                    t => Some(t.to_string()),
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|p| !p.is_empty())
        .collect();
    parts.join("  ")
}

/// Text with a block cursor.
fn input_line(inp: &crate::input::TextInput, width: usize) -> Line<'static> {
    let text: Vec<char> = inp.chars.clone();
    // scroll so the cursor stays visible
    let start = inp.cursor.saturating_sub(width.saturating_sub(2));
    let mut spans = Vec::new();
    let before: String = text[start..inp.cursor].iter().collect();
    spans.push(Span::styled(before, fg(TEXT)));
    let at = text.get(inp.cursor).map(|c| c.to_string()).unwrap_or_else(|| " ".into());
    spans.push(Span::styled(at, Style::default().fg(BASE).bg(LAVENDER)));
    let after: String = text.get(inp.cursor + 1..).map(|r| r.iter().collect()).unwrap_or_default();
    spans.push(Span::styled(after, fg(TEXT)));
    Line::from(spans)
}

fn draw_input(f: &mut Frame, area: Rect, app: &App) {
    let Mode::Input { kind, input, target } = &app.mode else { return };
    let title = match kind {
        InputKind::NewFolder => "New folder (a/b makes nested folders)".to_string(),
        InputKind::NewFile => "New file".to_string(),
        InputKind::Rename => format!("Rename {}", target.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        InputKind::GoTo => "Go to (tab completes)".to_string(),
        InputKind::Duplicate => format!("Duplicate {} as", target.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
    };
    let w = area.width.saturating_sub(4).min(80);
    // rename: over the focused row; others: near the top of the list
    let row_y = if *kind == InputKind::Rename && app.parked_search.is_none() && app.cursor >= app.hits.list_offset {
        app.hits.list.y + (app.cursor - app.hits.list_offset) as u16
    } else {
        area.y + 2
    };
    let y = row_y.saturating_sub(1).max(area.y).min(area.y + area.height.saturating_sub(3));
    let r = Rect { x: area.x + (area.width - w) / 2, y, width: w, height: 3 };
    f.render_widget(Clear, r);
    let block = panel_block(LAVENDER).style(Style::default().bg(MANTLE)).title(Span::styled(format!(" {title} "), fg(BLUE).bold()));
    let inner = block.inner(r);
    f.render_widget(block, r);
    f.render_widget(Paragraph::new(input_line(input, inner.width as usize)), Rect { x: inner.x + 1, width: inner.width.saturating_sub(2), ..inner });
}

/// The colors of the rename dialog: the same in the inputs, the legend and the preview.
fn seg_color(seg: crate::rename::Seg) -> Color {
    use crate::rename::Seg;
    match seg {
        Seg::Kept => TEXT,
        Seg::Name => GREEN,
        Seg::Number => SAPPHIRE,
        Seg::Literal => YELLOW,
        Seg::Group => MAUVE,
        Seg::Ext => blend(TEXT, BASE, 0.8),
        Seg::Time => PEACH,
        Seg::Place => TEAL,
    }
}

/// Matched text in the old names (and the Match input).
const MATCH_COLOR: Color = PEACH;

/// An input with a color per character, the cursor shown when `cursor` is set.
fn colored_input(chars: &[char], styles: &[Style], cursor: Option<usize>, width: usize) -> Line<'static> {
    let at = cursor.unwrap_or(0);
    let start = at.saturating_sub(width.saturating_sub(2));
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (i, c) in chars.iter().enumerate().skip(start) {
        let style = if Some(i) == cursor { Style::default().fg(BASE).bg(LAVENDER) } else { styles.get(i).copied().unwrap_or(fg(TEXT)) };
        spans.push(Span::styled(c.to_string(), style));
    }
    if cursor.is_some_and(|c| c >= chars.len()) {
        spans.push(Span::styled(" ", Style::default().fg(BASE).bg(LAVENDER)));
    }
    Line::from(spans)
}

/// Pieces of text in `width` columns, cut with "…".
fn fit_parts(parts: Vec<(String, Style)>, width: usize) -> Vec<Span<'static>> {
    let total: usize = parts.iter().map(|p| p.0.width()).sum();
    let mut out = Vec::new();
    if total <= width {
        return parts.into_iter().map(|(t, st)| Span::styled(t, st)).collect();
    }
    let mut room = width.saturating_sub(1);
    for (t, st) in parts {
        if room == 0 {
            break;
        }
        let mut piece = String::new();
        for c in t.chars() {
            let w = c.to_string().width();
            if w > room {
                room = 0;
                break;
            }
            room -= w;
            piece.push(c);
        }
        out.push(Span::styled(piece, st));
    }
    out.push(Span::styled("…", fg(OVERLAY0)));
    out
}

fn draw_multi_rename(f: &mut Frame, area: Rect, app: &mut App) {
    let Mode::MultiRename(d) = &mut app.mode else { return };
    use crate::rename::Seg;
    let w = area.width.saturating_sub(4).min(130);
    let max_h = (area.height.saturating_sub(2) as u32 * 4 / 5) as u16;
    let h = (d.items.len() as u16 + 4).clamp(24, max_h.max(24)).min(area.height.saturating_sub(2));
    let r = centered(area, w, h);
    f.render_widget(Clear, r);
    let block = panel_block(LAVENDER).style(Style::default().bg(BASE)).title(Span::styled(format!(" Rename {} items ", d.items.len()), fg(BLUE).bold()));
    let inner = block.inner(r);
    f.render_widget(block, r);
    let form_w = (inner.width * 2 / 5).clamp(40, 52).min(inner.width);
    let cols = Layout::horizontal([Constraint::Length(form_w), Constraint::Length(1), Constraint::Min(10)]).split(inner);

    // left: fields, the color legend, switches, keys
    let left = Rect { x: cols[0].x + 1, width: cols[0].width.saturating_sub(2), ..cols[0] };
    let fw = left.width as usize;
    let mut lines = Vec::new();
    // codes ($&, $n, …) on a faint background of their color, so they stand out as codes
    let to_styles = |text: &[char], regex: bool| -> Vec<Style> {
        let s: String = text.iter().collect();
        let mut styles = vec![fg(seg_color(Seg::Literal)); text.len()];
        for (rg, seg) in crate::rename::tokens(&s, regex) {
            for st in &mut styles[rg] {
                *st = fg(seg_color(seg)).bg(blend(seg_color(seg), BASE, 0.18));
            }
        }
        styles
    };
    // the date format: its codes like the pattern's
    let date_styles = |text: &[char]| -> Vec<Style> {
        let s: String = text.iter().collect();
        let mut styles = vec![fg(SUBTEXT); text.len()];
        let mut i = 0;
        let cs: Vec<char> = s.chars().collect();
        while i < cs.len() {
            let rest: String = cs[i..].iter().collect();
            let n = if rest.starts_with("YYYY") {
                4
            } else if ["YY", "MM", "DD", "hh", "mm", "ss"].iter().any(|c| rest.starts_with(c)) {
                2
            } else {
                1
            };
            if n > 1 {
                for st in &mut styles[i..i + n] {
                    *st = fg(seg_color(Seg::Time)).bg(blend(seg_color(Seg::Time), BASE, 0.18));
                }
            }
            i += n;
        }
        styles
    };
    // the place format: its words like codes
    let place_styles = |text: &[char]| -> Vec<Style> {
        let s: String = text.iter().collect();
        let mut styles = vec![fg(SUBTEXT); text.len()];
        let cs: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < cs.len() {
            let rest: String = cs[i..].iter().collect();
            match crate::places::WORDS.into_iter().find(|w| rest.starts_with(w)) {
                Some(w) => {
                    for st in &mut styles[i..i + w.len()] {
                        *st = fg(seg_color(Seg::Place)).bg(blend(seg_color(Seg::Place), BASE, 0.18));
                    }
                    i += w.len();
                }
                None => i += 1,
            }
        }
        styles
    };
    let field = |i: usize| -> (&str, &crate::input::TextInput, &str, Vec<Style>) {
        match i {
            0 => ("Match (optional)", &d.find, "the whole name", vec![fg(MATCH_COLOR); d.find.chars.len()]),
            1 => ("Rename to", &d.to, "$& keeps the name", to_styles(&d.to.chars, d.regex)),
            3 => ("Date  YYYY MM DD hh mm ss", &d.date, crate::taken::DEFAULT_FORMAT, date_styles(&d.date.chars)),
            4 => ("Place  city region country code", &d.place, "city", place_styles(&d.place.chars)),
            _ => ("Start numbers at", &d.start, "1", vec![fg(seg_color(Seg::Number)); d.start.chars.len()]),
        }
    };
    // clickable rows: the fields (0-3), keep extension (10), regex (11)
    let mut clickable: Vec<(Rect, usize)> = Vec::new();
    let row = |n: usize| Rect { x: left.x, y: left.y + n as u16, width: left.width, height: 1 };
    for i in d.fields() {
        let (label, inp, ph, colors) = field(i);
        clickable.push((Rect { height: 2, ..row(lines.len()) }, i));
        let focused = d.field == i;
        let color = if focused { LAVENDER } else { OVERLAY0 };
        lines.push(Line::styled(label.to_string(), fg(color)));
        let mut spans = vec![Span::styled("▏", fg(color))];
        if inp.chars.is_empty() && !focused {
            spans.push(Span::styled(ph.to_string(), fg(SURFACE1).italic()));
        } else {
            spans.extend(colored_input(&inp.chars, &colors, focused.then_some(inp.cursor), fw.saturating_sub(2)).spans);
        }
        lines.push(Line::from(spans));
        lines.push(Line::raw(""));
    }
    // the legend: code first, then what it means
    let legend = |code: &str, color: Color, text: &str, dim: bool| {
        let k = if dim { 0.45 } else { 1.0 };
        let c = blend(color, BASE, k);
        // each code on the same faint background as in the input
        let mut spans = vec![Span::raw(" ")];
        for (i, part) in code.split(' ').enumerate() {
            if i > 0 {
                spans.push(Span::raw(" "));
            }
            spans.push(Span::styled(part.to_string(), fg(c).bold().bg(blend(color, BASE, 0.18 * k))));
        }
        let used: usize = spans.iter().map(|s| s.width()).sum();
        spans.push(Span::raw(" ".repeat(9usize.saturating_sub(used))));
        spans.push(Span::styled(text.to_string(), fg(blend(SUBTEXT, BASE, k))));
        Line::from(spans)
    };
    lines.push(legend("$&", seg_color(Seg::Name), "the current name", false));
    lines.push(legend("$T", seg_color(Seg::Time), "when taken (alt-t)", false));
    lines.push(legend("$P", seg_color(Seg::Place), "where taken (alt-p)", false));
    lines.push(legend("$n $nnn", seg_color(Seg::Number), "number counting up, padded", false));
    lines.push(legend("$N $NNN", seg_color(Seg::Number), "number counting down", false));
    lines.push(legend("$1 $2", seg_color(Seg::Group), "regex groups", !d.regex));
    lines.push(Line::raw(""));
    let check = |on: bool| if on { "[x]" } else { "[ ]" };
    clickable.push((row(lines.len()), 10));
    lines.push(Line::from(vec![Span::styled(format!("{} ", check(d.keep_ext)), fg(LAVENDER)), Span::styled("keep extension  ", fg(SUBTEXT)), Span::styled("alt-e", fg(OVERLAY0))]));
    clickable.push((row(lines.len()), 11));
    lines.push(Line::from(vec![Span::styled(format!("{} ", check(d.regex)), fg(LAVENDER)), Span::styled("regex  ", fg(SUBTEXT)), Span::styled("alt-r", fg(OVERLAY0))]));
    lines.push(Line::raw(""));
    let key = |k: &str, t: &str| vec![Span::styled(k.to_string(), fg(LAVENDER).bold()), Span::styled(format!(" {t}  "), fg(OVERLAY0))];
    let mut keys = key("enter", "rename");
    keys.extend(key("tab", "next field"));
    keys.extend(key("esc", "cancel"));
    lines.push(Line::from(keys));
    lines.push(Line::from(key("ctrl-e", "edit all names as text in $EDITOR")));
    f.render_widget(Paragraph::new(lines), left);
    f.render_widget(Paragraph::new(vec![Line::styled("│", fg(SURFACE1)); cols[1].height as usize]), cols[1]);

    // right: every item, old name (muted, matches marked) beside the new one; scrolls
    let right = Rect { x: cols[2].x + 1, width: cols[2].width.saturating_sub(2), ..cols[2] };
    let half = (right.width as usize).saturating_sub(3) / 2;
    let preview = d.preview_parts();
    let rows = (right.height as usize).saturating_sub(1);
    d.scroll = d.scroll.min(preview.len().saturating_sub(rows));
    let reading = d.reading_dates();
    let mut out = vec![Line::from(vec![
        Span::styled(format!("{:<half$}   ", "Old"), fg(OVERLAY0)),
        Span::styled("New", fg(OVERLAY0)),
        Span::styled(if reading { "  reading dates…" } else { "" }, fg(PEACH).italic()),
    ])];
    for (p, applied, problem) in preview.iter().skip(d.scroll).take(rows) {
        let old = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let new = applied.name();
        let same = problem.is_none() && new == old;
        // the old name: muted, matched parts in the match color
        let mut old_parts: Vec<(String, Style)> = Vec::new();
        for (i, c) in old.char_indices() {
            let hit = applied.matched.iter().any(|m| m.contains(&i));
            let st = if hit && !same { fg(blend(MATCH_COLOR, BASE, 0.7)) } else { fg(OVERLAY0) };
            match old_parts.last_mut() {
                Some((t, s)) if *s == st => t.push(c),
                _ => old_parts.push((c.to_string(), st)),
            }
        }
        let mut spans = fit_parts(old_parts, half);
        let used: usize = spans.iter().map(|s| s.width()).sum();
        spans.push(Span::raw(" ".repeat(half.saturating_sub(used))));
        spans.push(Span::styled(" → ", fg(SURFACE1)));
        let new_parts: Vec<(String, Style)> = match problem {
            Some(pr) => vec![(if new.is_empty() { old.clone() } else { new.clone() }, fg(RED)), (format!("  {pr}"), fg(RED).italic())],
            None if same => vec![(new.clone(), fg(OVERLAY0))],
            None => {
                // a date that's only the file's modification date: shaded, and said
                let mut v: Vec<(String, Style)> = applied
                    .parts
                    .iter()
                    .map(|(t, seg)| (t.clone(), if *seg == Seg::Time && applied.file_date { fg(blend(seg_color(*seg), BASE, 0.5)) } else { fg(seg_color(*seg)) }))
                    .collect();
                if applied.file_date {
                    v.push(("  file date".to_string(), fg(OVERLAY0).italic()));
                }
                if applied.no_place {
                    v.push(("  no place".to_string(), fg(OVERLAY0).italic()));
                }
                v
            }
        };
        spans.extend(fit_parts(new_parts, (right.width as usize).saturating_sub(half + 3)));
        out.push(Line::from(spans));
    }
    f.render_widget(Paragraph::new(out), right);
    let body = Rect { y: right.y + 1, height: right.height.saturating_sub(1), ..right };
    scrollbar(f, Rect { y: body.y, height: body.height, ..r }, preview.len(), rows, d.scroll, LAVENDER);
    app.hits.rename_preview = body;
    app.hits.rename_fields = clickable;
}

fn draw_conflict(f: &mut Frame, area: Rect, app: &App) {
    let Mode::Conflict { request, clashes } = &app.mode else { return };
    let verb = if matches!(request, crate::ops::Request::Move { .. }) { "Move" } else { "Copy" };
    let mut lines = vec![
        Line::styled(format!(" {} name{} already exist{} here:", clashes.len(), if clashes.len() == 1 { "" } else { "s" }, if clashes.len() == 1 { "s" } else { "" }), fg(TEXT)),
        Line::raw(""),
    ];
    for c in clashes.iter().take(8) {
        lines.push(Line::styled(format!("   {}", c.file_name().unwrap_or_default().to_string_lossy()), fg(PEACH)));
    }
    if clashes.len() > 8 {
        lines.push(Line::styled(format!("   … and {} more", clashes.len() - 8), fg(OVERLAY0)));
    }
    lines.push(Line::raw(""));
    for (k, d) in [("k enter", "keep both: \"name (2).ext\""), ("o", "overwrite: the old ones go to the trash"), ("s", "skip these"), ("esc", "cancel")] {
        lines.push(Line::from(vec![Span::styled(format!("   {k:<9}"), fg(LAVENDER).bold()), Span::styled(d.to_string(), fg(SUBTEXT))]));
    }
    let w = lines.iter().map(|l| l.width()).max().unwrap_or(40) as u16 + 4;
    let r = centered(area, w.max(40), lines.len() as u16 + 2);
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines).block(panel_block(PEACH).style(Style::default().bg(BASE)).title(Span::styled(format!(" {verb}: names taken "), fg(PEACH).bold()))),
        r,
    );
}

/// Quit asked while something runs: what runs, and the three ways on.
fn draw_quit_busy(f: &mut Frame, area: Rect, app: &App) {
    let mut lines = vec![Line::raw("")];
    if let Some(p) = &app.progress {
        let mut spans = vec![Span::styled(format!(" ⟳ {}", p.label), fg(YELLOW).bold())];
        if p.total > 0 {
            spans.push(Span::styled(format!("  {} {}%", braille_bar(p.done as f64 / p.total as f64, 10), (p.done * 100 / p.total).min(100)), fg(YELLOW)));
        }
        lines.push(Line::from(spans));
        if !p.current.is_empty() {
            lines.push(Line::styled(format!("   now: {}", trunc(&p.current, 50)), fg(OVERLAY0)));
        }
    }
    if app.pending > 1 {
        lines.push(Line::styled(format!("   and {} more waiting", app.pending - 1), fg(OVERLAY0)));
    }
    lines.push(Line::raw(""));
    for (k, d) in [
        ("w enter", "wait until it's done, then quit"),
        ("s q", "stop it and quit: what's copied stays, a half-copied file is removed"),
        ("esc", "keep working"),
    ] {
        lines.push(Line::from(vec![Span::styled(format!("   {k:<9}"), fg(LAVENDER).bold()), Span::styled(d.to_string(), fg(SUBTEXT))]));
    }
    let w = lines.iter().map(|l| l.width()).max().unwrap_or(40) as u16 + 4;
    let r = centered(area, w.max(44), lines.len() as u16 + 2);
    f.render_widget(Clear, r);
    f.render_widget(Paragraph::new(lines).block(panel_block(PEACH).style(Style::default().bg(BASE)).title(Span::styled(" Quit while working? ", fg(PEACH).bold()))), r);
}

fn draw_toast(f: &mut Frame, area: Rect, app: &App) {
    let Some((msg, err, _)) = &app.message else { return };
    let (icon, color) = if *err { ("✗", RED) } else { ("✓", GREEN) };
    // long messages wrap (up to 6 lines) instead of being cut off
    let max_w = area.width.saturating_sub(4).min(80) as usize;
    let text_w = max_w.saturating_sub(6).max(10);
    let lines = wrap_words(msg, text_w);
    let lines: Vec<String> = if lines.len() > 6 {
        let mut v = lines[..6].to_vec();
        v[5] = trunc(&format!("{}…", v[5]), text_w);
        v
    } else {
        lines
    };
    let w = (lines.iter().map(|l| l.width()).max().unwrap_or(0) + 6) as u16;
    let h = lines.len() as u16 + 2;
    if area.height < h + 1 || w > area.width {
        return;
    }
    let r = Rect { x: area.x + area.width - w - 1, y: area.y + area.height - h - 1, width: w, height: h };
    f.render_widget(Clear, r);
    let body: Vec<Line> = lines
        .into_iter()
        .enumerate()
        .map(|(i, l)| Line::from(vec![Span::styled(if i == 0 { format!(" {icon} ") } else { "   ".into() }, fg(color).bold()), Span::styled(l, fg(TEXT))]))
        .collect();
    f.render_widget(Paragraph::new(body).block(panel_block(color).style(Style::default().bg(MANTLE))), r);
}

/// Break `s` into lines of at most `width` columns, at spaces where possible (long
/// words, like paths, are cut).
pub fn wrap_words(s: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in s.split(' ') {
        let mut word = word.to_string();
        loop {
            let need = if line.is_empty() { word.width() } else { line.width() + 1 + word.width() };
            if need <= width {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(&word);
                break;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
                continue;
            }
            // a word longer than a line: cut it
            let mut head = String::new();
            let mut rest = word.chars();
            for c in rest.by_ref() {
                if head.width() + c.width().unwrap_or(0) > width {
                    word = std::iter::once(c).chain(rest).collect();
                    break;
                }
                head.push(c);
            }
            out.push(head);
        }
    }
    if !line.is_empty() || out.is_empty() {
        out.push(line);
    }
    out
}

/// A label in its color, or lit up when its state just changed: orange, fading back
/// (the one way the app shows "this changed", see [`Lit`]).
pub fn lit_color(app: &App, l: Lit, base: Color) -> Color {
    app.lit(l).map_or(base, |k| blend(PEACH, base, k))
}

/// [`lit_color`] as a style: bold while lit.
pub fn lit_style(app: &App, l: Lit, base: Color) -> Style {
    let s = fg(lit_color(app, l, base));
    if app.lit(l).is_some() { s.bold() } else { s }
}

pub const HELP: &[(&str, &str)] = &[
    ("", "Moving"),
    ("type", "Quick filter (* joins parts, ^ anchors)"),
    ("↑↓ PgUp PgDn", "Move (with a filter: between matches)"),
    ("Home End", "First / last"),
    ("enter", "Open folder or archive / file with its app"),
    ("backspace", "Parent folder (with a filter: filter first)"),
    ("← →", "Parent / into folder or archive, read a file"),
    ("~", "Home folder"),
    ("alt-← →", "Back / forward through the folders visited"),
    ("alt-↓", "The folders visited: pick one, or type a path"),
    ("/  ctrl-f", "Search below this folder (ctrl-f: text/fuzzy)"),
    ("G  ctrl-l", "Go to a path (tab completes)"),
    (":", "Command line (:sort size), :!cmd in the shell"),
    ("esc", "Clear filter, selection, then one panel"),
    ("?", "These keys"),
    ("keys = …", "Config: \"vim\" (default) or \"commander\""),
    ("", "Selection (kept across folders)"),
    ("space ins", "Toggle select and move down"),
    ("shift-↑↓", "Extend selection"),
    ("A", "Select all matches (again: none)"),
    ("", "Files (selection, else the focused item)"),
    ("M  F6", "Move the selection here (two panels: across)"),
    ("C  F5", "Copy the selection here (same folder: a copy)"),
    ("M  C", "… nothing to bring: pick or type a path (..)"),
    ("R  F2", "Rename (several: the rename dialog)"),
    ("N  F7", "New folder (a/b/c makes nested folders)"),
    ("T", "New file"),
    ("D  del  F8", "Move to the trash"),
    ("shift-del", "Delete for good (asks)"),
    ("U  ctrl-z", "Undo (also after a restart)"),
    ("Y  ctrl-y", "Redo"),
    ("E", "Edit in $EDITOR"),
    ("O", "Open with default app"),
    ("P", "Copy the paths to the clipboard"),
    ("ctrl-c", "Copy the files to the clipboard (any app)"),
    ("ctrl-v", "Paste files from the clipboard here"),
    ("ctrl-g", "Drag the files into other apps (ripdrag)"),
    ("ctrl-c", "… while copying: cancel"),
    (":duplicate", "A copy beside it, under a new name"),
    (":zip", "Each folder into a zip beside it (checked)"),
    (":compare", "Two panels: compare their folders (f, b, F5, esc)"),
    ("", "Two panels"),
    ("ctrl-← →", "On a folder: the other list, on that side"),
    ("ctrl-← →", "On a file: send it to the list on that side"),
    ("tab", "Switch lists (the other one becomes active)"),
    ("ctrl-x", "Swap sides (the active list stays active)"),
    ("shift-tab", "The spaces picker"),
    ("esc", "Back to one panel"),
    ("", "Spaces (folders you work in, 1–9) and drives"),
    ("tab  1…9", "Go to space 1…9 (where you were in it)"),
    ("tab  m/c 1…9", "Move / copy the selection into space 1…9"),
    ("tab  →", "Open the space or drive as the other list"),
    ("tab  p  x  u", "Pin / remove the space / undo"),
    ("tab  ⇧↑↓ J K", "Move the space up / down"),
    ("tab  e", "Eject the drive under the cursor"),
    ("shift-1…9", "Go to space 1…9 (again: its root)"),
    ("ctrl/alt-shift-1…9", "Send the selection into space 1…9"),
    ("W", "This folder a space; on one: pin / unpin"),
    (":index_drive", "Count this drive in full, keep an index"),
    ("", "View"),
    ("S  I", "Sort by name / date / size / type, invert"),
    ("~1.2G", "Folder size from earlier, being recounted"),
    ("H", "Show / hide hidden files"),
    ("alt-z", "Wrap long lines in the preview"),
    ("ctrl-r", "Reload"),
    ("Q  ctrl-q  F10", "Quit"),
    ("", "Reading a file (→ on a file)"),
    ("↑↓ PgUp PgDn", "Scroll"),
    ("⇧↑↓", "Previous / next file, still reading"),
    ("→", "Quick edit (ctrl-s saves, esc done)"),
    ("← esc", "Back to the list"),
    ("", "Mouse"),
    ("click", "Focus (double: open); narrow list: switch"),
    ("ctrl-click", "Toggle selection (also right click)"),
    ("shift-click", "Select range"),
];

fn draw_help(f: &mut Frame, area: Rect, vim: bool, bound: &[(String, &'static str)]) {
    // the config's bindings at the end, so they show
    let extra: Vec<(String, String)> = if bound.is_empty() {
        Vec::new()
    } else {
        std::iter::once((String::new(), "Your bindings (config)".to_string()))
            .chain(bound.iter().map(|(k, name)| {
                let what = crate::keymap::ACTIONS.iter().find(|a| a.name == *name).map_or("", |a| a.what);
                (k.clone(), format!("{what} ({name})"))
            }))
            .collect()
    };
    // the built-in rows relabelled for the vim keys (by a flag: comparing the strings'
    // addresses failed, a const's literals may exist twice); the config's bindings as written
    let rows: Vec<(String, &str)> = HELP
        .iter()
        .map(|&(k, d)| (if vim && !k.is_empty() { vim_label(k) } else { k.to_string() }, d))
        .chain(extra.iter().map(|(k, d)| (k.clone(), d.as_str())))
        .collect();
    let rows: Vec<(&str, &str)> = rows.iter().map(|(k, d)| (k.as_str(), *d)).collect();
    let rows = rows.as_slice();
    // the key column as wide as its longest key (per column)
    let key_w = |rows: &[(&str, &str)]| rows.iter().map(|(k, _)| k.width()).max().unwrap_or(0) + 2;
    let line = |k: &str, d: &str, kw: usize| -> Line<'static> {
        if k.is_empty() {
            Line::styled(format!(" {d}"), fg(BLUE).bold())
        } else {
            let pad = " ".repeat(kw.saturating_sub(k.width()));
            Line::from(vec![Span::styled(format!("   {k}{pad}"), fg(LAVENDER).bold()), Span::styled(d.to_string(), fg(SUBTEXT))])
        }
    };
    let width_of = |k: &str, d: &str, kw: usize| if k.is_empty() { d.width() + 1 } else { 3 + kw + d.width() };
    // as many columns as the height needs, split where a section starts
    let total = rows.len();
    let room = (area.height as usize).saturating_sub(2).max(1);
    let n = total.div_ceil(room).max(1);
    let starts: Vec<usize> = rows.iter().enumerate().filter(|(_, (k, _))| k.is_empty()).map(|(i, _)| i).collect();
    let mut cuts = vec![0];
    for c in 1..n {
        let want = total * c / n;
        let last = *cuts.last().unwrap_or(&0);
        // the section start nearest the even split, else the split itself
        let at = starts.iter().copied().filter(|&i| i > last).min_by_key(|&i| (i as isize - want as isize).abs()).unwrap_or(want);
        // a section start too far off would leave a column too tall
        let at = if at.abs_diff(want) * 4 > total / n { want.max(last + 1) } else { at };
        cuts.push(at.min(total));
    }
    cuts.push(total);
    let cols: Vec<&[(&str, &str)]> = cuts.windows(2).map(|w| &rows[w[0]..w[1].max(w[0])]).filter(|c| !c.is_empty()).collect();
    let kws: Vec<usize> = cols.iter().map(|c| key_w(c)).collect();
    let ws: Vec<usize> = cols.iter().zip(&kws).map(|(c, &kw)| c.iter().map(|(k, d)| width_of(k, d, kw)).max().unwrap_or(0) + 2).collect();
    let h = cols.iter().map(|c| c.len()).max().unwrap_or(0) as u16 + 2;
    let r = centered(area, (ws.iter().sum::<usize>() + 2) as u16, h);
    f.render_widget(Clear, r);
    let block = panel_block(LAVENDER)
        .style(Style::default().bg(BASE))
        .title(Line::from(vec![Span::styled(" Keys ", fg(BLUE).bold()), Span::styled(format!("· lazyfile {} ", crate::VERSION), fg(OVERLAY0))]))
        .title_bottom(segs(&[("any key to close".into(), OVERLAY0)], LAVENDER));
    let inner = block.inner(r);
    f.render_widget(block, r);
    let mut x = inner.x;
    for ((c, &kw), &w) in cols.iter().zip(&kws).zip(&ws) {
        if x >= inner.x + inner.width {
            break;
        }
        let lines: Vec<Line> = c.iter().map(|(k, d)| line(k, d, kw)).collect();
        let width = (w as u16).min(inner.x + inner.width - x);
        f.render_widget(Paragraph::new(lines), Rect { x, width, ..inner });
        x += w as u16;
    }
}

#[cfg(test)]
mod telling_tests {
    use super::*;

    #[test]
    fn two_folders_told_apart() {
        let t = |a: &str, b: &str| telling_apart(Path::new(a), Path::new(b));
        assert_eq!(t("/x/bin/Debug/net10.0", "/x/bin/Debug/net10.0-keep"), (("…/Debug/".into(), "net10.0".into()), ("…/Debug/".into(), "net10.0-keep".into())));
        // the same name: back until they differ
        assert_eq!(t("/a/photos", "/b/photos"), (("/".into(), "a/photos".into()), ("/".into(), "b/photos".into())));
        assert_eq!(t("/m/one/pics/2024", "/m/two/pics/2024"), (("/m/".into(), "one/pics/2024".into()), ("/m/".into(), "two/pics/2024".into())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_shaded_also_in_cut_names() {
        assert_eq!(ext_in("photo-001.jpg", "photo-001.jpg"), Some(9));
        assert_eq!(ext_in("photo-001.jpg", "ph…01.jpg"), Some(5));
        assert_eq!(ext_in("Makefile", "Makefile"), None);
        let spans = name_spans("a-rather-long-name.txt", false, 12, fg(SUBTEXT), BASE);
        let last = spans.last().unwrap();
        assert_eq!(last.content, ".txt");
        assert_eq!(last.style.fg, Some(blend(SUBTEXT, BASE, 0.8)));
        assert_eq!(spans.iter().map(|s| s.content.as_ref()).collect::<String>().chars().count(), 12);
        // folders: no extension
        assert_eq!(name_spans("v1.2/", true, 20, fg(SUBTEXT), BASE).len(), 1);
    }

    #[test]
    fn the_cut_fades_in() {
        let out = shade_cut(vec![Span::styled("photo-0…01.jpg", fg(TEXT))], BASE);
        let col = |i: usize| out.iter().flat_map(|s| s.content.chars().map(move |_| s.style.fg)).nth(i).flatten();
        assert_eq!(out.iter().map(|s| s.content.as_ref()).collect::<String>(), "photo-0…01.jpg", "the text unchanged");
        assert_eq!(col(3), Some(TEXT), "four before: as it was");
        assert_eq!(col(4), Some(blend(TEXT, BASE, 0.8)));
        assert_eq!(col(5), Some(blend(TEXT, BASE, 0.55)));
        assert_eq!(col(6), Some(blend(TEXT, BASE, 0.3)), "nearest the cut: faintest");
        assert_eq!(col(7), Some(TEXT), "the … itself as it was");
        let plain = vec![Span::raw("no cut")];
        assert_eq!(shade_cut(plain.clone(), BASE), plain);
    }

    #[test]
    fn size_bars_in_eighths() {
        assert_eq!(size_bar(100, 100, 8), "████████");
        assert_eq!(size_bar(50, 100, 8), "████    ");
        assert_eq!(size_bar(1, 64, 8), "▏       ", "an eighth of a column");
        assert_eq!(size_bar(50, 100, 5), "██▌  ");
        assert_eq!(size_bar(0, 100, 8), "        ");
        assert_eq!(size_bar(5, 0, 8), "        ");
    }

    fn folded(path: &str, max: usize) -> String {
        let chars: Vec<char> = path.chars().collect();
        super::fold_path(path, max).into_iter().map(|a| a.map_or('…', |i| chars[i])).collect()
    }

    #[test]
    fn four_size_steps_share_a_row_of_braille() {
        // all four full: every dot of every column
        assert_eq!(super::fine_bar(&[4, 4, 4, 4], 4, 2), "⣿⣿");
        // only the second step, half as many: one column, its second dot row
        assert_eq!(super::fine_bar(&[0, 2, 0, 0], 4, 2), "⠒");
        // the bottom row: the dots 7 and 8
        assert_eq!(super::fine_bar(&[0, 0, 0, 2], 4, 2), "⣀");
        // a step of three halves: a full column and a left half
        assert_eq!(super::fine_bar(&[3, 0, 0, 0], 4, 2), "⠉⠁");
        assert_eq!(super::fine_bar(&[0, 0, 0, 0], 4, 2), "");
    }

    #[test]
    fn every_key_shows_in_the_help_whatever_the_height() {
        for (w, h) in [(220u16, 30u16), (150, 45), (100, 90)] {
            for vim in [false, true] {
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
                t.draw(|f| draw_help(f, f.area(), vim, &[])).unwrap();
                let buf = t.backend().buffer();
                let text: String = (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect();
                for (k, d) in HELP {
                    assert!(text.contains(d), "{w}x{h} vim {vim}: {k} {d} missing\n{text}");
                }
                assert!(text.contains("ctrl-x") && text.contains("Swap sides"));
                // the vim keys without Shift, every row
                assert_eq!(text.contains("m  F6"), vim, "{text}");
                assert_eq!(text.contains("M  F6"), !vim, "{text}");
            }
        }
    }

    #[test]
    fn folders_wrap_after_a_slash() {
        assert_eq!(super::wrap_path("~/project/build/output/", 12), ["~/project/", "build/", "output/"]);
        assert_eq!(super::wrap_path("a/averyveryverylongname/", 8), ["a/", "averyver", "yverylon", "gname/"]);
    }

    #[test]
    fn folding_never_fails_whatever_the_width() {
        // a long name that doesn't fill the row: it took the start's share and panicked
        let name = "MS-Evaluation_Software_Development_Kit_Licence_Terms_Final.pdf";
        let paths = [
            format!(".local/share/some-package/pkg/usr/share/doc/licenses/{name}"),
            format!("a/{name}"),
            name.to_string(),
            "a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p/q/r/s/t/u/v/w/x/y/z/x.txt".to_string(),
            "pics/👉👉👉👉👉👉/photo-👉👉👉-001.jpg".to_string(),
        ];
        for p in &paths {
            let full: Vec<char> = p.chars().collect();
            for max in 1..140 {
                let shown = super::fold_path(p, max);
                let width: usize = shown.iter().map(|a| a.map_or(1, |i| full[i].width().unwrap_or(0))).sum();
                assert!(width <= max.max(2), "{p} at {max}: {width} wide");
                let idx: Vec<usize> = shown.iter().flatten().copied().collect();
                assert!(idx.windows(2).all(|w| w[0] < w[1]), "{p} at {max}");
            }
        }
    }

    #[test]
    fn long_paths_fold_in_the_middle() {
        let p = ".local/share/app/pkg/app-sdk/usr/share/doc/app-sdk/Getting_Started.pdf";
        // fits: as it is
        assert_eq!(folded(p, 200), p);
        let f = folded(p, 50);
        assert_eq!(f.chars().count(), 50, "fills the row: {f}");
        // the start; the end from a folder on, with the name
        assert!(f.starts_with(".local/share/") && f.contains("…/") && f.ends_with("/doc/app-sdk/Getting_Started.pdf"), "{f}");
        assert_eq!(f.matches('…').count(), 1);
        // a name that fills the room alone: its end, as before
        let long = "a/b/an-extremely-long-file-name-that-fills-everything.pdf";
        let f = folded(long, 30);
        assert!(f.starts_with('…') && f.ends_with("everything.pdf") && f.chars().count() <= 30, "{f}");
    }

    #[test]
    fn one_decimal() {
        assert_eq!(magnitude(0), ("0".into(), 0));
        assert_eq!(magnitude(942), ("942".into(), 0));
        assert_eq!(magnitude(1234), ("1.2".into(), 1));
        assert_eq!(magnitude(12_345), ("12.3".into(), 1));
        assert_eq!(magnitude(123_456), ("123.5".into(), 1));
        assert_eq!(magnitude(999_970), ("1.0".into(), 2));
        assert_eq!(magnitude(4_383_060_993), ("4.4".into(), 3));
        let t = |sp: Vec<Span>| sp.iter().map(|s| s.content.to_string()).collect::<String>();
        // the numbers end in the same column, brackets or not
        assert_eq!(t(size_magnitude(12_345, false, false, 9, 1.0, |c| c)), "   12.3k ");
        assert_eq!(t(size_magnitude(12_345, false, true, 9, 1.0, |c| c)), "  (12.3k)");
        assert_eq!(t(size_magnitude(942, false, false, 9, 1.0, |c| c)), "    942  ");
        assert_eq!(t(size_magnitude(942, true, true, 9, 1.0, |c| c)), "  (~942) ");
    }

    #[test]
    fn size_digits_by_place_and_group() {
        // 12 345 678: 3 and 6 are hundreds, 1 4 7 tens, 2 5 8 ones
        let spans = size_spans(12345678, false, 10, 1.0, false, |c| c);
        assert_eq!(spans[0].content, "  ");
        let a = |s: &Span| s.style.fg;
        assert_eq!(a(&spans[8]), Some(blend(TEXT, BASE, 0.7 * 0.8)), "8: ones, last group");
        assert_eq!(a(&spans[7]), Some(blend(TEXT, BASE, 0.8 * 0.8)), "7: tens");
        assert_eq!(a(&spans[6]), Some(blend(TEXT, BASE, 0.8)), "6: hundreds");
        assert_eq!(a(&spans[5]), Some(blend(TEXT, BASE, 0.7 * 0.85)), "5: ones, second group");
        assert!(spans.iter().all(|s| !s.style.add_modifier.contains(Modifier::UNDERLINED)));
        let ul = size_spans(12345678, false, 10, 1.0, true, |c| c);
        let underlined: String = ul.iter().filter(|s| s.style.add_modifier.contains(Modifier::UNDERLINED)).map(|s| s.content.to_string()).collect();
        assert_eq!(underlined, "36");
    }

    #[test]
    fn searched_text_is_marked_in_the_preview() {
        let re = regex::RegexBuilder::new("garden").case_insensitive(true).build().unwrap();
        let line = Line::from(vec![Span::raw("My Gar"), Span::styled("den and ", Style::default().bold()), Span::raw("garden")]);
        let out = mark_matches(line, &re);
        let text: String = out.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "My Garden and garden", "nothing lost or doubled");
        let marked: String = out.spans.iter().filter(|s| s.style.fg == Some(PEACH)).map(|s| s.content.as_ref()).collect();
        assert_eq!(marked, "Gardengarden", "both, the first across two spans");
        assert!(out.spans.iter().any(|s| s.content == "den" && s.style.add_modifier.contains(Modifier::BOLD)), "the span's own style stays");
    }

    #[test]
    fn a_folded_path_keeps_its_match_positions_and_width() {
        let path = "photos/2024/trip/photo-001.jpg";
        for (max, p) in [(15, path), (40, path), (20, "pics/👉photo-001.jpg"), (10, "pics/👉photo-001.jpg"), (14, "a/b/c/d/e/f/g/h/i/x.txt")] {
            let shown = fold_path(p, max);
            let full: Vec<char> = p.chars().collect();
            let width: usize = shown.iter().map(|a| a.map_or(1, |i| full[i].width().unwrap_or(0))).sum();
            assert!(width <= max, "{p} folded to {max}: {width} wide");
            // indices only go forward: each shown character is where it was
            let idx: Vec<usize> = shown.iter().flatten().copied().collect();
            assert!(idx.windows(2).all(|w| w[0] < w[1]), "{p}: {idx:?}");
            assert_eq!(idx.last(), Some(&(full.len() - 1)), "the name's end is always shown");
        }
    }

    #[test]
    fn path_title_parts() {
        let text = |sp: Vec<Span>| sp.iter().map(|s| s.content.to_string()).collect::<String>();
        let (d, mut app) = crate::app::tests::fixture();
        let r = crate::app::tests::root(&d);
        std::fs::create_dir_all(r.join("src/deep")).unwrap();
        app.go_to(&r.join("src/deep"));
        let t = text(path_title(&app, 500));
        assert!(t.ends_with("/root/src/deep/") && t.starts_with('/'), "{t}");
        assert_eq!(text(path_title(&app, 13)), "…/src/deep/");
        app.spaces.touch(&r.join("src"));
        // a space: its name as a tab (dark on its color, a pointed end), no number
        let pt = icons().point;
        let sp = path_title(&app, 100);
        assert_eq!(text(sp.clone()), format!(" src {pt} deep/"));
        assert_eq!(sp[0].style.bg, Some(blend(LAVENDER, BASE, 0.75)));
        assert!(sp[sp.len() - 2].style.add_modifier.contains(Modifier::BOLD));
        app.go_to(&r.join("src"));
        assert_eq!(text(path_title(&app, 100)), format!(" src {pt}"));
    }

    #[test]
    fn flight_is_drawn_between_row_and_space() {
        let (d, mut app) = crate::app::tests::fixture();
        app.spaces.touch(&crate::app::tests::root(&d).join("src"));
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        term.draw(|f| draw(f, &mut app)).unwrap();
        let start = std::time::Instant::now() - FLIGHT / 2;
        app.flights.push(Flight { label: "flying.txt".into(), copy: false, from: (60, 20), slot: 0, start });
        term.draw(|f| draw(f, &mut app)).unwrap();
        let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("flying.txt"), "the label is on screen mid-flight");
    }

    #[test]
    fn extensions() {
        assert_eq!(ext_start("photo.jpg"), Some(5));
        assert_eq!(ext_start("archive.tar.gz"), Some(11));
        assert_eq!(ext_start(".bashrc"), None);
        assert_eq!(ext_start("Makefile"), None);
        assert_eq!(ext_start("odd."), None);
    }

    #[test]
    fn truncation() {
        assert_eq!(trunc("hello", 10), "hello");
        assert_eq!(trunc("hello world", 6), "hello…");
        let m = trunc_middle("a-very-long-file-name.jpeg", 16);
        assert!(m.ends_with(".jpeg"), "{m}");
        assert!(m.width() <= 16);
    }

    #[test]
    fn long_messages_wrap() {
        assert_eq!(wrap_words("one two three", 7), vec!["one two", "three"]);
        assert_eq!(wrap_words("/a/very/long/path", 6), vec!["/a/ver", "y/long", "/path"]);
        assert_eq!(wrap_words("", 5), vec![""]);
    }

    #[test]
    fn renders_without_panic() {
        let (_d, mut app) = crate::app::tests::fixture();
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut t = ratatui::Terminal::new(backend).unwrap();
        t.draw(|f| draw(f, &mut app)).unwrap();
        let buf = t.backend().buffer().clone();
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("Cargo.toml"));
        assert!(text.contains("lazyfile"));
        // tiny terminal
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(20, 5)).unwrap();
        t.draw(|f| draw(f, &mut app)).unwrap();
    }
}
