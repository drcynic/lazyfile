//! The other list (two panels), the jump list, the sidebar (while searching).
use super::*;

/// The other list of two panels (narrow): the folder M and C send to, names only.
pub(super) fn draw_panel(f: &mut Frame, area: Rect, app: &mut App) {
    let Some(p) = &app.panel else { return };
    let ic = icons();
    // framed like the active list, in quiet colors; its bookmark as a tab in the title. Tab:
    // this list was the active one, its frame fades from the active color
    let leaving = across(app).filter(|_| app.across_shot.is_some());
    let was = if app.selection.is_empty() { LAVENDER } else { YELLOW };
    let line_c = leaving.map_or(SURFACE1, |k| blend(SURFACE1, was, k));
    let mut title = vec![Span::raw(" ")];
    title.extend(path_title_of(app, &p.dir, area.width as usize * 3 / 4, leaving.unwrap_or(1.0)));
    title.push(Span::raw(" "));
    let mut block = panel_block(line_c).title(Line::from(title));
    // bottom left, as the active list: its drive's free space, or that it is read-only
    // (where M and C send to: worth knowing before)
    if let Some((free, total, read_only)) = app.panel_free_space() {
        let text = if read_only { "read-only".to_string() } else { format!("{} free", crate::listing::rough_size(free)) };
        if (area.width as usize) > text.width() + 8 {
            let share = if total == 0 { 1.0 } else { free as f64 / total as f64 };
            // quiet, as the rest of this frame; only a drive running low stands out
            let low = !read_only && share < app.cfg.drive_low_free;
            let c = if low { free_color(share, app.cfg.drive_low_free) } else { OVERLAY0 };
            block = block.title_bottom(Line::from(vec![Span::styled("─ ", fg(line_c)), Span::styled(text, fg(c)), Span::raw(" ")]).left_aligned());
        }
    }
    let Some(p) = &app.panel else { return };
    let rows = block.inner(area);
    f.render_widget(block, area);
    app.hits.panel_close = Rect::default();
    let w = rows.width as usize;
    app.hits.panel = area;
    if let Some(e) = &p.error {
        f.render_widget(Paragraph::new(Line::styled(format!("{} {e}", ic.warn), fg(RED))), rows);
        return;
    }
    // its own filter (kept from when it was the active list)
    let shown: Vec<&crate::listing::Entry> = p.entries.iter().filter(|e| crate::filter::matches(&e.name, &p.filter).is_some()).collect();
    if shown.is_empty() {
        f.render_widget(Paragraph::new(Line::styled(if p.filter.is_empty() { " empty" } else { " no match" }, fg(OVERLAY0))), rows);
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
    // Tab: this list was the active one; while it narrows it is drawn as it last was, and
    // changes into the other list's look on the way
    if fade_out.is_none() {
        app.across_shot = None;
    }
    if let (Some(k), Some((shot, fixed))) = (fade_out, app.across_shot.as_ref()) {
        let focus_row = focus_at.and_then(|a| a.checked_sub(offset));
        let lines: Vec<Line> = shot.iter().take(h).enumerate().map(|(i, l)| leaving_row(l, fixed.get(i).copied().unwrap_or(0), w, k, Some(i) == focus_row)).collect();
        f.render_widget(Paragraph::new(lines), rows);
        scrollbar(f, Rect { y: rows.y, height: rows.height, ..area }, shown.len(), h, offset, line_c);
        return;
    }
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
            // where its cursor is: a faint bar (it isn't the active list)
            let mut bg = BASE;
            if Some(i) == focus_at {
                bg = other_cursor_bg();
            }
            // arrivals glow, as in the list
            if let Some(t) = app.flash.get(&e.path) {
                let k = 1.0 - t.elapsed().as_secs_f32() / FLASH.as_secs_f32();
                bg = blend(GREEN, BASE, 0.45 * k.max(0.0));
            }
            let lead = |room: usize| {
                let mut v = vec![Span::raw(" "), Span::styled(icon.to_string(), fg(dim(crate::theme::file_color(&e.name, e.kind)))), if app.twin(&e.path) { Span::styled("•", fg(TEAL)) } else { Span::raw(" ") }];
                let names = name_spans(&label, e.is_dir, room, style, bg);
                let used: usize = names.iter().map(|s| s.width()).sum();
                v.extend(names);
                v.push(Span::raw(" ".repeat(room.saturating_sub(used))));
                // a little quieter than the active list
                fade_spans(&mut v, bg, 0.85);
                // selected: a yellow dot in the gap before the icon, in full (the
                // selection stays in sight while the other list is active)
                // in a queued operation: its mark there instead (in full too)
                if app.selection.contains(&e.path) {
                    v[0] = Span::styled("•", fg(YELLOW));
                } else if let Some(now) = app.busy(&e.path) {
                    v[0] = busy_mark(now, bg);
                } else if app.selected_through(&e.path).is_some() {
                    v[0] = Span::styled("•", fg(blend(YELLOW, bg, 0.7)));
                }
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
                fade_spans(&mut right, bg, 1.0 - k);
                row = lead(w - icon_w - 9 - 2 - 16);
                row.extend(right);
            }
            Line::from(row).style(Style::default().bg(bg))
        })
        .collect();
    f.render_widget(Paragraph::new(lines), rows);
    scrollbar(f, Rect { y: rows.y, height: rows.height, ..area }, shown.len(), h, offset, line_c);
    let marks = list_marks(app, shown.iter().map(|e| e.path.as_path()));
    scroll_ticks(f, rows.x + rows.width.saturating_sub(1), rows, shown.len(), &marks);
}

/// The narrowest the names get while the size and date still show in a leaving row.
/// A row of the list that was active, as last drawn, `k` of the way (0…1) into being a row
/// of the other list, `w` wide:
/// - the right columns (size, bar, date; `fixed` wide) stay at the right and fade into the
///   row's own background; they never cut the name: as the row narrows they get only the
///   room beside it, losing their left part first and fading the more of them is gone;
/// - the notes after a name (`(empty)`, …, in italics) and the cursor's or a selection's
///   mark at the left fade out;
/// - the names fade to the other list's quieter look; the cursor bar to its faint bar, the
///   other rows' ground (a selection) to the plain one; the cursor row's lifted colors
///   ([`lift`]) come back down;
/// - what doesn't fit is cut at the right.
pub(super) fn leaving_row(line: &Line<'static>, fixed: usize, w: usize, k: f32, focus: bool) -> Line<'static> {
    let bg0 = line.style.bg.unwrap_or(BASE);
    let bg = blend(if focus { other_cursor_bg() } else { BASE }, bg0, k);
    let total: usize = line.spans.iter().map(|s| s.width()).sum();
    let left_w = total.saturating_sub(fixed);
    // split where the right columns begin (they are spans of their own)
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let mut at = 0;
    for s in &line.spans {
        if at < left_w { left.push(s.clone()) } else { right.push(s.clone()) }
        at += s.width();
    }
    // the name (and its notes) as wide as it is, the right columns in the room beside it
    // (a space between): their right part shows, fainter the less of them is left
    let text: String = left.iter().map(|s| s.content.as_ref()).collect();
    let name_w = text.trim_end().width();
    let shown = fixed.min(w.saturating_sub(name_w + 1));
    let alpha = if fixed == 0 { 0.0 } else { (1.0 - k) * shown as f32 / fixed as f32 };
    // the cursor row was lifted: back down on the way (before the fades, which blend)
    if focus {
        for s in left.iter_mut().chain(right.iter_mut()) {
            if let Some(c) = s.style.fg {
                s.style.fg = Some(blend(unlift(c), c, k));
            }
        }
    }
    for s in left.iter_mut() {
        if s.style.add_modifier.contains(Modifier::ITALIC) || s.content == "▌" {
            fade_spans(std::slice::from_mut(s), bg, 1.0 - k);
        }
    }
    fade_spans(&mut left, bg, 1.0 - 0.15 * k);
    let names_w = if alpha > 0.0 { w - shown } else { w };
    let mut spans = clip_spans(left, names_w);
    if alpha > 0.0 {
        let mut right = skip_spans(right, fixed - shown);
        fade_spans(&mut right, bg, alpha);
        spans.extend(right);
    }
    Line::from(spans).style(Style::default().bg(bg))
}

/// Spans without their first `n` columns.
fn skip_spans(spans: Vec<Span<'static>>, n: usize) -> Vec<Span<'static>> {
    let mut out = Vec::with_capacity(spans.len());
    let mut skipped = 0;
    for s in spans {
        if skipped >= n {
            out.push(s);
            continue;
        }
        let mut text = String::new();
        for c in s.content.chars() {
            if skipped < n {
                skipped += c.width().unwrap_or(0);
            } else {
                text.push(c);
            }
        }
        if !text.is_empty() {
            out.push(Span::styled(text, s.style));
        }
    }
    out
}

/// Spans cut (or padded with spaces) to `w` columns.
fn clip_spans(spans: Vec<Span<'static>>, w: usize) -> Vec<Span<'static>> {
    let mut out = Vec::with_capacity(spans.len());
    let mut used = 0;
    for s in spans {
        let sw = s.width();
        if used + sw <= w {
            used += sw;
            out.push(s);
            continue;
        }
        let mut text = String::new();
        for c in s.content.chars() {
            let cw = c.width().unwrap_or(0);
            if used + cw > w {
                break;
            }
            used += cw;
            text.push(c);
        }
        out.push(Span::styled(text, s.style));
        break;
    }
    if used < w {
        out.push(Span::raw(" ".repeat(w - used)));
    }
    out
}

/// `` ` ``: the jump list, in a column on the left, one row each: the number (for
/// bookmarks), the name, then where it is (shaded). The first row is where it was
/// opened; then the bookmarks, the drives and the history, each under a heading.
/// How many folders `p` holds (the hidden ones when they show), counted up to 1000; not on
/// a network drive (nothing waits on it).
fn subfolders(p: &Path, hidden: bool) -> Option<usize> {
    if crate::sizes::is_remote(p) {
        return None;
    }
    let rd = std::fs::read_dir(p).ok()?;
    Some(rd.flatten().take(1000).filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && (hidden || !e.file_name().to_string_lossy().starts_with('.'))).count())
}

pub(super) fn draw_history(f: &mut Frame, area: Rect, app: &mut App) {
    app.hits.jump_rows.clear();
    let Mode::History(h) = &app.mode else { return };
    let (cursor, filter, origin) = (h.cursor, h.filter.clone(), h.origin.clone());
    // sending (M / C): the title in the color of what it does
    let sending = h.send.as_ref().map(|s| s.moving);
    let typed = crate::app::is_typed_path(&filter);
    let rows = app.jump_rows();
    let accent = match sending {
        Some(true) => PEACH,
        Some(false) => GREEN,
        // (focused: orange, as the command panel)
        None => PEACH,
    };
    let line_c = blend(accent, BASE, 0.55);
    // framed like the lists, the title (and the filter) in the top line
    let w0 = area.width.saturating_sub(6) as usize;
    // what Enter does (the list it acts for is the one whose frame is lit)
    let verb = h.send.as_ref().map_or_else(|| "Go to".to_string(), |s| s.title());
    let title = vec![Span::raw(" "), Span::styled(trunc(&verb, w0), fg(accent).bold()), Span::raw(" ")];
    let block = panel_block(line_c).title(Line::from(title));
    let framed = block.inner(area);
    f.render_widget(block, area);
    let inner = Rect { x: framed.x + 1, width: framed.width.saturating_sub(2), ..framed };
    let w = inner.width as usize;
    // the search row: what's typed (it filters the rows, or is a path to go to)
    // (gone into a folder: under it, on the line its subfolders hang from)
    let drilled = rows.first().is_some_and(|r| r.kind == JumpKind::Drilled);
    let tree_c = blend(accent, BASE, 0.45);
    let ic = icons();
    let mut search = if drilled { vec![Span::styled("│ ", fg(tree_c))] } else { Vec::new() };
    search.push(Span::styled(format!("{} ", ic.search), fg(accent)));
    if filter.is_empty() {
        search.push(Span::styled(" ", Style::default().bg(SUBTEXT)));
        search.push(Span::styled(" a name, or a path", fg(blend(OVERLAY0, BASE, 0.7)).italic()));
    } else {
        let room = w.saturating_sub(3 + ic.search.width());
        search.push(Span::styled(trunc_start(&filter, room), fg(if rows.is_empty() { RED } else { TEXT }).bold()));
        search.push(Span::styled(" ", Style::default().bg(SUBTEXT)));
    }
    f.render_widget(Paragraph::new(Line::from(search)), Rect { y: inner.y + drilled as u16, height: 1, ..inner });
    let area_rows = Rect { y: inner.y + 2, height: inner.height.saturating_sub(2), ..inner };
    if rows.is_empty() {
        f.render_widget(Paragraph::new(Line::styled("no match", fg(OVERLAY0))), area_rows);
        return;
    }
    // the number column only when a bookmark has one
    let gutter = if rows.iter().any(|r| r.key.is_some()) { 2 } else { 0 };
    let section = |k: JumpKind| match k {
        JumpKind::Bookmark(_) => Some("bookmarks"),
        JumpKind::Drive => Some("drives"),
        JumpKind::Recent => Some("recent"),
        JumpKind::Found => Some("found"),
        JumpKind::Here | JumpKind::Collection | JumpKind::Typed | JumpKind::Drilled | JumpKind::Sub => None,
    };
    // the shown lines: a heading where a section starts, then its rows
    let mut lines: Vec<(Option<usize>, Line)> = Vec::new();
    let mut last: Option<&str> = None;
    for (i, r) in rows.iter().enumerate() {
        // where you are, with nothing typed: no row (the list shows it already; the cursor
        // there means no row is focused)
        if r.kind == JumpKind::Here && filter.is_empty() {
            continue;
        }
        if let Some(s) = section(r.kind)
            && last != Some(s)
        {
            last = Some(s);
            // (an empty line before each section but the first)
            if !lines.is_empty() {
                lines.push((None, Line::raw("")));
            }
            let head = format!("{s} ");
            lines.push((None, Line::from(vec![Span::styled(head.clone(), fg(blend(accent, BASE, 0.7))), Span::styled("─".repeat(w.saturating_sub(head.width())), fg(blend(accent, BASE, 0.25)))])));
        }
        let bg = if i == cursor { cursor_bg() } else { BASE };
        let dim = fg(blend(OVERLAY0, bg, 0.85));
        let bright = fg(if i == cursor { TEXT } else { SUBTEXT }).bold();
        let mut spans: Vec<Span> = Vec::new();
        // a folder gone into: its subfolders hang from it
        let tree = r.kind == JumpKind::Sub;
        if tree {
            spans.push(Span::styled(if i + 1 == rows.len() { "└─" } else { "├─" }, fg(tree_c)));
        }
        // the focused row: an orange mark (the folder gone into is the heading: none)
        let marked = i == cursor;
        let heading = r.kind == JumpKind::Drilled;
        if !heading {
            spans.push(Span::styled(if marked { "▌" } else { " " }, fg(accent)));
        }
        if gutter > 0 && !tree && !heading {
            spans.push(match r.key {
                Some(k) => Span::styled(format!("{k} "), fg(accent).bold()),
            // an external drive without a number: its icon there
                None if r.kind == JumpKind::Drive && !icons().drive.is_empty() && app.drives.iter().any(|d| d.root == r.path && !d.internal) => Span::styled(format!("{} ", icons().drive), fg(if marked { TEXT } else { SUBTEXT })),
                None => Span::raw("  "),
            });
        }
        let w = w.saturating_sub(if tree { 3 } else if heading { 0 } else { 1 + gutter });
        // the focused row: how many folders → shows
        let more = if marked && !heading { subfolders(&r.path, app.show_hidden).filter(|n| *n > 0).map(|n| format!("  → {n} folder{}", if n == 1 { "" } else { "s" })).unwrap_or_default() } else { String::new() };
        let w = w.saturating_sub(more.width());
        // the name ends in `/` when it's the folder's own; a bookmark's own name or a
        // drive's label doesn't
        let folder = r.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| r.path.display().to_string());
        let drive = if r.kind == JumpKind::Drive { app.drives.iter().find(|d| d.root == r.path) } else { None };
        let own = r.label != folder || drive.is_some();
        let name = if own { r.label.clone() } else { format!("{folder}/") };
        let here: String = if r.kind == JumpKind::Here || (r.path == origin && !typed) {
            " here".into()
        } else if i == 0 && typed && !r.path.is_dir() {
            " not found".into()
        } else if let (Some(d), Ok(rest)) = (drive, r.go.strip_prefix(&r.path)) {
            // where picking it goes back to (its free space keeps its room)
            let free = if d.read_only { 11 } else { format!("  {} free", crate::listing::rough_size(d.free)).width() };
            let room = w.saturating_sub(name.width() + free + 4);
            let t = if rest.as_os_str().is_empty() { String::new() } else { cut_middle(&format!("{}/", rest.display()), room) };
            if t.is_empty() { String::new() } else { format!("  → {t}") }
        } else {
            String::new()
        };
        let name = trunc(&name, w.saturating_sub(here.width()));
        // where it is: the parent for a folder's name, the whole path for an own name
        // (a drive: its free space, colored as it runs low; read-only: that)
        let parent_full = if let Some(d) = drive {
            if d.read_only { "  read-only".to_string() } else { format!("  {} free", crate::listing::rough_size(d.free)) }
        } else if r.kind == JumpKind::Collection {
            // (where its file is kept says nothing)
            String::new()
        } else if own {
            format!("  {}", crate::ui::tilde(&r.path))
        } else if r.kind == JumpKind::Sub {
            // (inside a folder gone into: its name says it)
            String::new()
        } else {
            on_drive(app, &r.path).unwrap_or_else(|| crate::app::history_parent(&r.path))
        };
        let room = w.saturating_sub(name.width() + here.width());
        let parent = if own || drive.is_some() {
            if room > 2 { trunc_start(&parent_full, room) } else { String::new() }
        } else {
            cut_middle(&parent_full, room)
        };
        let pad = w.saturating_sub(parent.width() + name.width() + here.width());
        // the filter's matches, underlined in orange (as in the list); an own name puts
        // the name first
        let ranges = |s: &str| if typed || filter.is_empty() { Vec::new() } else { crate::filter::matches(s, &filter).unwrap_or_default() };
        let mark = |text: &str, base: Style, ranges: &[(usize, usize)], skip: usize, spans: &mut Vec<Span>| {
            for (j, c) in text.chars().enumerate() {
                let at = j + skip;
                let st = if ranges.iter().any(|&(a, b)| at >= a && at < b) { base.fg(PEACH).underlined() } else { base };
                match spans.last_mut() {
                    Some(l) if l.style == st => l.content.to_mut().push(c),
                    _ => spans.push(Span::styled(c.to_string(), st)),
                }
            }
        };
        if own {
            mark(&name, bright, &ranges(&r.label), 0, &mut spans);
            spans.push(Span::styled(here, dim.italic()));
            spans.push(Span::raw(" ".repeat(pad)));
            let low = drive.filter(|d| !d.read_only).map(|d| free_color(d.free_share(), app.cfg.drive_low_free)).filter(|c| *c != OVERLAY0);
            mark(&parent, low.map_or(dim, |c| dim.fg(c)), &[], 0, &mut spans);
            spans.push(Span::styled(more, dim));        } else {
            // (matched by the name only: underlined there)
            spans.push(Span::styled(parent, dim));
            mark(&name, bright, &ranges(&name), 0, &mut spans);
            spans.push(Span::styled(here, dim.italic()));
            spans.push(Span::raw(" ".repeat(pad)));
            spans.push(Span::styled(more, dim));
        }
        lines.push((Some(i), Line::from(spans).style(Style::default().bg(bg))));
    }
    // gone into a folder: it on the first line (the search under it), its subfolders below
    if drilled && !lines.is_empty() {
        let (_, head) = lines.remove(0);
        f.render_widget(Paragraph::new(head), Rect { height: 1, ..inner });
        if lines.is_empty() {
            let none = if filter.is_empty() { "no folders inside" } else { "no match" };
            f.render_widget(Paragraph::new(Line::from(vec![Span::styled("└─ ", fg(tree_c)), Span::styled(none, fg(OVERLAY0).italic())])), Rect { height: 1, ..area_rows });
            return;
        }
    }
    let h = (area_rows.height as usize).max(1);
    let at = lines.iter().position(|(i, _)| *i == Some(cursor)).unwrap_or(0);
    // the heading above the cursor's row stays in sight when it can
    let at_top = if at > 0 && lines[at - 1].0.is_none() { at - 1 } else { at };
    let h = h.max(1);
    let offset = at.saturating_sub(h - 1).min(at_top);
    // (where each row is: a click goes there)
    app.hits.jump_rows = lines.iter().skip(offset).take(h).enumerate().filter_map(|(k, (i, _))| i.map(|i| (Rect { y: area_rows.y + k as u16, height: 1, ..area_rows }, i))).collect();
    let shown: Vec<Line> = lines.into_iter().skip(offset).take(h).map(|(_, l)| l).collect();
    f.render_widget(Paragraph::new(shown), area_rows);
}

// ----- left: path -----


/// The sidebar, only while searching: the search's summary (its filters, clickable), then
/// the selection.
pub(super) fn draw_sidebar(f: &mut Frame, area: Rect, app: &mut App) {
    let body = Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area };
    let bottom = body.y + body.height;
    let mut y = body.y;
    if app.search().is_some() {
        let sel_h = if app.selection.is_empty() { 0 } else { (app.selection_dirs().len() as u16 + 2).min(body.height / 3) };
        let h = bottom.saturating_sub(y + sel_h);
        let used = draw_search_summary(f, Rect { y, height: h, ..body }, app);
        app.hits.summary = Rect { y, height: used, ..body };
        y += used + 1;
    }
    if !app.selection.is_empty() && y < bottom {
        draw_selection(f, Rect { y, height: bottom - y, ..body }, app);
    }
}

/// The parent of `path` on a drive that comes and goes, starting with the drive's name
/// (as the breadcrumb does): `Tom-Backup/texts/`. None: not on one.
fn on_drive(app: &App, path: &std::path::Path) -> Option<String> {
    let parent = path.parent()?;
    let d = app.drives.iter().filter(|d| !d.internal && parent.starts_with(&d.root)).max_by_key(|d| d.root.as_os_str().len())?;
    let rest = parent.strip_prefix(&d.root).ok()?;
    let mut s = format!("{}/", d.label);
    for c in rest.components() {
        s.push_str(&c.as_os_str().to_string_lossy());
        s.push('/');
    }
    Some(s)
}

/// A parent path in `room` columns, its start kept (where it is: `~/`, a drive, `/`)
/// and as many folders of its end as fit, `…` between: `Tom-Backup/…/texts/`. Too narrow
/// for the start and one folder of the end: its end only; for nothing at all: empty.
pub(crate) fn cut_middle(s: &str, room: usize) -> String {
    if s.width() <= room {
        return s.to_string();
    }
    if room <= 2 {
        return String::new();
    }
    // the folders, each with its "/" (a leading "/" one of its own)
    let mut parts: Vec<&str> = Vec::new();
    let mut from = 0;
    for (i, c) in s.char_indices() {
        if c == '/' {
            parts.push(&s[from..=i]);
            from = i + 1;
        }
    }
    if from < s.len() {
        parts.push(&s[from..]);
    }
    // the start: "/" goes with the folder after it (/home/)
    let head_n = if parts.first() == Some(&"/") { 2 } else { 1 };
    if parts.len() > head_n {
        let head: String = parts[..head_n].concat();
        let mut tail = String::new();
        for p in parts[head_n..].iter().rev() {
            if head.width() + 2 + p.width() + tail.width() > room {
                break;
            }
            tail.insert_str(0, p);
        }
        // (the start with nothing of the end says nothing: then the end alone)
        if head.width() + 2 <= room && !tail.is_empty() {
            return format!("{head}…/{tail}");
        }
    }
    trunc_start(s, room)
}

