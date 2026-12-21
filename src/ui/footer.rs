//! The footer (the keys), input lines.
use super::*;

pub(super) fn draw_footer(f: &mut Frame, area: Rect, app: &mut App) {
    f.render_widget(Block::default().style(Style::default().bg(MANTLE)), area);
    // the compare view asking about a sync
    if let Mode::Compare(c) = &app.mode
        && let Some(q) = &c.asking
    {
        let line = Line::from(vec![
            Span::styled(format!(" {} {q} ", icons().warn), fg(BASE).bg(PEACH).bold()),
            Span::styled("  y/enter", fg(LAVENDER).bold()),
            Span::styled(" yes   ", fg(OVERLAY0)),
            Span::styled("any other key", fg(LAVENDER).bold()),
            Span::styled(" cancel", fg(OVERLAY0)),
        ]);
        f.render_widget(Paragraph::new(line), area);
        return;
    }
    let confirm = match &app.mode {
        Mode::Confirm { question, request, dont_ask } => {
            Some((question, matches!(request, crate::ops::Request::Delete { .. }), dont_ask.then_some(" yes, don't ask again for folders   ")))
        }
        _ => None,
    };
    if let Some((question, red, dont_ask)) = confirm {
        let color = if red { RED } else { PEACH };
        let mut spans = vec![Span::styled(format!(" {} {question} ", icons().warn), fg(BASE).bg(color).bold()), Span::styled("  y/enter", fg(LAVENDER).bold()), Span::styled(" yes   ", fg(OVERLAY0))];
        if let Some(label) = dont_ask {
            spans.push(Span::styled("a", fg(LAVENDER).bold()));
            spans.push(Span::styled(label, fg(OVERLAY0)));
        }
        spans.push(Span::styled("any other key", fg(LAVENDER).bold()));
        spans.push(Span::styled(" cancel", fg(OVERLAY0)));
        let line = Line::from(spans);
        f.render_widget(Paragraph::new(line), area);
        return;
    }
    let mut stop_at: Option<u16> = None;
    let right: Line = if let Some(p) = &app.progress {
        // label, a bar of braille dots, percent, the item now; how to stop it
        let mut spans = vec![Span::styled(format!("⟳ {} ", p.label), fg(YELLOW))];
        if p.total > 0 {
            spans.push(Span::styled(braille_bar(p.done as f64 / p.total as f64, 10), fg(YELLOW)));
            spans.push(Span::styled(format!(" {}%", (p.done * 100 / p.total).min(100)), fg(YELLOW)));
        }
        // the time left, once there's a rate to go by; until then the item now
        let since = app.progress_clock.as_ref().filter(|((l, t), _)| *l == p.label && *t == p.total).map(|(_, at)| at.elapsed());
        if let Some(left) = since.and_then(|s| time_left(p.done, p.total, s)) {
            spans.push(Span::styled(format!(" · {left}"), fg(SUBTEXT)));
        } else if !p.current.is_empty() {
            spans.push(Span::styled(format!(" · {}", trunc(&p.current, 24)), fg(OVERLAY0)));
        }
        stop_at = Some(spans.iter().map(|s| s.width() as u16).sum::<u16>() + 2);
        spans.push(Span::raw("  "));
        spans.push(Span::styled("ctrl-c", fg(LAVENDER).bold()));
        spans.push(Span::styled(" stop ", fg(OVERLAY0)));
        Line::from(spans)
    } else if !app.undo.is_empty() {
        // how many steps back there are; just after an operation it lights up, fading
        let key = if app.cfg.vim_keys() { "u" } else { "U" };
        let n = app.undo.len();
        let count = if n > 1 { format!(" ({n})") } else { String::new() };
        let text = format!(" {key} undo{count}: {} ", trunc(&app.undo.last().map(|b| b.label.clone()).unwrap_or_default(), 30));
        Line::from(Span::styled(text, lit_style(app, Lit::Undo, OVERLAY0)))
    } else {
        Line::raw("")
    };
    let hints = mode_hints(app);
    let mut hints: Vec<(String, String)> = hints.iter().map(|(k, d)| (k.to_string(), d.to_string())).collect();
    // a prompt: its keys are in its own frame; here only those that didn't fit there
    if let Mode::Input { kind, .. } = &app.mode {
        hints = fit_prompt_keys(*kind, prompt_room(app)).1.into_iter().map(|(k, d)| (k.to_string(), d.to_string())).collect();
    }
    // the jump list: what the focused row has of its own (a bookmark goes, a drive ejects)
    if matches!(app.mode, Mode::History(_)) {
        let own = match app.jump_focused().map(|r| r.kind) {
            Some(crate::app::JumpKind::Bookmark(_)) => Some(("del", "unbookmark")),
            Some(crate::app::JumpKind::Drive) if app.drives.iter().any(|d| !d.internal && app.jump_focused().is_some_and(|r| r.path == d.root)) => Some(("ctrl-e", "eject")),
            _ => None,
        };
        if let Some((k, d)) = own {
            let at = hints.iter().position(|(k, _)| k == "esc").unwrap_or(hints.len());
            hints.insert(at, (k.into(), d.into()));
        }
    }
    // keys = "vim": / filters, h and l move, commands without Shift
    if app.cfg.vim_keys() && matches!(app.mode, Mode::Normal) && !app.filtering {
        for (k, _) in hints.iter_mut() {
            *k = match k.as_str() {
                "←" => "h ←".into(),
                "→" => "l →".into(),
                "↑↓" => "jk".into(),
                _ => vim_label(k, app.cfg.direct_keys()),
            };
        }
    }
    // two panels: M and C go to the other list, Tab switches
    if app.panel.is_some() && matches!(app.mode, Mode::Normal) && app.filter.is_empty() && !app.reading {
        // (a selection made elsewhere comes here)
        // (a long name shortened in the middle: the hint names where, the panel shows it whole)
        let to = if app.selection_elsewhere() { "here".to_string() } else { format!("→ {}", trunc_middle(&app.panel_name(), 16)) };
        let (m, c) = if app.cfg.direct_keys() { ("m", "c") } else { ("M", "C") };
        hints.retain(|(k, _)| !k.eq_ignore_ascii_case("M") && !k.eq_ignore_ascii_case("C") && k != "tab");
        // (the other hints of the moment after these, as room allows)
        hints.retain(|(k, _)| k != "type" && !k.starts_with('→') && !k.starts_with("l "));
        hints.splice(0..0, [(m.into(), format!("move {to}")), (c.into(), format!("copy {to}")), ("tab".into(), "switch".into())]);
    }
    let room = (area.width as usize).saturating_sub(right.width() + 1);
    let mut spans = vec![Span::raw(" ")];
    let mut used = 1;
    for (k, d) in &hints {
        let (key, desc) = (Span::styled(k.clone(), fg(LAVENDER).bold()), Span::styled(format!(" {d}  "), fg(OVERLAY0)));
        let wid = key.width() + desc.width();
        if used + wid > room {
            break;
        }
        used += wid;
        spans.push(key);
        spans.push(desc);
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
    let w = right.width() as u16;
    app.hits.stop = Rect::default();
    if w > 0 && w < area.width {
        let r = Rect { x: area.x + area.width - w, width: w, ..area };
        if let Some(at) = stop_at {
            // "ctrl-c stop" is clickable
            app.hits.stop = Rect { x: r.x + at, width: w.saturating_sub(at), ..r };
        }
        f.render_widget(Paragraph::new(right).style(Style::default().bg(MANTLE)), r);
    }
}

/// A progress bar of braille dots: two steps per cell, the rest as a faint track.
/// How long a running operation still takes, at its rate so far: `~20 min`; None
/// in its first seconds (no rate yet) or without a total.
pub fn time_left(done: u64, total: u64, elapsed: std::time::Duration) -> Option<String> {
    if done == 0 || total <= done || elapsed < std::time::Duration::from_secs(3) {
        return None;
    }
    let secs = elapsed.as_secs_f64() * (total - done) as f64 / done as f64;
    Some(match secs as u64 {
        0..10 => "a few s left".to_string(),
        s @ 10..60 => format!("~{} s left", s.div_ceil(5) * 5),
        s @ 60..3600 => format!("~{} min left", s.div_ceil(60)),
        s => format!("~{} h {} min left", s / 3600, (s % 3600).div_ceil(60).min(59)),
    })
}

pub fn braille_bar(share: f64, cells: usize) -> String {
    let steps = (share.clamp(0.0, 1.0) * (cells * 2) as f64).round() as usize;
    (0..cells)
        .map(|i| match steps.saturating_sub(i * 2) {
            0 => '⣀',
            1 => '⡇',
            _ => '⣿',
        })
        .collect()
}

/// A key as the help and the footer show it with keys = "vim": the Shift commands
/// without Shift (`.` for hidden files, `G` is the last row there), but those that change
/// files with it (D M C R N T; `direct`, keys = "vim-direct": without), / filters.
pub fn vim_label(k: &str, direct: bool) -> String {
    let shifted = |t: &str| !direct && crate::keymap::ACTIONS.iter().any(|a| a.key == t && crate::keymap::direct_key(a.name).is_some());
    match k {
        "type" => return "/".into(),
        "/  ctrl-f" => return "ctrl-f".into(),
        "← →" => return "h l  ← →".into(),
        "↑↓ PgUp PgDn" => return "j k ↑↓  ctrl-d u".into(),
        "Home End" => return "gg G  Home End".into(),
        "shift-↑↓" => return "J K  shift-↑↓".into(),
        "alt-← →" => return "H L  alt-h l".into(),
        "-  (vim)" => return "-".into(),
        _ => {}
    }
    let parts: Vec<String> = k
        .split("  ")
        .map(|part| {
            part.split(' ')
                .filter_map(|t| match t {
                    "G" => None,
                    "H" => Some(".".to_string()),
                    "J" | "K" => Some(t.to_string()),
                    t if shifted(t) => Some(t.to_string()),
                    t if t.len() == 1 && t.as_bytes()[0].is_ascii_uppercase() => Some(t.to_ascii_lowercase()),
                    t => Some(t.to_string()),
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|p| !p.is_empty())
        .collect();
    parts.join("  ")
}

/// Text with a block cursor.
pub(super) fn input_line(inp: &crate::input::TextInput, width: usize) -> Line<'static> {
    let text: Vec<char> = inp.chars.clone();
    // scroll so the cursor stays visible
    let start = inp.cursor.saturating_sub(width.saturating_sub(2));
    // a selection: on a lighter ground (typing replaces it), the cursor after it
    if let Some((a, b)) = inp.selected {
        let part = |r: std::ops::Range<usize>| -> String { text.get(r.start.max(start)..r.end.max(start)).map(|c| c.iter().collect()).unwrap_or_default() };
        return Line::from(vec![
            Span::styled(part(0..a), fg(TEXT)),
            Span::styled(part(a..b), Style::default().fg(TEXT).bg(blend(LAVENDER, BASE, 0.35))),
            Span::styled(part(b..text.len()), fg(TEXT)),
            Span::styled(" ", Style::default().fg(BASE).bg(LAVENDER)),
        ]);
    }
    let mut spans = Vec::new();
    let before: String = text[start..inp.cursor].iter().collect();
    spans.push(Span::styled(before, fg(TEXT)));
    let at = text.get(inp.cursor).map(|c| c.to_string()).unwrap_or_else(|| " ".into());
    spans.push(Span::styled(at, Style::default().fg(BASE).bg(LAVENDER)));
    let after: String = text.get(inp.cursor + 1..).map(|r| r.iter().collect()).unwrap_or_default();
    spans.push(Span::styled(after, fg(TEXT)));
    Line::from(spans)
}

/// The focused row of the list while it is in view (renaming in a search's results: none).
fn rename_row(app: &App) -> Option<Rect> {
    let l = app.hits.list;
    if app.parked_search.is_some() || app.search().is_some() || app.cursor < app.hits.list_offset {
        return None;
    }
    let dy = (app.cursor - app.hits.list_offset) as u16;
    (dy < l.height && l.width > 8).then(|| Rect { y: l.y + dy, height: 1, ..l })
}

/// Rename in the row: the mark and the icon as in the list, then the name being edited on
/// a lighter ground to the row's end.
fn draw_rename_in_row(f: &mut Frame, row: Rect, input: &crate::input::TextInput, app: &App) {
    let icon = app.focused().map(|e| crate::theme::file_icon(&e.name, e.kind)).unwrap_or("");
    let lead = 1 + icon.width() as u16 + 1;
    f.render_widget(Clear, row);
    let ground = Style::default().bg(SURFACE0);
    f.render_widget(Paragraph::new(Line::from(vec![Span::styled("▌", fg(LAVENDER)), Span::styled(format!("{icon} "), fg(LAVENDER))])), row);
    let edit = Rect { x: row.x + lead.min(row.width), width: row.width.saturating_sub(lead + 1), ..row };
    f.render_widget(Paragraph::new(input_line(input, edit.width.saturating_sub(1) as usize)).style(ground), edit);
}

/// A prompt's keys: the key, its label, a shorter one, and how much it matters (3: it
/// decides what happens, always shown; less: dropped first when there's no room).
fn prompt_keys(kind: InputKind) -> &'static [(&'static str, &'static str, &'static str, u8)] {
    match kind {
        InputKind::Zip => &[("enter", "keep originals", "keep", 3), ("ctrl-t", "trash originals", "trash", 3), ("→", "edit path", "edit", 1), ("tab", "complete", "complete", 0), ("esc", "cancel", "cancel", 3)],
        InputKind::Rename => &[("enter", "rename", "rename", 3), ("esc", "cancel", "cancel", 3), ("ctrl-u", "clear", "clear", 0)],
        _ => &[("enter", "ok", "ok", 3), ("esc", "cancel", "cancel", 3), ("tab", "complete", "complete", 1), ("ctrl-u", "clear", "clear", 0)],
    }
}

/// The room for keys in the frame of the prompt now open: it spans the list (renaming in
/// its row: no frame, none).
fn prompt_room(app: &App) -> usize {
    match &app.mode {
        Mode::Input { kind: InputKind::Rename, .. } if rename_row(app).is_some() => 0,
        _ => (app.hits.list.width as usize + 2).saturating_sub(6),
    }
}

/// A prompt's keys in `room` columns: the least important dropped first, then the
/// labels shortened; those that decide what happens always stay. (Those shown, as
/// `key label`; those left out, with their full labels, for the footer.)
/// Key hints: the key and its label.
type Hints = Vec<(&'static str, &'static str)>;

fn fit_prompt_keys(kind: InputKind, room: usize) -> (Hints, Hints) {
    let keys = prompt_keys(kind);
    let width = |v: &[(&str, &str)]| v.iter().map(|(k, d)| k.width() + 1 + d.width()).sum::<usize>() + 3 * v.len().saturating_sub(1);
    let mut on: Vec<bool> = vec![true; keys.len()];
    let mut short = false;
    loop {
        let shown: Vec<(&str, &str)> = keys.iter().zip(&on).filter(|(_, o)| **o).map(|(k, _)| (k.0, if short { k.2 } else { k.1 })).collect();
        if width(&shown) <= room || (short && !keys.iter().zip(&on).any(|(k, o)| *o && k.3 < 3)) {
            if room == 0 {
                break;
            }
            let rest = keys.iter().zip(&on).filter(|(_, o)| !**o).map(|(k, _)| (k.0, k.1)).collect();
            return (shown, rest);
        }
        // the least important left (the last of them), unless only the decisive are left:
        // then shorter labels; then (short) the rest too
        match keys.iter().zip(&on).enumerate().filter(|(_, (k, o))| **o && k.3 < 2).min_by_key(|(i, (k, _))| (k.3, usize::MAX - i)) {
            Some((i, _)) => on[i] = false,
            None if !short => short = true,
            None => match keys.iter().zip(&on).enumerate().filter(|(_, (k, o))| **o && k.3 < 3).min_by_key(|(i, (k, _))| (k.3, usize::MAX - i)) {
                Some((i, _)) => on[i] = false,
                None => unreachable!(),
            },
        }
    }
    (Vec::new(), keys.iter().map(|k| (k.0, k.1)).collect())
}

pub(super) fn draw_input(f: &mut Frame, area: Rect, app: &App) {
    let Mode::Input { kind, input, target } = &app.mode else { return };
    let title = match kind {
        InputKind::NewFolder => "New folder (a/b makes nested folders)".to_string(),
        InputKind::GroupFolder => {
            let n = app.selection.len();
            format!("New folder for the {} selected, moved into it (no selection: an empty one)", if n == 1 { "1 item".to_string() } else { format!("{n} items") })
        }
        InputKind::JumpFolder => format!("New folder in {}", target.as_ref().map(|p| crate::ui::tilde(p)).unwrap_or_default()),
        InputKind::NewFile => "New file".to_string(),
        InputKind::Rename => format!("Rename {}", target.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        InputKind::GoTo => "Go to (tab completes)".to_string(),
        InputKind::Duplicate => format!("Duplicate {} as", target.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        InputKind::Zip => format!("Zip {} into one new zip", match app.targets().as_slice() { [p] => p.file_name().unwrap_or_default().to_string_lossy().into_owned(), v => format!("{} items", v.len()) }),
        InputKind::BookmarkName => format!("Name the bookmark {} (empty: the folder's name)", target.as_ref().map(|p| crate::ui::tilde(p)).unwrap_or_default()),
    };
    // rename: in the focused row itself, where the name is (the list around it stays)
    if *kind == InputKind::Rename
        && let Some(row) = rename_row(app)
    {
        return draw_rename_in_row(f, row, input, app);
    }
    // others (and rename out of view): docked across the list, at its top or its bottom,
    // whichever is away from the cursor (the focused row stays in view)
    let h = 3.min(area.height);
    let cursor_y = app.hits.list.y + app.cursor.saturating_sub(app.hits.list_offset) as u16;
    let at_bottom = cursor_y < area.y + area.height / 2;
    let r = if at_bottom { Rect { y: area.bottom() - h, height: h, ..area } } else { Rect { height: h, ..area } };
    f.render_widget(Clear, r);
    let mut head = vec![Span::styled(format!(" {title} "), fg(BLUE).bold())];
    // a zip: where it would go, checked as you type (Enter refuses what's said in red or peach)
    if *kind == InputKind::Zip {
        let (note, c) = match app.zip_path(&input.text()) {
            Err(e) => (e, RED),
            Ok(to) => {
                let dir = to.parent().map(Path::to_path_buf).unwrap_or_default();
                if crate::drives::read_only(&dir) {
                    ("read-only: Enter can't write here".to_string(), PEACH)
                } else if let Some(t) = target.as_ref().filter(|t| **t != dir && crate::drives::read_only(t)) {
                    (format!("{} is read-only: here instead", t.file_name().unwrap_or_default().to_string_lossy()), OVERLAY0)
                } else if crate::ops::exists(&to) {
                    (format!("{} exists already", to.file_name().unwrap_or_default().to_string_lossy()), PEACH)
                } else {
                    (String::new(), OVERLAY0)
                }
            }
        };
        if !note.is_empty() {
            head.push(Span::styled(format!("{note} "), fg(c)));
        }
    }
    let mut block = panel_block(LAVENDER).style(Style::default().bg(MANTLE)).title(Line::from(head));
    // its keys in the lower frame, as many as fit (the rest are in the footer)
    let (keys, _) = fit_prompt_keys(*kind, prompt_room(app));
    if !keys.is_empty() {
        let mut spans = vec![Span::raw(" ")];
        for (i, (k, d)) in keys.iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled(" · ", fg(OVERLAY0)));
            }
            spans.push(Span::styled(k.to_string(), fg(LAVENDER).bold()));
            spans.push(Span::styled(format!(" {d}"), fg(SUBTEXT)));
        }
        spans.push(Span::raw(" "));
        block = block.title_bottom(Line::from(spans).left_aligned());
    }
    let inner = block.inner(r);
    f.render_widget(block, r);
    f.render_widget(Paragraph::new(input_line(input, inner.width as usize)), Rect { x: inner.x + 1, width: inner.width.saturating_sub(2), ..inner });
}

/// The colors of the rename dialog: the same in the inputs, the legend and the preview.
pub(super) fn seg_color(seg: crate::rename::Seg) -> Color {
    use crate::rename::Seg;
    match seg {
        Seg::Kept => TEXT,
        Seg::Name => GREEN,
        Seg::Number => SAPPHIRE,
        Seg::Literal => YELLOW,
        Seg::Group => MAUVE,
        Seg::Ext => blend(TEXT, BASE, 0.8),
        Seg::Time => PEACH,
        Seg::Place => TEAL,
    }
}

/// Matched text in the old names (and the Match input).
pub(super) const MATCH_COLOR: Color = PEACH;

/// An input with a color per character, the cursor shown when `cursor` is set.
pub(super) fn colored_input(chars: &[char], styles: &[Style], cursor: Option<usize>, width: usize) -> Line<'static> {
    let at = cursor.unwrap_or(0);
    let start = at.saturating_sub(width.saturating_sub(2));
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (i, c) in chars.iter().enumerate().skip(start) {
        let style = if Some(i) == cursor { Style::default().fg(BASE).bg(LAVENDER) } else { styles.get(i).copied().unwrap_or(fg(TEXT)) };
        spans.push(Span::styled(c.to_string(), style));
    }
    if cursor.is_some_and(|c| c >= chars.len()) {
        spans.push(Span::styled(" ", Style::default().fg(BASE).bg(LAVENDER)));
    }
    Line::from(spans)
}

/// Pieces of text in `width` columns, cut with "…".
pub(super) fn fit_parts(parts: Vec<(String, Style)>, width: usize) -> Vec<Span<'static>> {
    let total: usize = parts.iter().map(|p| p.0.width()).sum();
    let mut out = Vec::new();
    if total <= width {
        return parts.into_iter().map(|(t, st)| Span::styled(t, st)).collect();
    }
    let mut room = width.saturating_sub(1);
    for (t, st) in parts {
        if room == 0 {
            break;
        }
        let mut piece = String::new();
        for c in t.chars() {
            let w = c.to_string().width();
            if w > room {
                room = 0;
                break;
            }
            room -= w;
            piece.push(c);
        }
        out.push(Span::styled(piece, st));
    }
    out.push(Span::styled("…", fg(OVERLAY0)));
    out
}

/// The footer's keys for what is open now (a mode, a dialog, the list); the command
/// panel shows them first when F1 opens it from a mode.
pub(crate) fn mode_hints(app: &App) -> &'static [(&'static str, &'static str)] {
    let sending = matches!(&app.mode, Mode::History(h) if h.send.as_ref().is_some_and(|s| s.moving)) as u8 + matches!(&app.mode, Mode::History(h) if h.send.is_some()) as u8;
    // (inside a folder gone into digits filter)
    let drilled = matches!(&app.mode, Mode::History(h) if !h.drill.is_empty());
    let jump = if let Mode::History(h) = &app.mode { Some(crate::app::is_typed_path(&h.filter)) } else { None };
    if jump == Some(true) {
        &[(".. ~/ /", "a path"), ("tab", "complete"), ("↑↓", "look"), ("enter", "go"), ("ctrl-→", "other list"), ("esc", "clear")]
    } else if sending == 2 && drilled {
        &[("type", "filter"), ("↑↓", "look"), ("→ ←", "into / out"), ("f7", "new folder"), ("enter", "move here"), ("esc", "cancel")]
    } else if sending == 1 && drilled {
        &[("type", "filter"), ("↑↓", "look"), ("→ ←", "into / out"), ("f7", "new folder"), ("enter", "copy here"), ("esc", "cancel")]
    } else if drilled {
        &[("type", "filter"), ("↑↓", "look"), ("enter", "stay"), ("→ ←", "into / out"), ("ctrl-→", "other list"), ("f7", "new folder"), ("esc", "back")]
    } else if sending == 2 {
        &[("type", "filter"), ("1-9", "move there"), ("↑↓", "look"), ("→ ←", "into / out"), ("f7", "new folder"), ("enter", "move here"), ("esc", "cancel")]
    } else if sending == 1 {
        &[("type", "filter"), ("1-9", "copy there"), ("↑↓", "look"), ("→ ←", "into / out"), ("f7", "new folder"), ("enter", "copy here"), ("esc", "cancel")]
    } else if jump.is_some() {
        &[("type", "filter"), ("1-9", "go"), ("↑↓", "look"), ("enter", "stay"), ("→ ←", "into / out"), ("ctrl-→", "other list"), ("f7", "new folder"), ("ins", "bookmark"), ("⇧1-9", "number"), ("⇧↑↓", "reorder"), ("esc", "back")]
    } else if app.reading && matches!(app.mode, Mode::Normal | Mode::Search(_)) {
        // what ↑↓ do depends on what's shown: scroll text, turn pages, seek in a video
        match app.preview.as_ref().and_then(|p| p.pages.map(|_| crate::theme::kind_of(&p.path.to_string_lossy(), false))) {
            Some(crate::theme::Kind::Video) => &[("↑↓ pgup pgdn", "seek"), ("⇧↑↓", "other file"), ("←", "back to the list"), ("enter", "open")],
            Some(_) => &[("↑↓ pgup pgdn", "turn pages"), ("⇧↑↓", "other file"), ("←", "back to the list"), ("enter", "open")],
            None if app.cfg.external_editor() => &[("↑↓ pgup pgdn", "scroll"), ("⇧↑↓", "other file"), ("→ E", "$EDITOR"), ("alt-z", "wrap"), ("←", "back to the list"), ("enter", "open")],
            None => &[("↑↓ pgup pgdn", "scroll"), ("⇧↑↓", "other file"), ("→", "edit"), ("E", "$EDITOR"), ("alt-z", "wrap"), ("←", "back to the list"), ("enter", "open")],
        }
    } else if let Mode::Compare(_) = app.mode {
        match &app.mode {
            Mode::Compare(c) if c.reading => &[("↑↓ pgup pgdn", "scroll"), ("⇧↑↓", "other pair"), ("w", "wrap"), ("← esc", "back to the list")],
            Mode::Compare(c) if c.other_half().is_some() => &[("↑↓", "move"), ("tab", "other half"), ("→", "differences"), ("space a", "choose"), ("< >", "direction"), ("c", "sync"), ("f", "filter"), ("[ ]", "one way"), ("b", "content / quick"), ("F5", "again"), ("ctrl-x", "swap"), ("esc", "back")],
            _ => &[("↑↓", "move"), ("→", "differences"), ("space a", "choose"), ("< >", "direction"), ("c", "sync"), ("f", "filter"), ("[ ]", "one way"), ("b", "content / quick"), ("F5", "again"), ("w", "wrap"), ("ctrl-x", "swap"), ("esc", "back")],
        }
    } else if let Mode::Edit(_) = app.mode {
        &[("ctrl-s", "save"), ("esc", "done"), ("⇧↑↓ alt-⇧←→ ctrl-l", "select"), ("ctrl-c/x/v", "copy"), ("ctrl-z/y", "undo/redo"), ("ctrl-f", "find"), ("alt-↑↓", "move line"), ("alt-z", "wrap")]
    } else if let Mode::Search(_) = app.mode {
        &[("type", "search"), ("tab", "names/inside files"), ("ctrl-f", "fuzzy"), ("ctrl-r", "regex"), ("↑↓", "move"), ("enter", "open"), ("spc", "select"), ("esc", "go there"), (":", "commands"), ("bksp", "back")]
    } else if let Mode::MultiRename(_) = app.mode {
        &[("enter", "rename"), ("tab ↑↓", "field"), ("ctrl-↑↓", "earlier"), ("spc", "leave out (in the names)"), ("pgup pgdn", "scroll"), ("alt-i", "case"), ("alt-r", "regex"), ("ctrl-e", "$EDITOR"), ("esc", "cancel")]
    } else if let Mode::Command = app.mode {
        if app.cmd.running() {
            &[("ctrl-c", "stop"), ("pgup pgdn", "scroll"), ("alt-z", "wrap"), ("alt-enter", "in the terminal"), ("esc", "back to the list")]
        } else if matches!(&app.mode_parked, Some((m, _)) if matches!(**m, Mode::Search(_))) {
            // opened from the search: Esc goes back to it
            &[("enter", "run"), ("tab", "complete"), ("↑↓", "choose"), ("esc", "back to the search")]
        } else if app.cmd_list_shown() && (app.cmd.listing || !app.cmd_matches().is_empty()) {
            &[("enter", "run"), ("tab", "complete"), ("↑↓", "choose"), ("!", "shell command"), ("esc", "back to the list")]
        } else if app.cmd_list_shown() {
            &[("enter", "run"), ("↑↓", "history"), ("!", "shell command"), ("esc", "back to the list")]
        } else {
            &[("enter", "run here"), ("alt-enter", "in the terminal"), ("↑↓", "history"), ("pgup pgdn", "scroll"), ("alt-z", "wrap"), ("esc", "back to the list")]
        }
    } else if let Mode::Input { kind: InputKind::Rename, .. } = app.mode {
        &[("enter", "rename"), ("esc", "cancel"), ("ctrl-u", "clear")]
    } else if let Mode::Input { kind: InputKind::Zip, .. } = app.mode {
        &[("enter", "keep originals"), ("ctrl-t", "trash originals"), ("→", "edit path"), ("tab", "complete"), ("esc", "cancel")]
    } else if let Mode::Input { .. } = app.mode {
        &[("enter", "ok"), ("esc", "cancel"), ("tab", "complete"), ("ctrl-u", "clear")]
    } else if let Mode::KeepOrTrash { .. } = app.mode {
        &[("enter", "keep"), ("t", "trash"), ("esc", "cancel")]
    } else if let Mode::KeepFolders { .. } = app.mode {
        &[("f", "keep their folders"), ("enter", "all into one folder"), ("esc", "cancel")]
    } else if let Mode::Names { request, .. } = &app.mode {
        if matches!(request, crate::ops::Request::Move { .. }) { &[("l", "collect"), ("esc", "cancel")] } else { &[("s", "skip"), ("r", "replace with _"), ("l", "collect"), ("esc", "cancel")] }
    } else if let Mode::Conflict { .. } = app.mode {
        &[("k/enter", "keep both"), ("o", "overwrite"), ("s", "skip"), ("esc", "cancel")]
    } else if app.filtering {
        &[("type", "filter"), ("↑↓", "matches"), ("enter →", "open"), ("esc", "clear"), ("bksp", "delete")]
    } else if !app.filter.is_empty() {
        &[("type", "filter"), ("↑↓", "matches"), ("enter", "open"), ("spc", "select"), ("esc", "clear filter")]
    // the list: a few hints for the moment, the rest is in the command panel (`:`)
    } else if app.collection.is_some() && app.selection_here() {
        // in the collection, its rows selected: out of it, or to the trash
        &[("X", "uncollect"), ("tab", "two panels"), ("D", "trash"), ("esc", "clear selection"), (":", "commands")]
    } else if app.selection_here() {
        // everything selected is here: two panels to move it elsewhere
        &[("tab", "two panels"), ("D", "trash"), ("esc", "clear selection"), (":", "commands")]
    } else if app.collection.is_some() && !app.selection.is_empty() {
        // (into a collection nothing moves: the paths are added)
        &[("C", "add here"), ("esc", "clear selection"), (":", "commands")]
    } else if !app.selection.is_empty() {
        &[("M", "move here"), ("C", "copy here"), ("esc", "clear selection"), (":", "commands")]
    } else if app.collection.is_some() {
        &[("type", "filter"), ("X", "uncollect"), ("tab", "two panels"), (":", "commands")]
    } else {
        &[("type", "filter"), ("→", "enter/read"), ("tab", "two panels"), (":", "commands")]
    }
}
