//! Quick edit.
use super::*;

/// Quick edit: the file's lines with numbers, highlighted, changed lines marked on the
/// left (peach changed, green added, a red mark where lines were removed).
pub(super) fn draw_editor(f: &mut Frame, area: Rect, app: &mut App) {
    let wrap_style = lit_style(app, Lit::Wrap, OVERLAY0);
    let Mode::Edit(ed) = &mut app.mode else { return };
    if area.height < 4 || area.width < 12 {
        return;
    }
    let name = ed.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let kind = kind_of(&name, false);
    let mut head = vec![
        Span::styled(format!("{} ", file_icon(&name, kind)), fg(crate::theme::file_color(&name, kind))),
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
