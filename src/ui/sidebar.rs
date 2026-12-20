//! The selection: the box below the active list (while something selected is out of
//! sight), and its list in the sidebar while searching.
use super::*;
use std::path::PathBuf;

/// The total size of the selection, and whether it is known in full (folders count only
/// when the size scanner knows them; past 2000 items it isn't added up). Rows of the
/// folder shown come from its listing (no disk read, drawn every frame); what's inside
/// another selected folder is in that one's size already.
fn selection_size(app: &App) -> (u64, bool) {
    let mut bytes = 0u64;
    let mut known = app.selection.len() <= 2000;
    let here: std::collections::HashMap<&std::path::Path, &crate::listing::Entry> =
        if app.selection.iter().any(|p| p.parent() == Some(app.cwd.as_path())) { app.entries.iter().map(|e| (e.path.as_path(), e)).collect() } else { Default::default() };
    for p in app.selection.iter().take(2000) {
        if app.selected_through(p).is_some() {
            continue;
        }
        if let Some(e) = here.get(p.as_path())
            && !e.is_dir
        {
            bytes += e.size;
            continue;
        }
        match std::fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() => match app.sizes.get(p) {
                crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => bytes += b,
                _ => known = false,
            },
            Ok(m) => bytes += m.len(),
            Err(_) => {}
        }
    }
    (bytes, known)
}

pub(super) fn size_text(app: &App) -> String {
    let (bytes, known) = selection_size(app);
    format!("{}{}", if known { "" } else { "≥" }, human_size(bytes))
}

/// The selection by folder: (folder, how many selected in it), in path order.
fn by_dir(app: &App) -> Vec<(PathBuf, usize)> {
    let mut m: std::collections::BTreeMap<PathBuf, usize> = Default::default();
    for p in &app.selection {
        *m.entry(p.parent().map(|d| d.to_path_buf()).unwrap_or_default()).or_default() += 1;
    }
    m.into_iter().collect()
}

/// Whether something selected is in a folder no list on screen shows (the box's rule):
/// the list *is* the selection otherwise.
pub fn selection_out_of_sight(app: &App) -> bool {
    let shown = |d: &Path| d == app.cwd || (app.panel_shown() && app.panel.as_ref().is_some_and(|p| p.dir == d));
    app.archive.is_none() && app.selection.iter().any(|p| !app.in_view(p) && p.parent().is_none_or(|d| !shown(d)))
}

/// Most rows the box shows inside its frame.
const BOX_ROWS: usize = 8;

/// The box's height in a list column of `height` rows: 0 when it isn't shown. One row per
/// item when they all fit, else one per folder; at most a third of the column.
pub(super) fn selection_box_height(app: &App, height: u16) -> u16 {
    if app.selection.is_empty() || !selection_out_of_sight(app) || height < 12 {
        return 0;
    }
    let want = if app.selection.len() <= BOX_ROWS { app.selection.len() } else { by_dir(app).len() };
    (want.min(BOX_ROWS) as u16 + 2).min(height / 3)
}

/// The box below the active list: framed in yellow, `Selection` and `5 items · 4.2M` in
/// the top line; its items (or folders, with their counts). Click a row to go there.
pub(super) fn draw_selection_box(f: &mut Frame, area: Rect, app: &mut App) {
    if area.height < 3 {
        return;
    }
    let n = app.selection.len();
    let right = format!(" {n} item{} · {} ", if n == 1 { "" } else { "s" }, size_text(app));
    let block = panel_block(YELLOW)
        .title(Line::from(Span::styled(" Selection ", fg(YELLOW).bold())))
        .title(Line::from(Span::styled(right, fg(YELLOW))).right_aligned());
    let inner = block.inner(area);
    f.render_widget(block, area);
    let room = inner.height as usize;
    let w = inner.width as usize;
    let mut lines: Vec<Line> = Vec::new();
    // (row's path, the item itself or a folder)
    let mut rows: Vec<(PathBuf, String, String, Option<usize>)> = Vec::new();
    if n <= room {
        let mut items: Vec<&PathBuf> = app.selection.iter().collect();
        items.sort();
        for p in items {
            let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| tilde(p));
            let dir = p.is_dir() && std::fs::symlink_metadata(p).is_ok_and(|m| !m.file_type().is_symlink());
            let parent = p.parent().map(tilde).unwrap_or_default();
            rows.push((p.clone(), if dir { format!("{name}/") } else { name }, parent, None));
        }
    } else {
        for (d, count) in by_dir(app) {
            let name = d.file_name().map(|s| format!("{}/", s.to_string_lossy())).unwrap_or_else(|| tilde(&d));
            let parent = d.parent().map(tilde).unwrap_or_default();
            rows.push((d, name, parent, Some(count)));
        }
    }
    let total = rows.len();
    for (k, (path, name, parent, count)) in rows.into_iter().enumerate() {
        if lines.len() + 1 == room && k + 1 < total {
            lines.push(Line::styled(format!(" … {} more folders", total - k), fg(OVERLAY0).italic()));
            break;
        }
        // here: the shown folder (a folder row), or an item in it
        let here = if count.is_some() { path == app.cwd } else { path.parent() == Some(app.cwd.as_path()) };
        let num = count.map(|c| format!(" {c}")).unwrap_or_default();
        let shown = trunc(&name, w.saturating_sub(1 + num.width()));
        let room_parent = w.saturating_sub(1 + shown.width() + num.width() + 3);
        let parent = if room_parent > 4 { trunc_start(&parent, room_parent) } else { String::new() };
        let pad = w.saturating_sub(2 + shown.width() + num.width() + parent.width());
        let y = inner.y + lines.len() as u16;
        lines.push(Line::from(vec![
            Span::styled(if here { "▌" } else { " " }, fg(YELLOW)),
            Span::styled(shown, if here { fg(TEXT).bold() } else { fg(SUBTEXT) }),
            Span::raw(" ".repeat(pad)),
            Span::styled(parent, fg(OVERLAY0)),
            Span::styled(num, fg(YELLOW)),
            Span::raw(" "),
        ]));
        app.hits.folders.push((Rect { x: inner.x, y, width: inner.width, height: 1 }, path));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

/// The selection in the sidebar while searching, by folder: how many items in each, the
/// total size. Click a folder to go there.
pub(super) fn draw_selection(f: &mut Frame, area: Rect, app: &mut App) {
    if area.height < 2 {
        return;
    }
    let width = area.width as usize;
    let by_dir = by_dir(app);
    // the count is in the list's frame; here the total size
    let total = format!(" {}", size_text(app));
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
