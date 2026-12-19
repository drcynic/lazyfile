//! The selection in the sidebar (while searching).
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


