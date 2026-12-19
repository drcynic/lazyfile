//! The command line: its row, the commands list, the output.
use super::*;

/// The command line: `:`, what's typed, and how the last command went.
pub(super) fn draw_command_row(f: &mut Frame, area: Rect, app: &App) {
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
pub(super) fn draw_command_list(f: &mut Frame, area: Rect, app: &mut App) {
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
        let own = a.shown_key(vim, app.cfg.direct_keys());
        if !own.is_empty() {
            ks.push(own.to_string());
        }
        // F keys and the like (not "type", which is no key to press)
        ks.extend(a.extra_keys().iter().filter(|k| **k != "type").map(|k| k.to_string()));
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
pub(super) fn draw_command_output(f: &mut Frame, area: Rect, app: &mut App) {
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
