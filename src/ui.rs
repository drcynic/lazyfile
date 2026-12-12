//! Rendering.
use crate::app::*;
use crate::dates;
use crate::listing::human_size;
use crate::theme::*;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use std::path::Path;
use std::time::SystemTime;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub fn fg(c: Color) -> Style {
    Style::default().fg(c)
}

/// Cut `s` to `max` columns, with "…" when cut.
pub fn trunc(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0;
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

/// Cut `s` to `max` columns in the middle ("long…name.txt"), keeping the extension visible.
pub fn trunc_middle(s: &str, max: usize) -> String {
    if s.width() <= max || max < 6 {
        return trunc(s, max);
    }
    let chars: Vec<char> = s.chars().collect();
    let tail_n = (max / 3).max(4);
    let tail: String = chars[chars.len().saturating_sub(tail_n)..].iter().collect();
    let head = trunc(&chars[..chars.len() - tail_n].iter().collect::<String>(), max - tail.width());
    format!("{head}{tail}")
}

pub fn panel_block(color: Color) -> Block<'static> {
    Block::bordered().border_type(BorderType::Rounded).border_style(fg(color))
}

/// Right-aligned "┤ text ├" segments for a border.
pub fn segs(parts: &[(String, Color)], border: Color) -> Line<'static> {
    let mut spans = Vec::new();
    for (t, c) in parts {
        spans.push(Span::styled("┤ ", fg(border)));
        spans.push(Span::styled(t.clone(), fg(*c)));
        spans.push(Span::styled(" ├", fg(border)));
    }
    Line::from(spans).right_aligned()
}

/// `~/…` for paths in the home folder.
pub fn tilde(p: &Path) -> String {
    if let Some(h) = dirs::home_dir()
        && let Ok(rest) = p.strip_prefix(&h)
    {
        return if rest.as_os_str().is_empty() { "~".into() } else { format!("~/{}", rest.display()) };
    }
    p.display().to_string()
}

pub fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h }
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    app.image_slot = None;
    f.render_widget(Block::default().style(Style::default().bg(BASE).fg(TEXT)), area);
    let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(area);
    let (main, footer) = (rows[0], rows[1]);
    let show_preview = main.width >= 100;
    let side = (main.width / 5).clamp(22, 34);
    let cols = if show_preview {
        let preview = main.width as u32 * 30 / 100 + 6;
        Layout::horizontal([Constraint::Length(side), Constraint::Min(40), Constraint::Length(preview as u16)]).split(main)
    } else {
        Layout::horizontal([Constraint::Length(side), Constraint::Min(30)]).split(main)
    };
    app.hits.path.clear();
    app.hits.spaces.clear();
    draw_sidebar(f, cols[0], app);
    if matches!(app.mode, Mode::Search(_)) {
        draw_search(f, cols[1], app);
    } else {
        draw_list(f, cols[1], app);
    }
    if show_preview {
        draw_preview(f, cols[2], app);
    }
    draw_footer(f, footer, app);
    match &app.mode {
        Mode::Input { .. } => draw_input(f, if show_preview { cols[1] } else { main }, app),
        Mode::Conflict { .. } => draw_conflict(f, main, app),
        Mode::MultiRename(_) => draw_multi_rename(f, main, app),
        _ => {}
    }
    draw_toast(f, main, app);
    if app.help {
        draw_help(f, area);
    }
    // a directly placed image would cover popups
    if app.help || !matches!(app.mode, Mode::Normal | Mode::Search(_)) {
        app.image_slot = None;
    }
}

// ----- left: path -----

fn draw_sidebar(f: &mut Frame, area: Rect, app: &mut App) {
    let ic = icons();
    let inner = Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area };
    let header = Line::from(vec![
        Span::styled(format!("{} ", ic.app), fg(BLUE)),
        Span::styled("lazyfile", fg(BLUE).bold()),
        Span::styled(format!(" {}", crate::VERSION), fg(SURFACE1)),
    ]);
    f.render_widget(Paragraph::new(header), Rect { height: 1, ..inner });
    let body = Rect { y: inner.y + 2, height: inner.height.saturating_sub(2), ..inner };
    // spaces on top, then the path
    let used = app.spaces.used().len() as u16;
    let spaces_h = (used.max(2) + 1).min(body.height / 2);
    draw_spaces(f, Rect { height: spaces_h, ..body }, app);
    let py = body.y + spaces_h + 1;
    if py < body.y + body.height {
        draw_path(f, Rect { y: py, height: body.y + body.height - py, ..body }, app);
    }
}

fn draw_spaces(f: &mut Frame, area: Rect, app: &mut App) {
    if area.height < 2 {
        return;
    }
    let picking = match &app.mode {
        Mode::Spaces { cursor, then } => Some((*cursor, *then)),
        _ => None,
    };
    let title = match picking {
        Some((_, Some('m'))) => Line::from(vec![Span::styled("Move to space… ", fg(PEACH).bold()), Span::styled("1-9", fg(LAVENDER).bold())]),
        Some((_, Some(_))) => Line::from(vec![Span::styled("Copy to space… ", fg(PEACH).bold()), Span::styled("1-9", fg(LAVENDER).bold())]),
        Some(_) => Line::from(vec![Span::styled("Spaces ", fg(PEACH).bold()), Span::styled("1-9 go · m/c move/copy · p pin · x remove", fg(OVERLAY0))]),
        None => section_title("Spaces", area.width, None),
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
        let (kf, kb) = if under_cursor {
            (BASE, PEACH)
        } else if is_active {
            (BASE, LAVENDER)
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
        lines.push(line);
        app.hits.spaces.push((Rect { x: area.x, y, width: area.width, height: 1 }, i));
    }
    f.render_widget(Paragraph::new(lines), area);
}

/// Cut from the start: "…/dev/project".
pub fn trunc_start(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut out: Vec<char> = Vec::new();
    let mut w = 1;
    for &c in chars.iter().rev() {
        let cw = c.width().unwrap_or(0);
        if w + cw > max {
            break;
        }
        out.push(c);
        w += cw;
    }
    out.reverse();
    format!("…{}", out.into_iter().collect::<String>())
}

fn section_title(name: &str, width: u16, count: Option<usize>) -> Line<'static> {
    let right = count.map(|c| format!(" {c}")).unwrap_or_default();
    let rule = (width as usize).saturating_sub(name.width() + right.width() + 1);
    Line::from(vec![
        Span::styled(name.to_string(), fg(BLUE)),
        Span::styled(format!(" {}", "─".repeat(rule)), fg(SURFACE1)),
        Span::styled(right, fg(OVERLAY0)),
    ])
}

fn draw_path(f: &mut Frame, area: Rect, app: &mut App) {
    if area.height < 2 {
        return;
    }
    // inside a space the path starts at the space's folder
    let space_root = app.spaces.containing(&app.cwd).and_then(|i| app.spaces.get(i)).map(|s| s.root.clone());
    let mut chain: Vec<std::path::PathBuf> = app.cwd.ancestors().filter(|p| space_root.as_ref().is_none_or(|r| p.starts_with(r))).map(|p| p.to_path_buf()).collect();
    chain.reverse();
    let room = area.height.saturating_sub(1) as usize;
    // too deep: the first third, "⋯ N more", then the rest up to the current folder
    let shown: Vec<Option<usize>> = if chain.len() <= room {
        (0..chain.len()).map(Some).collect()
    } else if room < 4 {
        (chain.len() - room..chain.len()).map(Some).collect()
    } else {
        let head = (room / 3).max(1);
        let tail = room - head - 1;
        let mut v: Vec<Option<usize>> = (0..head).map(Some).collect();
        v.push(None);
        v.extend((chain.len() - tail..chain.len()).map(Some));
        v
    };
    let mut lines = vec![section_title("Path", area.width, None)];
    let sel_dirs = app.selection_dirs();
    let last = chain.len() - 1;
    let width = area.width as usize;
    for (row, item) in shown.iter().enumerate() {
        let y = area.y + 1 + row as u16;
        match item {
            None => {
                let hidden = chain.len() - (shown.len() - 1);
                lines.push(Line::styled(format!("  ⋯ {hidden} more"), fg(OVERLAY0).italic()));
            }
            Some(i) => {
                let p = &chain[*i];
                let name = if *i == 0 && space_root.is_none() {
                    p.display().to_string()
                } else {
                    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                };
                let dot = sel_dirs.contains(p);
                let current = *i == last;
                let (bar, style) = if current { ("▌", fg(LAVENDER).bold()) } else { (" ", fg(SUBTEXT)) };
                let mut spans = vec![Span::styled(bar, fg(LAVENDER)), Span::styled(trunc(&name, width.saturating_sub(3)), style)];
                if dot {
                    spans.push(Span::styled(" ●", fg(YELLOW)));
                }
                lines.push(Line::from(spans));
                app.hits.path.push((Rect { x: area.x, y, width: area.width, height: 1 }, p.clone()));
            }
        }
    }
    f.render_widget(Paragraph::new(lines), area);
}

// ----- center: list -----

const SELECT_TINT: f32 = 0.16;

fn draw_list(f: &mut Frame, area: Rect, app: &mut App) {
    let selecting = !app.selection.is_empty();
    let border = if selecting { YELLOW } else { LAVENDER };
    let ic = icons();
    let mut title = vec![Span::styled(" ", fg(border))];
    title.extend(path_title(app, area.width as usize / 2));
    title.push(Span::raw(" "));
    if !app.filter.is_empty() {
        let none = app.match_count() == 0;
        title.push(Span::styled(format!("{} ", ic.filter), fg(if none { RED } else { PEACH })));
        title.push(Span::styled(format!("{} ", app.filter), fg(if none { RED } else { PEACH }).bold()));
    }
    let mut bottom: Vec<(String, Color)> = Vec::new();
    if selecting {
        let dirs = app.selection_dirs().len();
        let s = if dirs > 1 { format!("{} selected in {dirs} folders", app.selection.len()) } else { format!("{} selected", app.selection.len()) };
        bottom.push((s, YELLOW));
    }
    let mut sort = app.sort.key.label().to_string();
    if app.sort.reverse {
        sort.push_str(" ↑");
    }
    bottom.push((sort, OVERLAY0));
    if app.show_hidden {
        bottom.push(("hidden shown".into(), OVERLAY0));
    }
    if app.sizes.busy() {
        bottom.push(("⟳ sizes".into(), OVERLAY0));
    }
    let count = if app.filter.is_empty() { format!("{}/{}", app.cursor + 1, app.view.len()) } else { format!("{} match", app.match_count()) };
    bottom.push((if app.view.is_empty() { "empty".into() } else { count }, OVERLAY0));
    let block = panel_block(border).title(Line::from(title)).title_bottom(segs(&bottom, border));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let list = Rect { x: inner.x, width: inner.width, ..inner };
    app.hits.list = list;

    if let Some(e) = &app.error {
        f.render_widget(Paragraph::new(Line::styled(format!("  {} {e}", ic.warn), fg(RED))), list);
        return;
    }
    if app.view.is_empty() {
        f.render_widget(Paragraph::new(Line::styled("  (empty folder)", fg(OVERLAY0).italic())), list);
        return;
    }

    let h = list.height as usize;
    // keep the cursor in view with a margin of 2 rows
    let margin = 2.min(h / 4);
    if app.cursor < app.offset + margin {
        app.offset = app.cursor.saturating_sub(margin);
    } else if app.cursor + margin >= app.offset + h {
        app.offset = (app.cursor + margin + 1).saturating_sub(h);
    }
    app.offset = app.offset.min(app.view.len().saturating_sub(h));
    app.hits.list_offset = app.offset;

    // sizes in bytes, shaded by size relative to the biggest item in this folder
    let size_of = |e: &crate::listing::Entry| -> Option<u64> {
        if !e.is_dir {
            return Some(e.size);
        }
        match app.sizes.get(&e.path) {
            crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => Some(b),
            _ => None,
        }
    };
    let max_size = app.view.iter().filter_map(|&i| size_of(&app.entries[i])).max().unwrap_or(0);
    let ctx = RowCtx { now: SystemTime::now(), size_w: max_size.to_string().len().max(4) + 1 };
    let w = list.width as usize;
    let mut lines = Vec::with_capacity(h);
    for r in app.offset..(app.offset + h).min(app.view.len()) {
        lines.push(list_row(app, r, w, &ctx));
    }
    f.render_widget(Paragraph::new(lines), list);
}

struct RowCtx {
    now: SystemTime,
    /// Width of the size column.
    size_w: usize,
}

/// The list's title: where you are. In a space: its keycap and name, then the folders
/// inside it (`3 photos ▸ 2024/raw`); elsewhere the path from `~` or `/`. Folders at
/// 80 %, separators at 50 %, the shown folder bold.
fn path_title(app: &App, max: usize) -> Vec<Span<'static>> {
    let dim = |a: f32| blend(TEXT, BASE, a);
    let mut head: Vec<Span<'static>> = Vec::new();
    let (parts, last_is_head): (Vec<String>, bool) = match app.spaces.containing(&app.cwd).and_then(|i| app.spaces.get(i).map(|s| (i, s.clone()))) {
        Some((i, sp)) => {
            let rel: Vec<String> = app.cwd.strip_prefix(&sp.root).map(|r| r.iter().map(|c| c.to_string_lossy().into_owned()).collect()).unwrap_or_default();
            head.push(Span::styled(format!(" {} ", i + 1), Style::default().fg(BASE).bg(OVERLAY0).bold()));
            head.push(Span::raw(" "));
            let name_style = if rel.is_empty() { fg(TEXT).bold() } else { fg(TEXT) };
            head.push(Span::styled(sp.name(), name_style));
            if !rel.is_empty() {
                head.push(Span::styled(" ▸ ", fg(dim(0.8))));
            }
            let empty = rel.is_empty();
            (rel, empty)
        }
        None => {
            let t = tilde(&app.cwd);
            let mut parts: Vec<String> = t.split('/').map(|p| p.to_string()).collect();
            if t.starts_with('/') {
                // "/" itself, or the root before the first folder
                parts[0] = String::new();
            }
            (parts, false)
        }
    };
    let head_w: usize = head.iter().map(|s| s.width()).sum();
    if last_is_head {
        return head;
    }
    // an absolute path starts with "" for the root
    let absolute = parts.first().is_some_and(|p| p.is_empty());
    let parts: Vec<String> = if absolute { parts.into_iter().skip(1).filter(|p| !p.is_empty()).collect() } else { parts };
    // drop leading folders until it fits: "…/raw"
    let room = max.saturating_sub(head_w);
    let width = |ps: &[String]| ps.iter().map(|p| p.width()).sum::<usize>() + ps.len().saturating_sub(1);
    let mut from = 0;
    while from + 1 < parts.len() && width(&parts[from..]) + usize::from(absolute || from > 0) + if from > 0 { 1 } else { 0 } > room {
        from += 1;
    }
    let sep = || Span::styled("/", fg(dim(0.5)));
    let mut spans = head;
    if from > 0 {
        spans.push(Span::styled("…", fg(dim(0.5))));
        spans.push(sep());
    } else if absolute {
        spans.push(if parts.is_empty() { Span::styled("/", fg(TEXT).bold()) } else { sep() });
    }
    let n = parts.len();
    for (k, p) in parts[from..].iter().enumerate() {
        if k > 0 {
            spans.push(sep());
        }
        if from + k + 1 == n {
            spans.push(Span::styled(trunc(p, room), fg(TEXT).bold()));
        } else {
            spans.push(Span::styled(p.clone(), fg(dim(0.8))));
        }
    }
    spans
}

/// A size in bytes, right aligned in `width`, without separators: the groups of three
/// digits are told apart by brightness, from 80 % for the last group up 5 % per group
/// (`1234567` → `1` 90 %, `234` 85 %, `567` 80 %). `k` scales it all (folders: 0.5).
fn size_spans(bytes: u64, estimate: bool, width: usize, k: f32, shade: impl Fn(Color) -> Color) -> Vec<Span<'static>> {
    let digits = bytes.to_string();
    let n = digits.len();
    let mut spans = Vec::new();
    let text_w = n + usize::from(estimate);
    spans.push(Span::raw(" ".repeat(width.saturating_sub(text_w))));
    if estimate {
        spans.push(Span::styled("~", fg(shade(blend(TEXT, BASE, 0.6 * k)))));
    }
    let mut i = 0;
    while i < n {
        // the first group may be shorter
        let len = if i == 0 { (n - 1) % 3 + 1 } else { 3 };
        let group = (n - i - 1) / 3; // 0 for the last group
        let a = (0.8 + 0.05 * group as f32).min(1.0) * k;
        spans.push(Span::styled(digits[i..i + len].to_string(), fg(shade(blend(TEXT, BASE, a)))));
        i += len;
    }
    spans
}

/// The color of a file name: gray, with a hint of the kind's color.
pub fn name_tint(kind: crate::theme::Kind) -> Color {
    use crate::theme::Kind;
    match kind {
        Kind::Dir | Kind::Text | Kind::Other => TEXT,
        k => blend(kind_color(k), TEXT, 0.35),
    }
}

/// Where the extension starts in a file name ("photo.jpg" → 5); None for ".bashrc" or "Makefile".
fn ext_start(name: &str) -> Option<usize> {
    name.rfind('.').filter(|&i| i > 0 && i + 1 < name.len())
}

fn list_row(app: &App, r: usize, w: usize, ctx: &RowCtx) -> Line<'static> {
    let now = ctx.now;
    let e = app.row(r).expect("row in view");
    let matched = app.is_match(r);
    let dim = !app.filter.is_empty() && !matched;
    let selected = app.selection.contains(&e.path);
    let cursor = r == app.cursor;
    let mut bg = match (selected, cursor) {
        (true, true) => blend(YELLOW, BASE, 0.30),
        (true, false) => blend(YELLOW, BASE, SELECT_TINT),
        (false, true) => SURFACE0,
        (false, false) => BASE,
    };
    // new or changed files flash green and fade out
    if let Some(t) = app.flash.get(&e.path) {
        let k = 1.0 - t.elapsed().as_secs_f32() / FLASH.as_secs_f32();
        bg = blend(GREEN, bg, 0.45 * k.max(0.0));
    }
    // the filter shades non-matching rows to about 20 %
    let shade = |c: Color| if dim { blend(c, BASE, 0.22) } else { c };
    // names gray with a hint of the kind's color (folders bold and plain gray)
    let icon_color = if e.broken { RED } else { kind_color(e.kind) };
    let name_base = if e.broken {
        RED
    } else if selected {
        YELLOW
    } else {
        name_tint(e.kind)
    };
    let name_color = shade(if e.hidden && !selected { blend(name_base, BASE, 0.55) } else { name_base });

    let size_w = ctx.size_w;
    // folder sizes at half brightness: files stand out
    let size = match if e.is_dir { app.sizes.get(&e.path) } else { crate::sizes::Size::Exact(e.size) } {
        crate::sizes::Size::Exact(b) => size_spans(b, false, size_w, if e.is_dir { 0.5 } else { 1.0 }, shade),
        crate::sizes::Size::Estimate(b) => size_spans(b, true, size_w, 0.5, shade),
        crate::sizes::Size::Scanning => vec![Span::styled(format!("{:>size_w$}", "…"), fg(shade(blend(TEXT, BASE, 0.3))))],
        crate::sizes::Size::Unknown => vec![Span::raw(" ".repeat(size_w))],
    };
    let date = e.modified.map(|t| dates::list(t, now)).unwrap_or_default();
    // dates at 60 %, fading with age down to 30 %
    let fresh = e.modified.map(|t| 0.3 + (dates::freshness(t, now) - 0.3) / 0.7 * 0.3).unwrap_or(0.3);
    let right_w = size_w + 2 + 16 + 1;

    let icon = file_icon(&e.name, e.kind);
    let mut spans = vec![
        Span::styled(if selected { "▌" } else { " " }, fg(YELLOW)),
        Span::styled(format!("{icon} "), fg(shade(icon_color))),
    ];
    let mut name = e.name.clone();
    if e.is_dir {
        name.push('/');
    }
    let name_room = w.saturating_sub(right_w + 1 + icon.width() + 1 + 1);
    let shown = trunc_middle(&name, name_room);
    let mut style = fg(name_color);
    if e.is_dir {
        style = style.add_modifier(Modifier::BOLD);
    }
    // the extension (with its dot) at 80 %; the filter's matched characters underlined
    // (only when the name wasn't cut)
    let ext_style = style.fg(blend(name_color, BASE, 0.8));
    let ext_at = if e.is_dir || shown != name { None } else { ext_start(&shown).map(|i| shown[..i].chars().count()) };
    let ranges: &[(usize, usize)] = match app.matches.get(r).and_then(|m| m.as_ref()) {
        Some(rg) if shown == name => rg,
        _ => &[],
    };
    let mut run = String::new();
    let mut run_style = style;
    for (i, c) in shown.chars().enumerate() {
        let base = if ext_at.is_some_and(|x| i >= x) { ext_style } else { style };
        let st = if ranges.iter().any(|&(a, b)| i >= a && i < b) { base.fg(PEACH).underlined() } else { base };
        if st != run_style && !run.is_empty() {
            spans.push(Span::styled(std::mem::take(&mut run), run_style));
        }
        run_style = st;
        run.push(c);
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, run_style));
    }
    if e.is_symlink {
        spans.push(Span::styled(format!(" {}", icons().link), fg(shade(OVERLAY0))));
    }
    if e.is_dir && app.has_selection_below(&e.path) {
        spans.push(Span::styled(" ●", fg(YELLOW)));
    }
    let used: usize = spans.iter().map(|s| s.width()).sum();
    let pad = w.saturating_sub(used + right_w);
    spans.push(Span::raw(" ".repeat(pad)));
    spans.extend(size);
    spans.push(Span::raw("  "));
    spans.push(Span::styled(format!("{date:>16} "), fg(shade(blend(TEXT, BASE, fresh)))));
    Line::from(spans).style(Style::default().bg(bg))
}

fn draw_search(f: &mut Frame, area: Rect, app: &mut App) {
    let selecting = !app.selection.is_empty();
    let Mode::Search(s) = &mut app.mode else { return };
    let ic = icons();
    let border = PEACH;
    let status = if s.done { format!("{} found in {}", s.hits.len(), s.paths.len()) } else { format!("{} · listing {}…", s.hits.len(), s.paths.len()) };
    let mut bottom = vec![(status, OVERLAY0)];
    if selecting {
        bottom.insert(0, (format!("{} selected", app.selection.len()), YELLOW));
    }
    let block = panel_block(border)
        .title(Line::from(vec![
            Span::styled(format!(" {} Search below ", ic.search), fg(PEACH).bold()),
            Span::styled(format!("{} ", trunc(&tilde(&s.root), 40)), fg(TEXT)),
            Span::styled(if s.fuzzy { "fuzzy " } else { "text " }, fg(OVERLAY0)),
        ]))
        .title_bottom(segs(&bottom, border));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height < 3 {
        return;
    }
    let w = inner.width as usize;
    let mut q = vec![Span::styled(format!(" {} ", ic.search), fg(PEACH))];
    q.extend(input_line(&s.input, w.saturating_sub(4)).spans);
    f.render_widget(Paragraph::new(Line::from(q)), Rect { height: 1, ..inner });
    let list = Rect { y: inner.y + 2, height: inner.height - 2, ..inner };
    let h = list.height as usize;
    let size_w = 13;
    if s.cursor < s.offset {
        s.offset = s.cursor;
    } else if s.cursor >= s.offset + h {
        s.offset = s.cursor + 1 - h;
    }
    let mut lines = Vec::new();
    for (row, (i, idx)) in s.hits.iter().enumerate().skip(s.offset).take(h) {
        let (path, is_dir) = &s.paths[*i];
        let full = s.root.join(path);
        let selected = app.selection.contains(&full);
        let cursor = row == s.cursor;
        let bg = match (selected, cursor) {
            (true, true) => blend(YELLOW, BASE, 0.30),
            (true, false) => blend(YELLOW, BASE, SELECT_TINT),
            (false, true) => SURFACE0,
            _ => BASE,
        };
        let name_start = path.rfind('/').map(|i| i + 1).unwrap_or(0);
        let kind = kind_of(&path[name_start..], *is_dir);
        let mut spans = vec![Span::styled(if selected { "▌" } else { " " }, fg(YELLOW)), Span::styled(format!("{} ", file_icon(&path[name_start..], kind)), fg(kind_color(kind)))];
        // the size: files stat'ed once when shown, folders when counted already
        let size = if *is_dir {
            match app.sizes.get(&full) {
                crate::sizes::Size::Exact(b) => size_spans(b, false, size_w, 0.5, |c| c),
                crate::sizes::Size::Estimate(b) => size_spans(b, true, size_w, 0.5, |c| c),
                _ => Vec::new(),
            }
        } else {
            match *s.sizes.entry(*i).or_insert_with(|| std::fs::symlink_metadata(&full).ok().map(|m| m.len())) {
                Some(b) => size_spans(b, false, size_w, 1.0, |c| c),
                None => Vec::new(),
            }
        };
        let room = if size.is_empty() { w.saturating_sub(4) } else { w.saturating_sub(4 + size_w + 1) };
        let shown = trunc_start(path, room);
        let cut = path.chars().count() - shown.chars().count() + if shown.starts_with('…') { 1 } else { 0 };
        for (ci, c) in shown.chars().enumerate() {
            let orig = (ci + cut) as u32;
            let in_name = (ci + cut) >= path[..name_start].chars().count();
            let base = if selected {
                fg(YELLOW)
            } else if in_name && *is_dir {
                fg(TEXT).bold()
            } else if in_name {
                fg(name_tint(kind))
            } else {
                fg(OVERLAY0)
            };
            let st = if idx.binary_search(&orig).is_ok() { base.fg(PEACH).underlined() } else { base };
            spans.push(Span::styled(c.to_string(), st));
        }
        if !size.is_empty() {
            let used: usize = spans.iter().map(|s| s.width()).sum();
            spans.push(Span::raw(" ".repeat(w.saturating_sub(used + size_w + 1))));
            spans.extend(size);
        }
        lines.push(Line::from(spans).style(Style::default().bg(bg)));
    }
    if lines.is_empty() {
        let msg = if s.done { "  nothing found" } else { "  looking…" };
        lines.push(Line::styled(msg, fg(OVERLAY0).italic()));
    }
    f.render_widget(Paragraph::new(lines), list);
    app.hits.list = list;
}

// ----- right: preview -----

fn draw_preview(f: &mut Frame, area: Rect, app: &mut App) {
    let block = panel_block(SURFACE1);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let inner = Rect { x: inner.x + 1, width: inner.width.saturating_sub(2), ..inner };
    if let Some(p) = &app.picker {
        let fs = p.font_size();
        app.preview_px = (inner.width as u32 * fs.width as u32, inner.height as u32 * fs.height as u32);
    }
    let mut area = inner;
    if !app.selection.is_empty() {
        let used = draw_selection_summary(f, area, app);
        area = Rect { y: area.y + used, height: area.height.saturating_sub(used), ..area };
    }
    let Some(e) = app.preview_entry() else { return };
    let width = area.width as usize;
    let mut lines = vec![Line::from(vec![
        Span::styled(format!("{} ", file_icon(&e.name, e.kind)), fg(kind_color(e.kind))),
        Span::styled(trunc(&e.name, width.saturating_sub(3)), fg(TEXT).bold()),
    ])];
    let kv = |k: &str, v: String| {
        Line::from(vec![Span::styled(format!("{k:<10}"), fg(OVERLAY0)), Span::styled(trunc(&v, width.saturating_sub(10)), fg(SUBTEXT))])
    };
    lines.push(Line::raw(""));
    if !e.is_dir {
        lines.push(kv("Size", format!("{} ({} bytes)", human_size(e.size), group_digits(e.size))));
    } else {
        match app.sizes.get(&e.path) {
            crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => {
                let files = app.sizes.files(&e.path).map(|n| format!(" in {} files", group_digits(n))).unwrap_or_default();
                lines.push(kv("Total", format!("{}{files}", crate::sizes::label(app.sizes.get(&e.path)))));
                let _ = b;
            }
            crate::sizes::Size::Scanning => lines.push(kv("Total", "counting…".into())),
            crate::sizes::Size::Unknown => {}
        }
    }
    if let Some(t) = e.modified {
        lines.push(kv("Modified", dates::long(t)));
    }
    if e.is_symlink {
        let target = std::fs::read_link(&e.path).map(|t| t.display().to_string()).unwrap_or_default();
        lines.push(kv(if e.broken { "Broken" } else { "Link to" }, target));
    }
    let preview = app.preview.clone().filter(|p| p.path == e.path);
    if let Some(p) = &preview {
        for (k, v) in &p.facts {
            lines.push(kv(k, v.clone()));
        }
    }
    lines.push(Line::raw(""));
    let head = lines.len() as u16;
    f.render_widget(Paragraph::new(lines), area);
    let body = Rect { y: area.y + head, height: area.height.saturating_sub(head), ..area };
    if body.height == 0 {
        return;
    }
    let Some(p) = preview else {
        f.render_widget(Paragraph::new(Line::styled("…", fg(OVERLAY0))), body);
        return;
    };
    match &p.body {
        crate::preview::Body::Text(t) => {
            f.render_widget(Paragraph::new(t.iter().take(body.height as usize).cloned().collect::<Vec<_>>()), body);
        }
        crate::preview::Body::Image(img) => match app.image_mode {
            ImageMode::Direct if p.png.is_some() => app.image_slot = Some((e.path.clone(), body)),
            ImageMode::Protocol if app.images.iter().any(|(q, _)| *q == e.path) => {
                if let Some(proto) = app.image_for(&e.path) {
                    f.render_stateful_widget(ratatui_image::StatefulImage::default(), body, proto);
                }
            }
            _ => {
                f.render_widget(Paragraph::new(Line::styled(format!("[image {}×{}]", img.width(), img.height()), fg(OVERLAY0))), body);
            }
        },
        crate::preview::Body::None => {}
    }
}

/// 1234567 → "1 234 567".
pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// The selection, grouped by folder, at the top of the preview. Returns rows used.
fn draw_selection_summary(f: &mut Frame, area: Rect, app: &App) -> u16 {
    let max_rows = (area.height / 2).max(4) as usize;
    let width = area.width as usize;
    let mut by_dir: std::collections::BTreeMap<std::path::PathBuf, Vec<String>> = Default::default();
    let mut bytes = 0u64;
    let mut dirs = 0usize;
    for p in &app.selection {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        by_dir.entry(p.parent().map(|d| d.to_path_buf()).unwrap_or_default()).or_default().push(name);
        match std::fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() => dirs += 1,
            Ok(m) => bytes += m.len(),
            Err(_) => {}
        }
    }
    let files = app.selection.len() - dirs;
    let mut summary = format!("{files} file{}", if files == 1 { "" } else { "s" });
    if dirs > 0 {
        summary.push_str(&format!(", {dirs} folder{}", if dirs == 1 { "" } else { "s" }));
    }
    let mut lines = vec![Line::from(vec![
        Span::styled(format!("{} Selection ", icons().selected), fg(YELLOW).bold()),
        Span::styled(format!("{summary} · {}", human_size(bytes)), fg(SUBTEXT)),
    ])];
    'outer: for (dir, names) in &by_dir {
        if lines.len() >= max_rows {
            break;
        }
        lines.push(Line::styled(trunc_start(&tilde(dir), width), fg(BLUE)));
        for n in names {
            if lines.len() >= max_rows {
                let rest = app.selection.len().saturating_sub(lines.len() - by_dir.len().min(lines.len()));
                lines.push(Line::styled(format!("  … {rest} more"), fg(OVERLAY0)));
                break 'outer;
            }
            lines.push(Line::styled(format!("  {}", trunc(n, width.saturating_sub(2))), fg(YELLOW)));
        }
    }
    lines.push(Line::styled("─".repeat(width), fg(SURFACE1)));
    let h = lines.len() as u16;
    f.render_widget(Paragraph::new(lines), area);
    h
}

// ----- footer, toast, help -----

fn draw_footer(f: &mut Frame, area: Rect, app: &App) {
    f.render_widget(Block::default().style(Style::default().bg(MANTLE)), area);
    if let Mode::Confirm { question, request } = &app.mode {
        let color = if matches!(request, crate::ops::Request::Delete { .. }) { RED } else { PEACH };
        let line = Line::from(vec![
            Span::styled(format!(" {} {question} ", icons().warn), fg(BASE).bg(color).bold()),
            Span::styled("  y/enter", fg(LAVENDER).bold()),
            Span::styled(" yes   ", fg(OVERLAY0)),
            Span::styled("any other key", fg(LAVENDER).bold()),
            Span::styled(" cancel", fg(OVERLAY0)),
        ]);
        f.render_widget(Paragraph::new(line), area);
        return;
    }
    let right = if let Some(p) = &app.progress {
        let pct = if p.total > 0 { format!(" {}%", p.done * 100 / p.total.max(1)) } else { String::new() };
        let cur = if p.current.is_empty() { String::new() } else { format!(" · {}", trunc(&p.current, 24)) };
        Span::styled(format!("⟳ {}{pct}{cur} ", p.label), fg(YELLOW))
    } else if !app.undo.is_empty() {
        Span::styled(format!("U undo: {} ", trunc(&app.undo.last().map(|b| b.label.clone()).unwrap_or_default(), 30)), fg(OVERLAY0))
    } else {
        Span::raw("")
    };
    let hints: &[(&str, &str)] = if let Mode::Spaces { .. } = app.mode {
        &[("1-9", "go"), ("m 1-9", "move here"), ("c 1-9", "copy here"), ("↑↓ enter", "pick"), ("p", "pin"), ("x", "remove"), ("esc", "close")]
    } else if let Mode::Search(_) = app.mode {
        &[("type", "search"), ("ctrl-f", "text/fuzzy"), ("↑↓", "move"), ("enter", "go there"), ("spc", "select"), ("esc", "close")]
    } else if let Mode::MultiRename(_) = app.mode {
        &[("enter", "rename"), ("tab", "field"), ("alt-1/2/3", "name/number"), ("ctrl-e", "$EDITOR"), ("esc", "cancel")]
    } else if let Mode::Input { .. } = app.mode {
        &[("enter", "ok"), ("esc", "cancel"), ("tab", "complete"), ("ctrl-u", "clear")]
    } else if let Mode::Conflict { .. } = app.mode {
        &[("k/enter", "keep both"), ("o", "overwrite"), ("s", "skip"), ("esc", "cancel")]
    } else if !app.filter.is_empty() {
        &[("type", "filter"), ("↑↓", "matches"), ("enter", "open"), ("spc", "select"), ("esc", "clear filter")]
    } else if !app.selection.is_empty() {
        &[("M", "move here"), ("C", "copy here"), ("⇧1-9", "move to space"), ("D", "trash"), ("spc", "select"), ("esc", "clear selection"), ("A", "all"), ("?", "help")]
    } else {
        &[("type", "filter"), ("spc", "select"), ("←→", "back/fwd"), ("bksp", "up"), ("tab", "spaces"), ("R", "rename"), ("N", "new folder"), ("D", "trash"), ("U", "undo"), ("?", "help")]
    };
    let room = (area.width as usize).saturating_sub(right.width() + 1);
    let mut spans = vec![Span::raw(" ")];
    let mut used = 1;
    for (k, d) in hints {
        let (key, desc) = (Span::styled(*k, fg(LAVENDER).bold()), Span::styled(format!(" {d}  "), fg(OVERLAY0)));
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
    if w > 0 && w < area.width {
        let r = Rect { x: area.x + area.width - w, width: w, ..area };
        f.render_widget(Paragraph::new(right).style(Style::default().bg(MANTLE)), r);
    }
}

/// Text with a block cursor.
fn input_line(inp: &crate::input::TextInput, width: usize) -> Line<'static> {
    let text: Vec<char> = inp.chars.clone();
    // scroll so the cursor stays visible
    let start = inp.cursor.saturating_sub(width.saturating_sub(2));
    let mut spans = Vec::new();
    let before: String = text[start..inp.cursor].iter().collect();
    spans.push(Span::styled(before, fg(TEXT)));
    let at = text.get(inp.cursor).map(|c| c.to_string()).unwrap_or_else(|| " ".into());
    spans.push(Span::styled(at, Style::default().fg(BASE).bg(LAVENDER)));
    let after: String = text.get(inp.cursor + 1..).map(|r| r.iter().collect()).unwrap_or_default();
    spans.push(Span::styled(after, fg(TEXT)));
    Line::from(spans)
}

fn draw_input(f: &mut Frame, area: Rect, app: &App) {
    let Mode::Input { kind, input, target } = &app.mode else { return };
    let title = match kind {
        InputKind::NewFolder => "New folder (a/b makes nested folders)".to_string(),
        InputKind::NewFile => "New file".to_string(),
        InputKind::Rename => format!("Rename {}", target.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        InputKind::GoTo => "Go to (tab completes)".to_string(),
    };
    let w = area.width.saturating_sub(4).min(80);
    // rename: over the focused row; others: near the top of the list
    let row_y = if *kind == InputKind::Rename && app.cursor >= app.hits.list_offset {
        app.hits.list.y + (app.cursor - app.hits.list_offset) as u16
    } else {
        area.y + 2
    };
    let y = row_y.saturating_sub(1).max(area.y).min(area.y + area.height.saturating_sub(3));
    let r = Rect { x: area.x + (area.width - w) / 2, y, width: w, height: 3 };
    f.render_widget(Clear, r);
    let block = panel_block(LAVENDER).style(Style::default().bg(MANTLE)).title(Span::styled(format!(" {title} "), fg(BLUE).bold()));
    let inner = block.inner(r);
    f.render_widget(block, r);
    f.render_widget(Paragraph::new(input_line(input, inner.width as usize)), Rect { x: inner.x + 1, width: inner.width.saturating_sub(2), ..inner });
}

fn draw_multi_rename(f: &mut Frame, area: Rect, app: &App) {
    let Mode::MultiRename(d) = &app.mode else { return };
    let w = area.width.saturating_sub(4).min(110);
    let h = area.height.saturating_sub(2).min((d.items.len() as u16 + 4).max(19));
    let r = centered(area, w, h);
    f.render_widget(Clear, r);
    let block = panel_block(LAVENDER).style(Style::default().bg(BASE)).title(Span::styled(format!(" Rename {} items ", d.items.len()), fg(BLUE).bold()));
    let inner = block.inner(r);
    f.render_widget(block, r);
    let cols = Layout::horizontal([Constraint::Percentage(50), Constraint::Length(1), Constraint::Percentage(50)]).split(inner);

    // left: the new names, problems in red
    let preview = d.preview();
    let lw = cols[0].width as usize;
    let mut left = vec![Line::styled(" Preview", fg(OVERLAY0))];
    let room = cols[0].height.saturating_sub(1) as usize;
    for (i, (p, new, problem)) in preview.iter().enumerate() {
        if left.len() >= room && i + 1 < preview.len() {
            left.push(Line::styled(format!(" … {} more", preview.len() - i), fg(OVERLAY0)));
            break;
        }
        let old = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let line = match problem {
            Some(pr) => Line::from(vec![Span::styled(format!(" {}", trunc(if new.is_empty() { &old } else { new }, lw.saturating_sub(pr.len() + 4))), fg(RED)), Span::styled(format!("  {pr}"), fg(RED).italic())]),
            None if *new == old => Line::styled(format!(" {}", trunc(new, lw - 1)), fg(OVERLAY0)),
            None => Line::styled(format!(" {}", trunc(new, lw - 1)), fg(TEXT)),
        };
        left.push(line);
    }
    f.render_widget(Paragraph::new(left), cols[0]);
    f.render_widget(Paragraph::new(vec![Line::styled("│", fg(SURFACE1)); cols[1].height as usize]), cols[1]);

    // right: fields and buttons
    let right = Rect { x: cols[2].x + 1, width: cols[2].width.saturating_sub(2), ..cols[2] };
    let fw = right.width as usize;
    let mut lines = Vec::new();
    for (i, (label, inp, ph)) in [("Match (optional)", &d.find, "whole name"), ("Rename to", &d.to, "$& keeps the name"), ("Start numbers at", &d.start, "1")].into_iter().enumerate() {
        let focused = d.field == i;
        let color = if focused { LAVENDER } else { OVERLAY0 };
        lines.push(Line::styled(label.to_string(), fg(color)));
        let mut spans = vec![Span::styled("▏", fg(color))];
        if focused {
            spans.extend(input_line(inp, fw.saturating_sub(2)).spans);
        } else if inp.chars.is_empty() {
            spans.push(Span::styled(ph.to_string(), fg(SURFACE1).italic()));
        } else {
            spans.push(Span::styled(trunc(&inp.text(), fw.saturating_sub(2)), fg(SUBTEXT)));
        }
        lines.push(Line::from(spans));
        lines.push(Line::raw(""));
    }
    let button = |k: &str, t: &str| vec![Span::styled(format!(" {k} "), Style::default().fg(BASE).bg(SURFACE1)), Span::styled(format!(" {t}  "), fg(SUBTEXT))];
    let mut b = button("alt-1", "Current name $&");
    b.extend(button("alt-2", "Number ↑ $n"));
    lines.push(Line::from(b));
    let mut b = button("alt-3", "Number ↓ $N");
    b.extend(button("$nnn", "pads"));
    lines.push(Line::from(b));
    lines.push(Line::raw(""));
    let check = |on: bool| if on { "[x]" } else { "[ ]" };
    lines.push(Line::from(vec![Span::styled(format!("{} ", check(d.keep_ext)), fg(LAVENDER)), Span::styled("keep extension  ", fg(SUBTEXT)), Span::styled("alt-e", fg(OVERLAY0))]));
    lines.push(Line::from(vec![Span::styled(format!("{} ", check(d.regex)), fg(LAVENDER)), Span::styled("regex (match $1, $2…)  ", fg(SUBTEXT)), Span::styled("alt-r", fg(OVERLAY0))]));
    lines.push(Line::raw(""));
    lines.push(Line::from(vec![
        Span::styled("enter", fg(LAVENDER).bold()),
        Span::styled(" rename  ", fg(OVERLAY0)),
        Span::styled("tab", fg(LAVENDER).bold()),
        Span::styled(" next field  ", fg(OVERLAY0)),
        Span::styled("ctrl-e", fg(LAVENDER).bold()),
        Span::styled(" $EDITOR  ", fg(OVERLAY0)),
        Span::styled("esc", fg(LAVENDER).bold()),
        Span::styled(" cancel", fg(OVERLAY0)),
    ]));
    f.render_widget(Paragraph::new(lines), right);
}

fn draw_conflict(f: &mut Frame, area: Rect, app: &App) {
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

fn draw_toast(f: &mut Frame, area: Rect, app: &App) {
    let Some((msg, err, _)) = &app.message else { return };
    let (icon, color) = if *err { ("✗", RED) } else { ("✓", GREEN) };
    let max_w = area.width.saturating_sub(4).min(80) as usize;
    let text = trunc(msg, max_w.saturating_sub(6));
    let w = (text.width() + 6) as u16;
    if area.height < 4 || w > area.width {
        return;
    }
    let r = Rect { x: area.x + area.width - w - 1, y: area.y + area.height - 4, width: w, height: 3 };
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(Line::from(vec![Span::styled(format!(" {icon} "), fg(color).bold()), Span::styled(text, fg(TEXT))]))
            .block(panel_block(color).style(Style::default().bg(MANTLE))),
        r,
    );
}

pub const HELP: &[(&str, &str)] = &[
    ("", "Moving"),
    ("type", "Quick filter: other rows fade (* joins parts, ^ anchors)"),
    ("↑↓ PgUp PgDn", "Move (with a filter: between matches)"),
    ("Home End", "First / last"),
    ("enter", "Open folder / open file with its app"),
    ("backspace", "Parent folder (with a filter: filter first)"),
    ("← →", "Back / forward in the history of folders"),
    ("~", "Home folder"),
    ("/  ctrl-f", "Search below this folder (ctrl-f inside: text / fuzzy)"),
    ("esc", "Clear filter, then selection"),
    ("", "Selection (kept across folders)"),
    ("space ins", "Toggle select and move down"),
    ("shift-↑↓", "Extend selection"),
    ("A", "Select all matches (again: none)"),
    ("", "Files (selection, else the focused item)"),
    ("M  F6", "Move the selection into this folder"),
    ("C  F5", "Copy the selection into this folder (same folder: duplicate)"),
    ("R  F2", "Rename (several: rename dialog with numbering, $EDITOR)"),
    ("N  F7", "New folder (a/b/c makes nested folders)"),
    ("T", "New file"),
    ("D  del  F8", "Move to the trash"),
    ("shift-del", "Delete for good (asks)"),
    ("U  ctrl-z", "Undo (also after a restart)"),
    ("Y  ctrl-y", "Redo"),
    ("E", "Edit in $EDITOR"),
    ("P", "Copy the paths to the clipboard"),
    ("ctrl-c", "Copy the files to the clipboard (paste into any app)"),
    ("ctrl-v", "Paste files from the clipboard here (copy)"),
    ("ctrl-g", "Drag the files into other apps (needs ripdrag or dragon-drop)"),
    ("ctrl-c", "… while copying: cancel"),
    ("", "Spaces (folders you work in, 1–9)"),
    ("tab  1…9", "Go to space 1…9 (back to where you were in it)"),
    ("tab  m/c 1…9", "Move / copy the selection into space 1…9"),
    ("tab  p  x", "Pin / remove the space under the cursor"),
    ("shift-1…9", "Move the selection into space 1…9"),
    ("W", "Make this folder a space; on a space: pin / unpin"),
    ("", "View"),
    ("G  ctrl-l", "Go to a path (tab completes)"),
    ("S  I", "Sort by name / date / size / type, invert"),
    ("~1.2G", "Folder size from an earlier run, being recounted"),
    ("H", "Show / hide hidden files"),
    ("O", "Open with default app"),
    ("ctrl-r", "Reload"),
    ("Q  ctrl-q  F10", "Quit"),
    ("", "Mouse"),
    ("click", "Focus (double: open); path panel: jump"),
    ("ctrl-click", "Toggle selection (also right click)"),
    ("shift-click", "Select range"),
];

fn draw_help(f: &mut Frame, area: Rect) {
    const KEY_W: usize = 16;
    let line = |k: &str, d: &str| -> Line<'static> {
        if k.is_empty() {
            Line::styled(format!(" {d}"), fg(BLUE).bold())
        } else {
            Line::from(vec![Span::styled(format!("   {k:<KEY_W$}"), fg(LAVENDER).bold()), Span::styled(d.to_string(), fg(SUBTEXT))])
        }
    };
    let width_of = |k: &str, d: &str| if k.is_empty() { d.width() + 1 } else { 3 + KEY_W + d.width() };
    // two columns when one would be too tall: split at the section nearest the middle
    let total = HELP.len();
    let two = total + 2 > area.height as usize;
    let split = if two {
        let starts: Vec<usize> = HELP.iter().enumerate().filter(|(_, (k, _))| k.is_empty()).map(|(i, _)| i).collect();
        starts.into_iter().min_by_key(|&i| (i as isize - total as isize / 2).abs()).unwrap_or(total)
    } else {
        total
    };
    let (c1, c2) = HELP.split_at(split);
    let w1 = c1.iter().map(|(k, d)| width_of(k, d)).max().unwrap_or(0) + 2;
    let w2 = c2.iter().map(|(k, d)| width_of(k, d)).max().unwrap_or(0) + 2;
    let h = c1.len().max(c2.len()) as u16 + 2;
    let r = centered(area, (w1 + w2 + 2) as u16, h);
    f.render_widget(Clear, r);
    let block = panel_block(LAVENDER)
        .style(Style::default().bg(BASE))
        .title(Line::from(vec![Span::styled(" Keys ", fg(BLUE).bold()), Span::styled(format!("· lazyfile {} ", crate::VERSION), fg(OVERLAY0))]))
        .title_bottom(segs(&[("any key to close".into(), OVERLAY0)], LAVENDER));
    let inner = block.inner(r);
    f.render_widget(block, r);
    let l1: Vec<Line> = c1.iter().map(|(k, d)| line(k, d)).collect();
    let l2: Vec<Line> = c2.iter().map(|(k, d)| line(k, d)).collect();
    f.render_widget(Paragraph::new(l1), Rect { width: (w1 as u16).min(inner.width), ..inner });
    if !c2.is_empty() && inner.width > w1 as u16 {
        f.render_widget(Paragraph::new(l2), Rect { x: inner.x + w1 as u16, width: inner.width - w1 as u16, ..inner });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_digit_groups_by_brightness() {
        let spans = size_spans(1234567, false, 9, 1.0, |c| c);
        let texts: Vec<String> = spans.iter().map(|s| s.content.to_string()).collect();
        assert_eq!(texts, ["  ", "1", "234", "567"]);
        let colors: Vec<Option<Color>> = spans[1..].iter().map(|s| s.style.fg).collect();
        assert_eq!(colors, [Some(blend(TEXT, BASE, 0.9)), Some(blend(TEXT, BASE, 0.85)), Some(blend(TEXT, BASE, 0.8))]);
        // folders at half brightness
        assert_eq!(size_spans(942, false, 3, 0.5, |c| c)[1].style.fg, Some(blend(TEXT, BASE, 0.4)));
    }

    #[test]
    fn path_title_parts() {
        let text = |sp: Vec<Span>| sp.iter().map(|s| s.content.to_string()).collect::<String>();
        let (d, mut app) = crate::app::tests::fixture();
        let r = crate::app::tests::root(&d);
        std::fs::create_dir_all(r.join("src/deep")).unwrap();
        app.go_to(&r.join("src/deep"));
        let t = text(path_title(&app, 500));
        assert!(t.ends_with("/root/src/deep") && t.starts_with('/'), "{t}");
        assert_eq!(text(path_title(&app, 12)), "…/src/deep");
        app.spaces.touch(&r.join("src"));
        let sp = path_title(&app, 100);
        assert_eq!(text(sp.clone()), " 1  src ▸ deep");
        assert!(sp.last().unwrap().style.add_modifier.contains(Modifier::BOLD));
        app.go_to(&r.join("src"));
        assert_eq!(text(path_title(&app, 100)), " 1  src");
    }

    #[test]
    fn extensions() {
        assert_eq!(ext_start("photo.jpg"), Some(5));
        assert_eq!(ext_start("archive.tar.gz"), Some(11));
        assert_eq!(ext_start(".bashrc"), None);
        assert_eq!(ext_start("Makefile"), None);
        assert_eq!(ext_start("odd."), None);
    }

    #[test]
    fn truncation() {
        assert_eq!(trunc("hello", 10), "hello");
        assert_eq!(trunc("hello world", 6), "hello…");
        let m = trunc_middle("a-very-long-file-name.jpeg", 16);
        assert!(m.ends_with(".jpeg"), "{m}");
        assert!(m.width() <= 16);
    }

    #[test]
    fn renders_without_panic() {
        let (_d, mut app) = crate::app::tests::fixture();
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut t = ratatui::Terminal::new(backend).unwrap();
        t.draw(|f| draw(f, &mut app)).unwrap();
        let buf = t.backend().buffer().clone();
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("Cargo.toml"));
        assert!(text.contains("lazyfile"));
        // tiny terminal
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(20, 5)).unwrap();
        t.draw(|f| draw(f, &mut app)).unwrap();
    }
}
