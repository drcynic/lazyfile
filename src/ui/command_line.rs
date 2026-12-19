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

/// The command panel (`:`), in the right column: sections with a heading (the commands run
/// last, those that fit the moment, then every command by area with its notes), or while
/// typing, the matches. A row: name, keys, what it does, cut to the width; the chosen one
/// (Enter runs it, Tab completes it) says it in full. Typing the arguments: what they are.
pub(super) fn draw_commands(f: &mut Frame, area: Rect, app: &mut App) {
    use crate::app::CmdRow;
    let accent = PEACH;
    let line_c = blend(accent, BASE, 0.55);
    if let Some(t) = app.cmd.topic.and_then(|n| crate::help::TOPICS.iter().find(|t| t.name == n)) {
        return draw_topic(f, area, app, t, line_c);
    }
    app.hits.topics.clear();
    let rows = app.cmd_rows();
    let text = app.cmd.input.text();
    let naming = crate::command::naming(&text).is_some();
    let (vim, direct) = (app.cfg.vim_keys(), app.cfg.direct_keys());
    let block = panel_block(line_c)
        .title(Line::from(vec![Span::raw(" "), Span::styled("Commands", fg(accent).bold()), Span::raw(" ")]))
        .title_bottom(segs(&[("! runs a shell command".into(), OVERLAY0)], line_c));
    let framed = block.inner(area);
    f.render_widget(block, area);
    let body = Rect { x: framed.x + 1, width: framed.width.saturating_sub(2), ..framed };
    app.hits.preview = body;
    app.hits.commands.clear();
    let w = body.width as usize;
    if rows.is_empty() {
        f.render_widget(Paragraph::new(Line::styled("no such command", fg(OVERLAY0).italic())), body);
        return;
    }
    let keys_of = |a: &crate::keymap::Action| {
        let mut ks: Vec<String> = app.keymap.shown.iter().filter(|(_, n)| *n == a.name).map(|(k, _)| k.clone()).collect();
        let own = a.shown_key(vim, direct);
        if !own.is_empty() {
            ks.push(own.to_string());
        }
        // F keys and the like (not "type", which is no key to press)
        ks.extend(a.extra_keys().iter().filter(|k| **k != "type").map(|k| k.to_string()));
        ks.join(" ")
    };
    let note_key = |n: &crate::keymap::Note| if vim { super::footer::vim_label(n.key, direct) } else { n.key.to_string() };
    let cmds: Vec<&crate::keymap::Action> = rows.iter().filter_map(|r| if let CmdRow::Cmd(a) = r { Some(*a) } else { None }).collect();
    let name_w = cmds.iter().map(|a| a.name.len()).max().unwrap_or(0).min(18) + 2;
    // (keys cut short here are in full in the details below)
    let key_w = cmds.iter().map(|a| keys_of(a).width()).max().unwrap_or(0).min(10) + 2;
    let what_x = 1 + name_w + key_w;
    // (a shaded `:` before each name: it is what you type after `:`)
    let colon = blend(OVERLAY0, BASE, 0.55);
    let choices: Vec<CmdRow> = rows.iter().filter(|r| matches!(r, CmdRow::Cmd(_) | CmdRow::Topic(_))).copied().collect();
    let pick = if naming || app.cmd.listing { Some(app.cmd.pick.min(choices.len().saturating_sub(1))) } else { None };
    // the details at the bottom: of the chosen row; typing a command's arguments, of it
    let detail = match pick {
        Some(p) => choices.get(p).copied(),
        None if !naming && cmds.len() == 1 => Some(CmdRow::Cmd(cmds[0])),
        None => None,
    };
    let detail_of = |r: CmdRow| -> Vec<Line<'static>> {
        match r {
            CmdRow::Cmd(a) => {
                let keys = keys_of(a);
                let mut head = vec![Span::styled(":", fg(colon)), Span::styled(a.name.to_string(), fg(TEXT).bold())];
                if !keys.is_empty() {
                    head.push(Span::styled("  ", fg(OVERLAY0)));
                    head.push(Span::styled(keys, fg(LAVENDER)));
                }
                let mut v = vec![Line::from(head)];
                v.extend(crate::ui::dialogs::wrap_words(a.what, w.max(1)).into_iter().map(|p| Line::styled(p, fg(SUBTEXT))));
                if let Some(u) = crate::command::usage(a.name) {
                    v.extend(usage_lines(u, w));
                }
                v
            }
            CmdRow::Topic(t) => vec![Line::styled(t.title().to_string(), fg(TEXT).bold()), Line::styled("A help page: → or Enter reads it", fg(SUBTEXT))],
            _ => vec![],
        }
    };
    // as high as the longest details of what can be chosen, so moving through the rows
    // never shifts the list (at most a third of the panel)
    let body_h = body.height as usize;
    let detail_h = if detail.is_some() && body_h >= 8 {
        let most = choices.iter().map(|r| detail_of(*r).len()).max().unwrap_or(0);
        most.min(7).min(body_h / 3) + 1
    } else {
        0
    };
    let h = body_h - detail_h;
    // the lines, each with the command it belongs to (for the clicks); where the chosen is
    let mut lines: Vec<(Option<&'static str>, Line)> = Vec::new();
    let mut topic_lines: Vec<(usize, &'static str)> = Vec::new();
    let mut choice_lines: Vec<usize> = Vec::new();
    let mut chosen_at = None;
    let mut n = 0;
    for r in &rows {
        match *r {
            CmdRow::Head(h) => {
                if !lines.is_empty() {
                    lines.push((None, Line::raw("")));
                }
                let head = format!("{h} ");
                lines.push((None, Line::from(vec![Span::styled(head.clone(), fg(blend(accent, BASE, 0.7))), Span::styled("─".repeat(w.saturating_sub(head.width())), fg(blend(accent, BASE, 0.25)))])));
            }
            CmdRow::Cmd(a) => {
                let chosen = pick == Some(n);
                n += 1;
                choice_lines.push(lines.len());
                if chosen {
                    chosen_at = Some(lines.len());
                }
                let what_w = w.saturating_sub(what_x);
                let spans = vec![
                    Span::styled(if chosen { "▌" } else { " " }, fg(accent)),
                    Span::styled(":", fg(colon)),
                    Span::styled(format!("{:<name_w$}", trunc(a.name, name_w - 1)), if chosen { fg(TEXT).bold() } else { fg(SUBTEXT) }),
                    Span::styled(format!("{:<key_w$}", trunc(&keys_of(a), key_w - 2)), fg(LAVENDER)),
                    Span::styled(trunc(a.what, what_w.saturating_sub(1)), fg(if chosen { SUBTEXT } else { OVERLAY0 })),
                ];
                let l = Line::from(spans);
                lines.push((Some(a.name), if chosen { l.style(Style::default().bg(cursor_bg())) } else { l }));
            }
            CmdRow::Key(k, what) => {
                // a key of the mode F1 came from: as a note, brighter
                let kw = (name_w + key_w + 1).max(k.width() + 2);
                lines.push((None, Line::from(vec![Span::raw(" "), Span::styled(format!("{:<kw$}", trunc(k, kw - 2)), fg(LAVENDER)), Span::styled(trunc(what, w.saturating_sub(1 + kw)), fg(SUBTEXT))])));
            }
            CmdRow::Note(note) => {
                // no name: the key where the name goes, what it says after it
                let k = note_key(note);
                let kw = (name_w + key_w + 1).max(k.width() + 2);
                lines.push((None, Line::from(vec![Span::raw(" "), Span::styled(format!("{:<kw$}", trunc(&k, kw - 2)), fg(blend(LAVENDER, BASE, 0.7))), Span::styled(trunc(note.what, w.saturating_sub(1 + kw)), fg(blend(OVERLAY0, BASE, 0.85)).italic())])));
            }
            CmdRow::Topic(t) => {
                // the page's heading, and that → opens it
                let chosen = pick == Some(n);
                n += 1;
                choice_lines.push(lines.len());
                if chosen {
                    chosen_at = Some(lines.len());
                }
                topic_lines.push((lines.len(), t.name));
                let more = if chosen { "  → read" } else { "" };
                let l = Line::from(vec![
                    Span::styled(if chosen { "▌" } else { " " }, fg(accent)),
                    Span::styled(trunc(t.title(), w.saturating_sub(1 + more.width())), if chosen { fg(TEXT).bold() } else { fg(SUBTEXT) }),
                    Span::styled(more, fg(OVERLAY0)),
                ]);
                lines.push((None, if chosen { l.style(Style::default().bg(cursor_bg())) } else { l }));
            }
        }
    }
    // scrolled as little as keeps the chosen row a few rows from either edge
    let most = lines.len().saturating_sub(h);
    let start = match chosen_at {
        Some(at) => {
            let margin = SCROLL_MARGIN.min(h.saturating_sub(1) / 2);
            let mut s = app.cmd.list_scroll.min(most);
            if at < s + margin {
                s = at.saturating_sub(margin);
            }
            if at + margin + 1 > s + h {
                s = (at + margin + 1).saturating_sub(h);
            }
            s.min(most)
        }
        None => 0,
    };
    app.cmd.list_scroll = start;
    app.hits.cmd_lines = choice_lines;
    app.hits.cmd_view = (lines.len(), h);
    let list = Rect { height: h as u16, ..body };
    app.hits.preview = list;
    let shown: Vec<Line> = lines.iter().skip(start).take(h).map(|(_, l)| l.clone()).collect();
    let row = |i: usize| Rect { y: body.y + (i - start) as u16, height: 1, ..body };
    for (i, (c, _)) in lines.iter().enumerate().skip(start).take(h) {
        if let Some(name) = c {
            app.hits.commands.push((row(i), name));
        }
    }
    for &(i, name) in topic_lines.iter().filter(|(i, _)| *i >= start && *i < start + h) {
        app.hits.topics.push((row(i), name));
    }
    f.render_widget(Paragraph::new(shown), list);
    // on the panel's right edge
    scrollbar(f, Rect { x: framed.x, width: framed.width + 1, ..list }, lines.len(), h, start, line_c);
    if let Some(d) = detail.filter(|_| detail_h > 0) {
        let at = Rect { y: body.y + h as u16, height: detail_h as u16, ..body };
        let mut v = vec![Line::styled("─".repeat(w), fg(blend(accent, BASE, 0.25)))];
        let mut more = detail_of(d);
        if more.len() > detail_h - 1 {
            more.truncate(detail_h - 1);
            if let Some(last) = more.last_mut() {
                last.spans.push(Span::styled(" …", fg(OVERLAY0)));
            }
        }
        v.extend(more);
        f.render_widget(Paragraph::new(v), at);
    }
}

/// Rows kept between the chosen command and the panel's top or bottom edge.
pub(crate) const SCROLL_MARGIN: usize = 3;

/// A help topic open in the command panel: its heading in the frame, the page below,
/// scrolled with ↑↓ (`App::cmd.topic_scroll`, held to the page here).
fn draw_topic(f: &mut Frame, area: Rect, app: &mut App, t: &'static crate::help::Topic, line_c: Color) {
    let block = panel_block(line_c)
        .title(Line::from(vec![Span::raw(" "), Span::styled("Help", fg(PEACH).bold()), Span::styled(format!(" · {} ", t.title()), fg(TEXT).bold())]))
        .title_bottom(segs(&[("← back  ↑↓ scroll".into(), OVERLAY0)], line_c));
    let framed = block.inner(area);
    f.render_widget(block, area);
    let body = Rect { x: framed.x + 1, width: framed.width.saturating_sub(2), ..framed };
    app.hits.preview = body;
    app.hits.commands.clear();
    app.hits.topics.clear();
    let (lines, _) = crate::markdown::render(t.body(), 2000);
    let lines = crate::markdown::hang_wrap(lines, body.width as usize);
    // (plain paragraphs are one line each: wrapped here, as in the preview; scrolling by
    // the wrapped rows)
    let rows: usize = lines.iter().map(|l| l.width().div_ceil(body.width.max(1) as usize).max(1)).sum();
    let max = rows.saturating_sub(body.height as usize);
    app.cmd.topic_scroll = app.cmd.topic_scroll.min(max);
    let para = Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: false }).scroll((app.cmd.topic_scroll as u16, 0));
    f.render_widget(para, body);
}

/// What a command's arguments are, wrapped to the width under its label.
fn usage_lines(u: &str, w: usize) -> Vec<Line<'static>> {
    let label = " arguments  ";
    crate::ui::dialogs::wrap_words(u, w.saturating_sub(label.len()).max(8))
        .into_iter()
        .enumerate()
        .map(|(i, part)| Line::from(vec![Span::styled(if i == 0 { label.to_string() } else { " ".repeat(label.len()) }, fg(OVERLAY0)), Span::styled(part, fg(SUBTEXT))]))
        .collect()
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
