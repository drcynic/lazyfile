//! Renaming several, conflicts, quitting while busy, toasts, the help.
use super::*;

pub(super) fn draw_multi_rename(f: &mut Frame, area: Rect, app: &mut App) {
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
    // clickable rows: the fields (0-3), keep extension (10), regex (11), plain letters (12)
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
    clickable.push((row(lines.len()), 12));
    lines.push(Line::from(vec![Span::styled(format!("{} ", check(d.plain)), fg(LAVENDER)), Span::styled("plain letters (ó → o)  ", fg(SUBTEXT)), Span::styled("alt-a", fg(OVERLAY0))]));
    lines.push(Line::raw(""));
    let key = |k: &str, t: &str| vec![Span::styled(k.to_string(), fg(LAVENDER).bold()), Span::styled(format!(" {t}  "), fg(OVERLAY0))];
    let mut keys = key("enter", "rename");
    keys.extend(key("tab", "next field"));
    keys.extend(key("esc", "cancel"));
    lines.push(Line::from(keys));
    lines.push(Line::from(key("ctrl-e", "edit all names as text in $EDITOR")));
    lines.push(Line::from(key("↑↓", "in Rename to: renames used before, presets")));
    f.render_widget(Paragraph::new(lines), left);
    f.render_widget(Paragraph::new(vec![Line::styled("│", fg(SURFACE1)); cols[1].height as usize]), cols[1]);

    // right: every item, old name (muted, matches marked) beside the new one; scrolls
    let right = Rect { x: cols[2].x + 1, width: cols[2].width.saturating_sub(2), ..cols[2] };
    let half = (right.width as usize).saturating_sub(3) / 2;
    let rows = (right.height as usize).saturating_sub(1);
    d.scroll = d.scroll.min(d.items.len().saturating_sub(rows));
    // the rows shown (final once the background pass is done)
    let (preview, total, _final) = d.preview_rows(d.scroll, rows);
    let reading = d.reading_dates();
    let mut out = vec![Line::from(vec![
        Span::styled(format!("{:<half$}   ", "Old"), fg(OVERLAY0)),
        Span::styled("New", fg(OVERLAY0)),
        Span::styled(if reading { "  reading dates…" } else { "" }, fg(PEACH).italic()),
    ])];
    for (p, applied, problem) in preview.iter() {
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
    scrollbar(f, Rect { y: body.y, height: body.height, ..r }, total, rows, d.scroll, LAVENDER);
    app.hits.rename_preview = body;
    app.hits.rename_fields = clickable;
}

pub(super) fn draw_conflict(f: &mut Frame, area: Rect, app: &App) {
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
pub(super) fn draw_quit_busy(f: &mut Frame, area: Rect, app: &App) {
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
    ("ctrl-g", "Drag the files into other apps (a small window)"),
    ("ctrl-c", "… while copying: cancel"),
    (":duplicate", "A copy beside it, under a new name"),
    (":zip  :unzip", "Folders into zips beside them (checked), and back"),
    (":compare", "Two panels: compare their folders (f, b, F5, esc)"),
    ("", "Two panels"),
    ("tab", "Two panels: the focused folder beside this list"),
    ("tab", "With two: switch lists (the other one becomes active)"),
    ("ctrl-← →", "On a folder: the other list, on that side"),
    ("ctrl-← →", "On a file: the other list on that side"),
    ("ctrl-x", "Swap sides (the active list stays active)"),
    ("esc", "Back to one panel"),
    ("", "Spaces (folders you work in, 1–9) and drives"),
    ("⇧tab", "The spaces picker"),
    ("⇧tab  1…9", "Go to space 1…9 (where you were in it)"),
    ("⇧tab  m/c 1…9", "Move / copy the selection into space 1…9"),
    ("⇧tab  →", "Open the space or drive as the other list"),
    ("⇧tab  p  x  u", "Pin / remove the space / undo"),
    ("⇧tab  ⇧↑↓ J K", "Move the space up / down"),
    ("⇧tab  e", "Eject the drive under the cursor"),
    ("shift-1…9", "Go to space 1…9 (again: its root)"),
    ("ctrl/alt-shift-1…9", "Send the selection into space 1…9"),
    ("W", "The focused folder (or this) a space; on one: pin"),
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

pub(super) fn draw_help(f: &mut Frame, area: Rect, vim: bool, direct: bool, bound: &[(String, &'static str)]) {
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
        .map(|&(k, d)| (if vim && !k.is_empty() { vim_label(k, direct) } else { k.to_string() }, d))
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
