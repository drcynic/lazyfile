//! The selection, spaces and drives in the sidebar.
use super::*;

/// The selection, by folder: how many items in each, the total size. Click a folder to go there.
pub(super) fn draw_selection(f: &mut Frame, area: Rect, app: &mut App) {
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

pub(super) fn draw_spaces(f: &mut Frame, area: Rect, app: &mut App) {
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
            let rule = (area.width as usize).saturating_sub(6 + 1 + 6 + 1);
            Line::from(vec![
                Span::styled("Spaces", fg(BLUE)),
                Span::styled(format!(" {} ", "─".repeat(rule)), fg(SURFACE1)),
                Span::styled(" ⇧tab ", Style::default().fg(BASE).bg(OVERLAY0).bold()),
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

/// Drives: name and free space, colored when it runs low. A click goes there.
pub(super) fn draw_drives(f: &mut Frame, area: Rect, app: &mut App) {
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
    let sticks = app.drives.iter().any(|d| !d.internal);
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
        // a stick's icon; a built-in disk (C:) none, its name in line with the sticks' names
        let icon = if !d.internal {
            format!("{} ", icons().drive)
        } else if sticks {
            " ".repeat(format!("{} ", icons().drive).width())
        } else {
            String::new()
        };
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
