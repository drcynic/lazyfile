//! The other list (two panels), the jump list, flights, the sidebar's frame.
use super::*;

/// The other list of two panels (narrow): the folder M and C send to, names only. No frame: a
/// line on its left, joined to its space's row in the sidebar.
pub(super) fn draw_panel(f: &mut Frame, area: Rect, app: &mut App) {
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
                let busy = app.busy(&e.path);
                let mut names = name_spans(&label, e.is_dir, room.saturating_sub(if busy.is_some() { 2 } else { 0 }), style, bg);
                if let Some(now) = busy {
                    names.push(busy_mark(now, bg));
                }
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

/// `` ` ``: the jump popup, in the other panel's column, one row each: the number (for
/// bookmarks), the name, then where it is (shaded). The first row is where it was
/// opened; then the bookmarks, the drives and the history, each under a heading.
pub(super) fn draw_history(f: &mut Frame, area: Rect, app: &mut App) {
    let Mode::History(h) = &app.mode else { return };
    let (cursor, filter, origin) = (h.cursor, h.filter.clone(), h.origin.clone());
    let typed = crate::app::is_typed_path(&filter);
    let rows = app.jump_rows();
    let accent = LAVENDER;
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
    let mut title = vec![Span::styled(trunc("Jump", w), fg(accent).bold())];
    if !filter.is_empty() {
        title.push(Span::styled(format!(" {filter}"), fg(if rows.is_empty() { RED } else { PEACH }).bold()));
    }
    f.render_widget(Paragraph::new(Line::from(title)), Rect { height: 1, ..inner });
    f.render_widget(Paragraph::new(Line::styled("─".repeat(w), fg(blend(accent, BASE, 0.35)))), Rect { y: inner.y + 1, height: 1, ..inner });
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
        JumpKind::Here | JumpKind::Typed => None,
    };
    // the shown lines: a heading where a section starts, then its rows
    let mut lines: Vec<(Option<usize>, Line)> = Vec::new();
    let mut last: Option<&str> = None;
    for (i, r) in rows.iter().enumerate() {
        if let Some(s) = section(r.kind)
            && last != Some(s)
        {
            last = Some(s);
            let head = format!("{s} ");
            lines.push((None, Line::from(vec![Span::styled(head.clone(), fg(blend(accent, BASE, 0.7))), Span::styled("─".repeat(w.saturating_sub(head.width())), fg(blend(accent, BASE, 0.25)))])));
        }
        let bg = if i == cursor { cursor_bg() } else { BASE };
        let dim = fg(blend(OVERLAY0, bg, 0.85));
        let bright = fg(if i == cursor { TEXT } else { SUBTEXT }).bold();
        let mut spans: Vec<Span> = Vec::new();
        if gutter > 0 {
            spans.push(match r.key {
                Some(k) => Span::styled(format!("{k} "), fg(accent).bold()),
                None => Span::raw("  "),
            });
        }
        let w = w.saturating_sub(gutter);
        // the name ends in `/` when it's the folder's own; a bookmark's own name or a
        // drive's label doesn't
        let folder = r.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| r.path.display().to_string());
        let own = r.label != folder;
        let name = if own { r.label.clone() } else { format!("{folder}/") };
        let here = if r.kind == JumpKind::Here || (r.path == origin && !typed) {
            " here"
        } else if i == 0 && typed && !r.path.is_dir() {
            " not found"
        } else {
            ""
        };
        let name = trunc(&name, w.saturating_sub(here.width()));
        // where it is: the parent for a folder's name, the whole path for an own name
        let parent_full = if own { format!("  {}", crate::ui::tilde(&r.path)) } else { crate::app::history_parent(&r.path) };
        let room = w.saturating_sub(name.width() + here.width());
        let parent = if room > 2 { trunc_start(&parent_full, room) } else { String::new() };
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
            mark(&parent, dim, &[], 0, &mut spans);
        } else {
            let full = format!("{parent_full}{name}");
            let rg = ranges(&full);
            let cut = parent_full.chars().count() - parent.chars().count();
            // a cut parent starts with "…": its first character matches nothing
            let skip_first = if cut > 0 { usize::MAX / 2 } else { 0 };
            let first: String = parent.chars().take(1).collect();
            let rest: String = parent.chars().skip(1).collect();
            mark(&first, dim, &rg, skip_first, &mut spans);
            mark(&rest, dim, &rg, cut + 1, &mut spans);
            mark(&name, bright, &rg, parent_full.chars().count(), &mut spans);
            spans.push(Span::styled(here, dim.italic()));
            spans.push(Span::raw(" ".repeat(pad)));
        }
        lines.push((Some(i), Line::from(spans).style(Style::default().bg(bg))));
    }
    let h = (area_rows.height as usize).max(1);
    let at = lines.iter().position(|(i, _)| *i == Some(cursor)).unwrap_or(0);
    // the heading above the cursor's row stays in sight when it can
    let at_top = if at > 0 && lines[at - 1].0.is_none() { at - 1 } else { at };
    let offset = at.saturating_sub(h - 1).min(at_top);
    let shown: Vec<Line> = lines.into_iter().skip(offset).take(h).map(|(_, l)| l).collect();
    f.render_widget(Paragraph::new(shown), area_rows);
}

/// Files flying from the list into a space: a yellow label easing out along the way.
pub(super) fn draw_flights(f: &mut Frame, app: &App) {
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

pub(super) fn draw_sidebar(f: &mut Frame, area: Rect, app: &mut App) {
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
