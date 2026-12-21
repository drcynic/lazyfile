//! Renaming several, conflicts, quitting while busy, toasts, the help.
use super::*;

/// The narrowest list the rename dialog takes the place of (narrower: it covers all).
pub(crate) const DOCK_W: u16 = 90;

/// Renaming several: the fields on the left, every item old → new on the right. `docked`:
/// it fills `area`, the list's place; else centered over `area`.
pub(super) fn draw_multi_rename(f: &mut Frame, area: Rect, docked: bool, app: &mut App) {
    let Mode::MultiRename(d) = &mut app.mode else { return };
    use crate::rename::Seg;
    let r = if docked {
        area
    } else {
        let w = area.width.saturating_sub(4).min(130);
        let max_h = (area.height.saturating_sub(2) as u32 * 4 / 5) as u16;
        let h = (d.items.len() as u16 + 4).clamp(24, max_h.max(24)).min(area.height.saturating_sub(2));
        centered(area, w, h)
    };
    f.render_widget(Clear, r);
    let block = panel_block(LAVENDER).style(Style::default().bg(BASE)).title(Span::styled(format!(" Rename {} items ", d.items.len()), fg(BLUE).bold()));
    let inner = block.inner(r);
    f.render_widget(block, r);
    let form_w = (inner.width * 2 / 5).clamp(44, 52).min(inner.width);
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
    // clickable rows: the fields (0-3), keep extension (10), regex (11), plain letters (12)
    let mut clickable: Vec<(Rect, usize)> = Vec::new();
    let row = |n: usize| Rect { x: left.x, y: left.y + n as u16, width: left.width, height: 1 };
    for i in d.fields().into_iter().filter(|&i| i != crate::rename::LIST) {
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
    clickable.push((row(lines.len()), 13));
    lines.push(Line::from(vec![Span::styled(format!("{} ", check(d.ignore_case)), fg(LAVENDER)), Span::styled("ignore case  ", fg(SUBTEXT)), Span::styled("alt-i", fg(OVERLAY0))]));
    clickable.push((row(lines.len()), 12));
    lines.push(Line::from(vec![Span::styled(format!("{} ", check(d.plain)), fg(LAVENDER)), Span::styled("plain letters (ó → o)  ", fg(SUBTEXT)), Span::styled("alt-a", fg(OVERLAY0))]));
    lines.push(Line::raw(""));
    let key = |k: &str, t: &str| vec![Span::styled(k.to_string(), fg(LAVENDER).bold()), Span::styled(format!(" {t}  "), fg(OVERLAY0))];
    let mut keys = key("enter", "rename");
    keys.extend(key("tab", if d.field == crate::rename::LIST { "fields" } else { "next field" }));
    keys.extend(key("esc", "cancel"));
    lines.push(Line::from(keys));
    lines.push(Line::from(key("ctrl-e", "edit all names as text in $EDITOR")));
    lines.push(Line::from(key("ctrl-↑↓", "renames used before, presets")));
    let skipped = d.skipped.len();
    let mut spaced = key("space", if d.field == crate::rename::LIST { "in the names: leave one out / back in" } else { "in the names (tab): leave one out" });
    if skipped > 0 {
        spaced.push(Span::styled(format!("{skipped} left out"), fg(PEACH)));
    }
    lines.push(Line::from(spaced));
    f.render_widget(Paragraph::new(lines), left);
    f.render_widget(Paragraph::new(vec![Line::styled("│", fg(SURFACE1)); cols[1].height as usize]), cols[1]);

    // right: every item, old name (muted, matches marked) beside the new one; scrolls
    let right = Rect { x: cols[2].x + 1, width: cols[2].width.saturating_sub(2), ..cols[2] };
    // each row: a checkbox (unchecked: left out), the old name, the new one
    const CHECK: usize = 4;
    let in_list = d.field == crate::rename::LIST;
    let half = (right.width as usize).saturating_sub(3 + CHECK) / 2;
    let rows = (right.height as usize).saturating_sub(1);
    d.scroll = d.scroll.min(d.items.len().saturating_sub(rows));
    // the rows shown (final once the background pass is done)
    let (preview, total, _final) = d.preview_rows(d.scroll, rows);
    let reading = d.reading_dates();
    let mut out = vec![Line::from(vec![
        Span::styled(format!("{:<CHECK$}{:<half$}   ", "", "Old"), fg(OVERLAY0)),
        Span::styled("New", fg(OVERLAY0)),
        Span::styled(
            if reading {
                let (n, of) = d.dates_read();
                format!("  reading dates… {n}/{of}")
            } else {
                String::new()
            },
            fg(PEACH).italic(),
        ),
    ])];
    for (k, (p, applied, problem)) in preview.iter().enumerate() {
        let i = d.scroll + k;
        let left_out = d.skipped.contains(&i);
        let old = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let new = applied.name();
        let same = problem.is_none() && new == old;
        let at = in_list && i == d.row;
        let mut spans = vec![Span::styled(if left_out { "[ ] " } else { "[x] " }, fg(if left_out { OVERLAY0 } else { LAVENDER }))];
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
        spans.extend(fit_parts(old_parts, half));
        let used: usize = spans.iter().map(|s| s.width()).sum::<usize>() - CHECK;
        spans.push(Span::raw(" ".repeat(half.saturating_sub(used))));
        spans.push(Span::styled(" → ", fg(SURFACE1)));
        let new_parts: Vec<(String, Style)> = match problem {
            _ if left_out => vec![("left out".to_string(), fg(OVERLAY0).italic())],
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
        spans.extend(fit_parts(new_parts, (right.width as usize).saturating_sub(half + 3 + CHECK)));
        let line = Line::from(spans);
        out.push(if at { line.style(Style::default().bg(cursor_bg())) } else { line });
    }
    f.render_widget(Paragraph::new(out), right);
    let body = Rect { y: right.y + 1, height: right.height.saturating_sub(1), ..right };
    scrollbar(f, Rect { y: body.y, height: body.height, ..r }, total, rows, d.scroll, LAVENDER);
    app.hits.rename_preview = body;
    grab_bar(app, Rect { y: body.y, height: body.height, ..r }, crate::app::Scrolls::RenameNames, total, rows);
    app.hits.rename_fields = clickable;
}

/// A dialog of `w` × `h` docked at the bottom of `list` across its width; when the list is
/// too narrow, centered over `main`.
fn docked_bottom(list: Rect, main: Rect, w: u16, h: u16) -> Rect {
    if list.width >= w && list.height >= h + 3 {
        Rect { y: list.bottom() - h, height: h, ..list }
    } else {
        centered(main, w, h)
    }
}

pub(super) fn draw_conflict(f: &mut Frame, list: Rect, main: Rect, app: &App) {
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
    let mut keys = vec![("k enter", "keep both: \"name (2).ext\""), ("o", "overwrite: the old ones go to the trash")];
    if verb == "Copy" {
        keys.push(("r", "resume: add only what's missing (same size and date stays)"));
    }
    keys.extend([("s", "skip these"), ("esc", "cancel")]);
    for (k, d) in keys {
        lines.push(Line::from(vec![Span::styled(format!("   {k:<9}"), fg(LAVENDER).bold()), Span::styled(d.to_string(), fg(SUBTEXT))]));
    }
    let w = lines.iter().map(|l| l.width()).max().unwrap_or(40) as u16 + 4;
    let r = docked_bottom(list, main, w.max(40), lines.len() as u16 + 2);
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines).block(panel_block(PEACH).style(Style::default().bg(BASE)).title(Span::styled(format!(" {verb}: names taken "), fg(PEACH).bold()))),
        r,
    );
}

/// A copy or move refused for names the target can't hold: which (their paths, what
/// can't be seen made visible), and the ways on.
pub(super) fn draw_names(f: &mut Frame, list: Rect, main: Rect, app: &App) {
    let Mode::Names { request, bad, collect } = &app.mode else { return };
    let moving = matches!(request, crate::ops::Request::Move { .. });
    let (verb, dest) = match request {
        crate::ops::Request::Copy { dest, .. } | crate::ops::Request::Move { dest, .. } => (if moving { "Move" } else { "Copy" }, dest.clone()),
        _ => ("Copy", std::path::PathBuf::new()),
    };
    let n = bad.len();
    let fs = crate::drives::fs_type(&dest).unwrap_or_default();
    let mut lines = vec![
        Line::styled(format!(" {} ({fs}) can't hold {n} name{}:", dest.file_name().unwrap_or_default().to_string_lossy(), if n == 1 { "" } else { "s" }), fg(TEXT)),
        Line::styled(" (no : ? * \" < > | \\ or control characters, no trailing dot or space)", fg(OVERLAY0)),
        Line::raw(""),
    ];
    for p in bad.iter().take(8) {
        lines.push(Line::styled(format!("   {}", crate::ops::shown_path(p, &dest)), fg(PEACH)));
    }
    if n > 8 {
        lines.push(Line::styled(format!("   … and {} more", n - 8), fg(OVERLAY0)));
    }
    lines.push(Line::raw(""));
    let all = if n == 1 { "it".to_string() } else { format!("all {n}") };
    let mut keys: Vec<(String, String)> = Vec::new();
    if moving {
        lines.push(Line::styled(" A move can't leave out or rename (the originals would go): copy instead.", fg(SUBTEXT)));
    } else {
        keys.push(("s".into(), format!("skip {all}, copy the rest")));
        keys.push(("r".into(), format!("replace what it can't hold with _ ({all})")));
    }
    keys.push(("l".into(), format!("[{}] collect {all} (to look at later)", if *collect { "x" } else { " " })));
    keys.push(("esc".into(), "cancel: nothing copied".into()));
    for (k, d) in keys {
        lines.push(Line::from(vec![Span::styled(format!("   {k:<5}"), fg(LAVENDER).bold()), Span::styled(d, fg(SUBTEXT))]));
    }
    let w = lines.iter().map(|l| l.width()).max().unwrap_or(40) as u16 + 4;
    let r = docked_bottom(list, main, w.max(40), lines.len() as u16 + 2);
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines).block(panel_block(PEACH).style(Style::default().bg(BASE)).title(Span::styled(format!(" {verb}: names the drive can't hold "), fg(PEACH).bold()))),
        r,
    );
}

/// Zip or extract: the originals kept (Enter) or to the trash afterwards (`t`)?
pub(super) fn draw_keep_or_trash(f: &mut Frame, list: Rect, main: Rect, app: &App) {
    let Mode::KeepOrTrash { question, answers, .. } = &app.mode else { return };
    let mut lines = vec![Line::styled(format!(" {question}"), fg(TEXT)), Line::raw("")];
    for (k, d) in [("enter", answers[0].as_str()), ("t", answers[1].as_str()), ("esc", "cancel")] {
        lines.push(Line::from(vec![Span::styled(format!("   {k:<7}"), fg(LAVENDER).bold()), Span::styled(d.to_string(), fg(SUBTEXT))]));
    }
    let w = lines.iter().map(|l| l.width()).max().unwrap_or(40) as u16 + 4;
    let r = docked_bottom(list, main, w.max(40), lines.len() as u16 + 2);
    f.render_widget(Clear, r);
    f.render_widget(Paragraph::new(lines).block(panel_block(PEACH).style(Style::default().bg(BASE))), r);
}

/// Items from several folders copied or moved: keep their folders, or all into one?
/// Where the first would go either way.
pub(super) fn draw_keep_folders(f: &mut Frame, list: Rect, main: Rect, app: &App) {
    let Mode::KeepFolders { sources, dest, moving, from } = &app.mode else { return };
    let verb = if *moving { "Move" } else { "Copy" };
    let n = sources.len();
    let mut folders: Vec<&Path> = sources.iter().filter_map(|s| s.parent()).collect();
    folders.sort();
    folders.dedup();
    let dest_name = dest.file_name().map_or_else(|| dest.display().to_string(), |n| n.to_string_lossy().into_owned());
    let mut lines = vec![
        Line::styled(format!(" {n} item{} from {} folders, into {dest_name}/:", if n == 1 { "" } else { "s" }, folders.len()), fg(TEXT)),
        Line::raw(""),
    ];
    let shown = |p: &Path| {
        let s = p.strip_prefix(dest.parent().unwrap_or(dest)).unwrap_or(p).display().to_string();
        trunc(&s, 70)
    };
    if let Some(first) = sources.first() {
        let name = first.file_name().unwrap_or_default();
        let kept = crate::ops::folder_for(first, dest, Some(from)).join(name);
        lines.push(Line::from(vec![Span::styled("   f      ".to_string(), fg(LAVENDER).bold()), Span::styled("keep their folders (made as needed):".to_string(), fg(SUBTEXT))]));
        lines.push(Line::styled(format!("            {}", shown(&kept)), fg(PEACH)));
        if n > 1 {
            lines.push(Line::styled(format!("            … and {} more, each in its folder", n - 1), fg(OVERLAY0)));
        }
        lines.push(Line::from(vec![Span::styled("   enter  ".to_string(), fg(LAVENDER).bold()), Span::styled("all into one folder:".to_string(), fg(SUBTEXT))]));
        lines.push(Line::styled(format!("            {}", shown(&dest.join(name))), fg(PEACH)));
    }
    lines.push(Line::from(vec![Span::styled("   esc    ".to_string(), fg(LAVENDER).bold()), Span::styled("cancel".to_string(), fg(SUBTEXT))]));
    let w = lines.iter().map(|l| l.width()).max().unwrap_or(40) as u16 + 4;
    let r = docked_bottom(list, main, w.max(40), lines.len() as u16 + 2);
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines).block(panel_block(PEACH).style(Style::default().bg(BASE)).title(Span::styled(format!(" {verb}: keep their folders? "), fg(PEACH).bold()))),
        r,
    );
}

/// Quit asked while something runs: what runs, and the three ways on.
pub(super) fn draw_quit_busy(f: &mut Frame, list: Rect, main: Rect, app: &App) {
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
    let r = docked_bottom(list, main, w.max(44), lines.len() as u16 + 2);
    f.render_widget(Clear, r);
    f.render_widget(Paragraph::new(lines).block(panel_block(PEACH).style(Style::default().bg(BASE)).title(Span::styled(" Quit while working? ", fg(PEACH).bold()))), r);
}

pub(super) fn draw_toast(f: &mut Frame, area: Rect, app: &App) {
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

