//! The list: its rows, names, sizes, size bars, the transition into folders.
use super::*;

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

pub(super) fn section_title(name: &str, width: u16, count: Option<usize>) -> Line<'static> {
    let right = count.map(|c| format!(" {c}")).unwrap_or_default();
    let rule = (width as usize).saturating_sub(name.width() + right.width() + 1);
    Line::from(vec![
        Span::styled(name.to_string(), fg(BLUE)),
        Span::styled(format!(" {}", "─".repeat(rule)), fg(SURFACE1)),
        Span::styled(right, fg(OVERLAY0)),
    ])
}

// ----- center: list -----

pub(super) const SELECT_TINT: f32 = 0.16;
/// The cursor row: a clear lavender tint and a bar on the left.
pub(super) const CURSOR_TINT: f32 = 0.24;

pub(super) fn cursor_bg() -> Color {
    blend(LAVENDER, BASE, CURSOR_TINT)
}

/// How much the cursor row's colors are lifted toward white: the active list's cursor is
/// brighter text on its bar, not only a different ground, so it reads at a glance and its
/// contrast goes up rather than down.
pub(super) const LIFT: f32 = 0.25;

/// A color on the active list's cursor row.
pub(super) fn lift(c: Color) -> Color {
    blend(Color::Rgb(255, 255, 255), c, LIFT)
}

/// The color [`lift`] made `c` from (exactly, where it didn't clip).
pub(super) fn unlift(c: Color) -> Color {
    let Color::Rgb(r, g, b) = c else { return c };
    let u = |x: u8| ((x as f32 - 255.0 * LIFT) / (1.0 - LIFT)).round().clamp(0.0, 255.0) as u8;
    Color::Rgb(u(r), u(g), u(b))
}

/// The list's cursor while the go-to panel has the focus: faded, so the panel's cursor is
/// the one the eye finds; the list's still shows where you are.
pub(super) const QUIET_CURSOR_TINT: f32 = 0.10;

/// The cursor's bar in the other list (two panels): barely there, so the active list's
/// cursor is the one the eye finds.
pub(super) fn other_cursor_bg() -> Color {
    blend(SURFACE1, BASE, 0.25)
}

/// The cursor row's colors lifted ([`lift`]).
fn lift_row(spans: &mut [Span<'static>]) {
    for s in spans {
        if let Some(c) = s.style.fg {
            s.style.fg = Some(lift(c));
        }
    }
}

/// The mark at the start of a row: yellow when selected, lavender for the cursor.
pub(super) fn row_mark(selected: bool, cursor: bool) -> Span<'static> {
    match (selected, cursor) {
        (true, _) => Span::styled("▌", fg(YELLOW)),
        (false, true) => Span::styled("▌", fg(LAVENDER)),
        _ => Span::raw(" "),
    }
}

pub(super) fn draw_list(f: &mut Frame, area: Rect, app: &mut App) {
    let selecting = !app.selection.is_empty();
    // reading a file: the focus is in the preview
    // muted while the focus is elsewhere: reading a file, picking a space, in the history
    // or in the command panel (help)
    let muted = app.reading || matches!(app.mode, Mode::History(_) | Mode::Command);
    // inside an archive: its own color (it isn't a real folder)
    let base = if app.archive.is_some() { PEACH } else { LAVENDER };
    let border = match (selecting, muted) {
        (true, false) => YELLOW,
        (true, true) => blend(YELLOW, SURFACE1, 0.6),
        (false, true) => SURFACE1,
        (false, false) => base,
    };
    // two panels switching: this list's frame comes up from the other list's quiet one
    let coming = across(app);
    let border = coming.map_or(border, |k| blend(border, SURFACE1, k));
    let ic = icons();
    let mut title = vec![Span::styled(" ", fg(border))];
    if app.archive.is_some() {
        title.push(Span::styled(format!("{} ", file_icon("a.zip", crate::theme::Kind::Archive)), fg(PEACH)));
    }
    title.extend(match coming {
        Some(k) => path_title_of(app, &app.cwd, area.width as usize * 3 / 4, 1.0 - k),
        None => path_title(app, area.width as usize * 3 / 4),
    });
    title.push(Span::raw(" "));
    // in a git repository: its branch, ahead / behind its upstream (at the right end of the
    // top line, apart from the path)
    let mut git_title: Vec<Span> = Vec::new();
    if let Some(g) = app.git.as_deref()
        && let Some(b) = &g.branch
    {
        let mut s = format!("⎇ {b}");
        if g.ahead > 0 {
            s.push_str(&format!(" ↑{}", g.ahead));
        }
        if g.behind > 0 {
            s.push_str(&format!(" ↓{}", g.behind));
        }
        git_title.push(Span::styled(s, fg(blend(MAUVE, BASE, 0.8))));
        if g.changed() > 0 {
            git_title.push(Span::styled(format!(" · {} changed", g.changed()), fg(blend(PEACH, BASE, 0.7))));
        }
        if g.ignored(&app.cwd) {
            git_title.push(Span::styled(" · ignored", fg(blend(TEXT, BASE, 0.45)).italic()));
        }
        git_title.push(Span::raw(" "));
    }
    if !app.filter.is_empty() || app.filtering {
        let none = !app.filter.is_empty() && app.match_count() == 0;
        title.push(Span::styled(format!("{} ", ic.filter), fg(if none { RED } else { PEACH })));
        title.push(Span::styled(app.filter.clone(), fg(if none { RED } else { PEACH }).bold()));
        // keys = "vim": typing into it after /
        if app.filtering {
            title.push(Span::styled(" ", Style::default().bg(PEACH)));
        }
        title.push(Span::raw(" "));
    }
    // what the bottom rule says, with how much it matters: too narrow for all of it, the
    // least needed go first (sizes being counted, hidden shown, the sort, the selection);
    // the position stays
    let mut bottom: Vec<(String, Color, u8)> = Vec::new();
    if selecting {
        let dirs = app.selection_dirs().len();
        let s = if dirs > 1 { format!("{} selected in {dirs} folders", app.selection.len()) } else { format!("{} selected", app.selection.len()) };
        // and how much that is (≥ while folders are still being counted)
        let s = format!("{s} · {}", super::sidebar::size_text(app));
        bottom.push((s, YELLOW, 3));
        // this folder is selected, or inside one that is: all shown here goes with it
        if let Some(outer) = app.selection.get(&app.cwd).map(std::path::PathBuf::as_path).or_else(|| app.selected_through(&app.cwd)) {
            bottom.push((format!("inside selected {}/", outer.file_name().unwrap_or_default().to_string_lossy()), YELLOW, 4));
        }
    }
    let mut sort = format!("by {}", app.sort.key.label());
    if app.sort.reverse {
        sort.push_str(" ↑");
    }
    bottom.push((sort, lit_color(app, Lit::Sort, OVERLAY0), 2));
    if app.show_hidden {
        bottom.push(("hidden shown".into(), lit_color(app, Lit::Hidden, OVERLAY0), 1));
    }
    if app.sizes.busy() {
        bottom.push(("⟳ sizes".into(), OVERLAY0, 0));
    }
    let count = if app.filter.is_empty() { format!("{}/{}", app.cursor + 1, app.view.len()) } else { format!("{} match", app.match_count()) };
    // the count changes with hidden files: lit with them
    bottom.push((if app.view.is_empty() { "empty".into() } else { count }, lit_color(app, Lit::Hidden, OVERLAY0), 9));
    let room = (area.width as usize).saturating_sub(4);
    while bottom.len() > 1 && bottom.iter().map(|(t, _, _)| t.width() + 3).sum::<usize>() > room {
        let least = bottom.iter().enumerate().min_by_key(|(_, b)| b.2).map(|(i, _)| i).unwrap_or(0);
        bottom.remove(least);
    }
    let bottom: Vec<(String, Color)> = bottom.into_iter().map(|(t, c, _)| (t, c)).collect();
    let mut block = panel_block(border).title(Line::from(title)).title_bottom(segs(&bottom, border));
    if !git_title.is_empty() {
        // (a bit of rule after it, as the bottom line's segments)
        git_title.insert(0, Span::raw(" "));
        git_title.push(Span::styled("─", fg(border)));
        block = block.title(Line::from(git_title).right_aligned());
    }
    // bottom left: the free space of the drive this folder is on (colored as it runs low,
    // like the drives in the jump list), or that it is mounted read-only; left out when
    // the frame is too narrow for both
    if let Some((free, total, read_only)) = app.free_space() {
        let text = if read_only { "read-only".to_string() } else { format!("{} free", crate::listing::rough_size(free)) };
        let used: usize = bottom.iter().map(|(t, _)| t.width() + 3).sum::<usize>() + 3;
        if (area.width as usize) > used + text.width() + 6 {
            let share = if total == 0 { 1.0 } else { free as f64 / total as f64 };
            let c = if read_only { PEACH } else { free_color(share, app.cfg.drive_low_free) };
            block = block.title_bottom(Line::from(vec![Span::styled("─ ", fg(border)), Span::styled(text, fg(c)), Span::raw(" ")]).left_aligned());
        }
    }
    let inner = block.inner(area);
    f.render_widget(block, area);
    let list = Rect { x: inner.x, width: inner.width, ..inner };
    app.hits.list = list;

    if let Some(e) = &app.error {
        f.render_widget(Paragraph::new(Line::styled(format!("  {} {e}", ic.warn), fg(RED))), list);
        return;
    }
    if app.view.is_empty() && app.loading.is_some() {
        f.render_widget(Paragraph::new(Line::styled("  reading…", fg(OVERLAY0).italic())), list);
        return;
    }
    if app.view.is_empty() {
        f.render_widget(Paragraph::new(Line::styled("  (empty folder)", fg(OVERLAY0).italic())), list);
        return;
    }

    let h = list.height as usize;
    // keep the cursor in view with a margin of 2 rows (unless the wheel scrolled away)
    let margin = 2.min(h / 4);
    if app.follow {
        if app.cursor < app.offset + margin {
            app.offset = app.cursor.saturating_sub(margin);
        } else if app.cursor + margin >= app.offset + h {
            app.offset = (app.cursor + margin + 1).saturating_sub(h);
        }
    }
    app.offset = app.offset.min(app.view.len().saturating_sub(h));
    app.hits.list_offset = app.offset;
    scrollbar(f, Rect { y: list.y, height: list.height, ..area }, app.view.len(), h, app.offset, border);
    grab_bar(app, Rect { y: list.y, height: list.height, ..area }, crate::app::Scrolls::List, app.view.len(), h);

    // sizes in bytes, shaded by size relative to the biggest item in this folder
    let size_of = |e: &crate::listing::Entry| -> Option<u64> {
        if !e.is_dir || app.archive.is_some() {
            return Some(e.size);
        }
        match app.sizes.get(&e.path) {
            crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => Some(b),
            _ => None,
        }
    };
    let max_size = app.view.iter().filter_map(|&i| size_of(&app.entries[i])).max().unwrap_or(0);
    let size_w = if app.cfg.magnitude_sizes() { 9 } else { max_size.to_string().len().max(4) + 1 };
    let now = SystemTime::now();
    // dates are shaded by age relative to this folder: its newest item brightest
    let ages = dates::age_range(app.view.iter().filter_map(|&i| app.entries[i].modified), now);
    // the list getting wider (Tab, leaving a file being read): the size and date fade in
    let fade = across(app).unwrap_or(1.0);
    let ctx = RowCtx { now, size_w, ages, fade, max_size: app.cfg.size_bars.then_some(max_size).filter(|&m| m > 0) };
    let w = list.width as usize;
    let mut lines = Vec::with_capacity(h);
    // each row's columns at the right (size, bar, date): they stay put in a transition
    let mut fixed_w = Vec::with_capacity(h);
    for r in app.offset..(app.offset + h).min(app.view.len()) {
        let (line, fixed) = list_row(app, r, w, &ctx);
        lines.push(line);
        fixed_w.push(fixed);
    }
    app.list_shot = lines.clone();
    app.list_fixed = fixed_w.clone();
    let turn = app.turn.as_ref().map(|t| (t.start.elapsed().as_secs_f32() / app.turn_len().as_secs_f32(), t.deeper));
    match turn {
        Some((t, deeper)) if t < 1.0 => draw_turn(f, list, app, lines, &fixed_w, t, deeper),
        _ => {
            app.turn = None;
            f.render_widget(Paragraph::new(lines), list);
        }
    }
    // where the selection and the focused file's copies are in the whole list
    let marks = list_marks(app, (0..app.view.len()).filter_map(|r| app.row(r)).map(|e| e.path.as_path()));
    scroll_ticks(f, list.x + list.width.saturating_sub(1), list, app.view.len(), &marks);
}

/// Into or out of a folder, `t` of the way (0…1): the old rows fade out where they
/// were; the new names slide in from the right (deeper) or the left and fade in. The
/// columns at the right (`fixed_w` per row: size, bar, date) stay put: a character
/// that differs from the old one there fades in (or the old one out), the rest just
/// is.
pub(super) fn draw_turn(f: &mut Frame, list: Rect, app: &App, lines: Vec<Line<'static>>, fixed_w: &[usize], t: f32, deeper: bool) {
    const COLS: f32 = 8.0;
    let k = 1.0 - (1.0 - t).powi(3); // where they are: ease out
    // how visible: evenly over the whole time going in; going up, the folder you come
    // back to is there at once (only the one you leave fades)
    let a = t;
    let shown = if deeper { a } else { 1.0 };
    let old: Vec<Line<'static>> = app
        .turn
        .as_ref()
        .map(|turn| {
            turn.old
                .iter()
                .cloned()
                .map(|mut l| {
                    fade_spans(&mut l.spans, BASE, 1.0 - a);
                    if let Some(bg) = l.style.bg {
                        l.style = l.style.bg(blend(bg, BASE, 1.0 - a));
                    }
                    l
                })
                .collect()
        })
        .unwrap_or_default();
    f.render_widget(Paragraph::new(old), list);
    // the new rows, drawn aside, then laid over the old ones where they show anything
    let mut buf = ratatui::buffer::Buffer::empty(list);
    ratatui::widgets::Widget::render(Paragraph::new(lines), list, &mut buf);
    let shift = ((1.0 - k) * COLS).round() as i32 * if deeper { 1 } else { -1 };
    let fade_in = |c: &mut ratatui::buffer::Cell, by: f32| {
        if let Color::Rgb(..) = c.fg {
            c.fg = blend(c.fg, BASE, by);
        }
        if let Color::Rgb(..) = c.bg {
            c.bg = blend(c.bg, BASE, by);
        }
    };
    // (a cell with a ground of its own, the cursor's, counts: its ground fades in too)
    let blank = |c: &ratatui::buffer::Cell| c.symbol() == " " && matches!(c.bg, Color::Reset | BASE);
    let out = f.buffer_mut();
    let right = list.x + list.width;
    for (i, y) in (list.y..list.y + list.height).enumerate() {
        let fixed = right - (fixed_w.get(i).copied().unwrap_or(0) as u16).min(list.width);
        // the names: sliding, up to where the fixed columns start
        for x in list.x..fixed {
            let mut c = buf[(x, y)].clone();
            let tx = x as i32 + shift;
            if tx < list.x as i32 || tx >= fixed as i32 || blank(&c) {
                continue;
            }
            fade_in(&mut c, shown);
            out[(tx as u16, y)] = c;
        }
        // the fixed columns: the same character stays, another one fades in
        for x in fixed..right {
            let mut c = buf[(x, y)].clone();
            let same = out[(x, y)].symbol() == c.symbol();
            if blank(&c) && !same {
                continue; // the old one fading out shows
            }
            if !same {
                fade_in(&mut c, shown);
            }
            out[(x, y)] = c;
        }
    }
}

/// Where the rows worth finding are in a whole list (by index): selected ones (yellow),
/// copies of the focused file or folders holding one (teal), for [`scroll_ticks`].
pub(super) fn list_marks<'a>(app: &App, paths: impl Iterator<Item = &'a Path>) -> Vec<(usize, Color)> {
    if app.selection.is_empty() && app.copies.as_ref().is_none_or(|(_, c)| c.is_empty()) {
        return Vec::new();
    }
    paths
        .enumerate()
        .filter_map(|(i, p)| {
            if app.twin(p) {
                Some((i, TEAL))
            } else if app.selection.contains(p) {
                Some((i, YELLOW))
            } else {
                None
            }
        })
        .collect()
}

/// Where marked rows are in a list that scrolls: braille dots in column `x` (the blank
/// one left of the frame), four to a row of the screen (`⠈ ⠐ ⠠ ⢀`), at each row's place in
/// the whole list. A cell with several takes the color of the first teal one (copies are
/// few, a selection may be many), else yellow. Nothing when the list fits; a cell that
/// isn't blank is left alone.
pub(super) fn scroll_ticks(f: &mut Frame, x: u16, rows: Rect, total: usize, marks: &[(usize, Color)]) {
    let h = rows.height as usize;
    if total <= h || h == 0 || marks.is_empty() {
        return;
    }
    const DOTS: [u32; 4] = [0x08, 0x10, 0x20, 0x80];
    let mut cells: Vec<(u32, Option<Color>)> = vec![(0, None); h];
    for &(i, c) in marks {
        let at = (i * h * 4 / total).min(h * 4 - 1);
        let cell = &mut cells[at / 4];
        cell.0 |= DOTS[at % 4];
        if cell.1 != Some(TEAL) {
            cell.1 = Some(c);
        }
    }
    let buf = f.buffer_mut();
    for (y, (bits, c)) in cells.into_iter().enumerate() {
        let Some(c) = c else { continue };
        if let Some(cell) = buf.cell_mut((x, rows.y + y as u16))
            && cell.symbol() == " "
            && let Some(ch) = char::from_u32(0x2800 + bits)
        {
            cell.set_char(ch).set_fg(c);
        }
    }
}

/// A scrollbar on the right border of `area`, only when `total` rows overflow `view`.
/// A scrollbar drawn at the right edge of `area` can be dragged: where it is, for the
/// mouse (none when nothing scrolls).
pub(super) fn grab_bar(app: &mut App, area: Rect, scrolls: crate::app::Scrolls, total: usize, view: usize) {
    grab_into(&mut app.hits.scrollbars, area, scrolls, total, view);
}

/// The same, into the frame's list of bars (while what scrolls is borrowed).
pub(super) fn grab_into(bars: &mut Vec<crate::app::ScrollBar>, area: Rect, scrolls: crate::app::Scrolls, total: usize, view: usize) {
    if total > view && area.width > 0 {
        let at = Rect { x: area.right() - 1, width: 1, ..area };
        bars.push(crate::app::ScrollBar { at, scrolls, total, view });
    }
}

pub(super) fn scrollbar(f: &mut Frame, area: Rect, total: usize, view: usize, offset: usize, border: Color) {
    if total <= view {
        return;
    }
    let mut sb = ScrollbarState::new(total.saturating_sub(view)).position(offset).viewport_content_length(view);
    f.render_stateful_widget(
        Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(Some("│"))
            .thumb_symbol("┃")
            .track_style(fg(border))
            .thumb_style(fg(border).bold()),
        area,
        &mut sb,
    );
}

pub(super) struct RowCtx {
    pub(super) now: SystemTime,
    /// How much of the size and date shows (1: all; less while two panels switch and
    /// this list became the wide one).
    pub(super) fade: f32,
    /// Width of the size column.
    pub(super) size_w: usize,
    /// The newest and oldest item of the folder, as [`dates::log_age`].
    pub(super) ages: Option<(f64, f64)>,
    /// The biggest item's size: the size bars are drawn against it (None: no bars).
    pub(super) max_size: Option<u64>,
}

/// Where a shortened name was cut (`…`), made easy to spot: the three characters
/// before it fade towards it, like text running under an edge.
pub(super) fn shade_cut(spans: Vec<Span<'static>>, bg: Color) -> Vec<Span<'static>> {
    let mut chars: Vec<(char, Style)> = spans.iter().flat_map(|s| s.content.chars().map(move |c| (c, s.style))).collect();
    let Some(at) = chars.iter().position(|&(c, _)| c == '…') else { return spans };
    for (k, keep) in [(1, 0.3), (2, 0.55), (3, 0.8)] {
        if let Some((c, st)) = at.checked_sub(k).and_then(|i| chars.get_mut(i))
            && !c.is_whitespace()
            && let Some(Color::Rgb(..)) = st.fg
        {
            st.fg = st.fg.map(|f| blend(f, bg, keep));
        }
    }
    // back into runs of one style
    let mut out: Vec<Span<'static>> = Vec::new();
    for (c, st) in chars {
        match out.last_mut() {
            Some(s) if s.style == st => s.content.to_mut().push(c),
            _ => out.push(Span::styled(c.to_string(), st)),
        }
    }
    out
}

/// Columns of the size bar.
pub(super) const BAR_W: usize = 5;
/// Over how many columns of width a list column (size and date, the size bar) fades in once
/// there is room for it.
const RAMP: f32 = 8.0;

/// `part` of `whole` as a bar of `width` columns, in eighths (▏ … █); empty where none.
pub(super) fn size_bar(part: u64, whole: u64, width: usize) -> String {
    let eighths = if whole == 0 { 0 } else { ((part as f64 / whole as f64) * (width * 8) as f64).round() as usize };
    let mut s = "█".repeat(eighths / 8);
    if eighths % 8 > 0 {
        s.push([' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'][eighths % 8]);
    }
    format!("{s:<width$}")
}

/// The list's title: where you are. In a bookmark: its name as a tab, then the folders
/// inside it (`photos ▸ 2024/raw`); elsewhere the path from `~` or `/`. Folders at
/// 80 %, separators at 50 %, the shown folder bold.
pub(super) fn path_title(app: &App, max: usize) -> Vec<Span<'static>> {
    path_title_of(app, &app.cwd, max, if app.reading { 1.0 } else { 0.0 })
}

/// The title for a list of `dir`: its bookmark (or drive) as a tab, then the path in it;
/// `muted`: how far toward the other list's quiet look (0: the active list's, 1: quiet; in
/// between while two panels switch).
///
/// Going into or out of a folder while the path doesn't fit, the shown part of it slides
/// along with the list ([`sliding_path`]): you see which part stays and which comes or goes.
pub(super) fn path_title_of(app: &App, dir: &Path, max: usize, muted: f32) -> Vec<Span<'static>> {
    let p = path_parts(app, dir, muted);
    if p.last_is_head {
        return p.head;
    }
    if dir == app.cwd
        && let Some(turn) = &app.turn
        && let Some(spans) = sliding_path(app, &p, turn, max, muted)
    {
        return spans;
    }
    let dim = |a: f32| blend(TEXT, BASE, a);
    let sep = || Span::styled("/", fg(dim(0.5)));
    let head_w: usize = p.head.iter().map(|s| s.width()).sum();
    let room = max.saturating_sub(head_w + 1);
    let from = first_shown(&p.parts, p.absolute, room);
    let parts = &p.parts;
    let mut spans = p.head.clone();
    if from > 0 {
        spans.push(Span::styled("…", fg(dim(0.5))));
        spans.push(sep());
    } else if p.absolute {
        spans.push(if parts.is_empty() { Span::styled("/", fg(TEXT).bold()) } else { sep() });
    }
    let n = parts.len();
    for (k, part) in parts[from..].iter().enumerate() {
        if k > 0 {
            spans.push(sep());
        }
        if from + k + 1 == n {
            spans.push(Span::styled(trunc(part, room), fg(TEXT).bold()));
            // a trailing slash: it's a folder
            spans.push(sep());
        } else {
            spans.push(Span::styled(part.clone(), fg(dim(0.8))));
        }
    }
    spans
}

/// A path as the title shows it: the bookmark or drive it is in (as a tab), then the
/// folders below it.
struct PathParts {
    head: Vec<Span<'static>>,
    /// Where the head stands (None: no head, the path from `~` or the root).
    root: Option<std::path::PathBuf>,
    parts: Vec<String>,
    /// The parts start at the file system's root ("/" before them).
    absolute: bool,
    /// The folder is the head itself (nothing after the tab).
    last_is_head: bool,
}

fn path_parts(app: &App, dir: &Path, muted: f32) -> PathParts {
    let mut head: Vec<Span<'static>> = Vec::new();
    // a collection: its name as a flat tab (no path: where its file is kept says nothing)
    if dir.extension().is_some_and(|x| x == crate::collection::EXT) && !dir.is_dir() {
        let tab = blend(SURFACE1, blend(LAVENDER, BASE, 0.75), muted);
        let name = crate::collection::name(dir);
        let name = if name == crate::collection::THE { "Collection".to_string() } else { name };
        head.push(Span::styled(format!(" ≡ {name} "), Style::default().fg(BASE).bg(tab).bold()));
        return PathParts { head, root: None, parts: Vec::new(), absolute: false, last_is_head: true };
    }
    // the bookmark or drive the folder is in (the deeper one, when a bookmark is on a drive)
    let space = app.bookmarks.containing(dir).map(|i| &app.bookmarks.list[i]).map(|b| (b.root.clone(), b.name()));
    let drive = app.drives.iter().filter(|d| dir.starts_with(&d.root)).max_by_key(|d| d.root.as_os_str().len());
    let place = match (space, drive) {
        (Some(s), Some(d)) if d.root.as_os_str().len() <= s.0.as_os_str().len() => Some((s.0, s.1, None)),
        (_, Some(d)) => Some((d.root.clone(), d.short_name(), Some(d))),
        (Some(s), None) => Some((s.0, s.1, None)),
        (None, None) => None,
    };
    let root = place.as_ref().map(|(r, _, _)| r.clone());
    let (parts, last_is_head): (Vec<String>, bool) = match place {
        Some((root, name, drive)) => {
            let rel: Vec<String> = dir.strip_prefix(&root).map(|r| r.iter().map(|c| c.to_string_lossy().into_owned()).collect()).unwrap_or_default();
            // the bookmark's name as a tab: dark on its color, a shaded `/` after it (as
            // after every folder in the path), with a pointed end
            let tab = blend(SURFACE1, blend(LAVENDER, BASE, 0.75), muted);
            let ground = Style::default().fg(BASE).bg(tab).bold();
            let shaded = Style::default().fg(blend(BASE, tab, 0.45)).bg(tab).bold();
            match drive.filter(|d| !d.internal) {
                // an external drive: its icon, its letter, then its name shaded (`D:ESD-USB`)
                Some(d) => {
                    let icon = icons().drive;
                    head.push(Span::styled(if icon.is_empty() { " ".to_string() } else { format!(" {icon} ") }, ground));
                    match d.label.split_once(' ') {
                        Some((letter, label)) if letter.len() == 2 && letter.ends_with(':') => {
                            head.push(Span::styled(letter[..1].to_string(), ground));
                            head.push(Span::styled(format!(":{label}"), shaded));
                        }
                        _ => head.push(Span::styled(d.label.trim_end_matches('/').to_string(), ground)),
                    }
                }
                None => head.push(Span::styled(format!(" {}", name.trim_end_matches('/')), ground)),
            }
            head.push(Span::styled("/", Style::default().fg(blend(BASE, tab, 0.55)).bg(tab)));
            head.push(Span::styled(icons().point, fg(tab)));
            if !rel.is_empty() {
                head.push(Span::raw(" "));
            }
            let empty = rel.is_empty();
            (rel, empty)
        }
        None => {
            let t = tilde(dir);
            let mut parts: Vec<String> = t.split('/').map(|p| p.to_string()).collect();
            if t.starts_with('/') {
                // "/" itself, or the root before the first folder
                parts[0] = String::new();
            } else if parts.len() > 1 && parts.last().is_some_and(|p| p.is_empty()) {
                // a drive's root, "C:/": not "C://"
                parts.pop();
            }
            (parts, false)
        }
    };
    // an absolute path starts with "" for the root
    let absolute = parts.first().is_some_and(|p| p.is_empty());
    let parts: Vec<String> = if absolute { parts.into_iter().skip(1).filter(|p| !p.is_empty()).collect() } else { parts };
    PathParts { head, root, parts, absolute, last_is_head }
}

/// The first folder shown when `room` is too little for all: leading ones are dropped
/// ("…/raw"), the last always stays.
fn first_shown(parts: &[String], absolute: bool, room: usize) -> usize {
    let width = |ps: &[String]| ps.iter().map(|p| p.width()).sum::<usize>() + ps.len().saturating_sub(1);
    let mut from = 0;
    while from + 1 < parts.len() && width(&parts[from..]) + usize::from(absolute || from > 0) + if from > 0 { 1 } else { 0 } > room {
        from += 1;
    }
    from
}

/// The path while going into or out of a folder (`turn`), when one path is inside the
/// other under the same head and the shown part changes: a window over the longer path's
/// characters whose start slides from where the old title had it to where the new one has
/// it. The folder entered or left is never cut: going in, it pops in once the slide has
/// made room for it; going out, it pops out at once (and the bright, bold last folder with it). It
/// ends exactly on the still title.
/// None when there is nothing to slide.
fn sliding_path(app: &App, new: &PathParts, turn: &crate::app::Turn, max: usize, muted: f32) -> Option<Vec<Span<'static>>> {
    let t = turn.start.elapsed().as_secs_f32() / app.turn_len().as_secs_f32();
    if t >= 1.0 {
        return None;
    }
    let e = 1.0 - (1.0 - t).powi(3);
    let old = path_parts(app, &turn.from, muted);
    if old.last_is_head || old.root != new.root || old.absolute != new.absolute || old.parts.is_empty() || new.parts.is_empty() {
        return None;
    }
    let (long, short) = if new.parts.len() >= old.parts.len() { (&new.parts, &old.parts) } else { (&old.parts, &new.parts) };
    if long.len() == short.len() || long[..short.len()] != short[..] {
        return None;
    }
    let head_w: usize = new.head.iter().map(|s| s.width()).sum();
    let room = max.saturating_sub(head_w + 1);
    // a name too long for the room is cut: nothing sensible to slide
    if long.iter().any(|p| p.width() + 3 > room) {
        return None;
    }
    let dim = |a: f32| blend(TEXT, BASE, a);
    // the longer path's characters, each with its style; where each folder starts
    // (which folder each character belongs to; None: a slash)
    let mut cells: Vec<(char, Option<usize>)> = Vec::new();
    let mut starts = Vec::with_capacity(long.len());
    for (i, part) in long.iter().enumerate() {
        if i > 0 || new.absolute {
            cells.push(('/', None));
        }
        starts.push(cells.len());
        cells.extend(part.chars().map(|c| (c, Some(i))));
    }
    cells.push(('/', None));
    // a path of `k` folders: where its text ends, and where its title starts showing it
    let end = |k: usize| starts[k - 1] + long[k - 1].chars().count() + 1;
    let start = |k: usize| match first_shown(&long[..k], new.absolute, room) {
        0 => 0,
        from => starts[from],
    };
    let lerp = |a: usize, b: usize| (a as f32 + (b as f32 - a as f32) * e).round() as usize;
    let mut s = lerp(start(old.parts.len()), start(new.parts.len()));
    // going out, the folder left pops out at once; going in, the new one pops in as soon as
    // the slide has made room for it
    // (one character short of the end of the slide is close enough)
    let popped = new.parts.len() < old.parts.len() || s + 1 >= start(new.parts.len());
    if popped && new.parts.len() > old.parts.len() {
        s = start(new.parts.len());
    }
    let last = if popped { new.parts.len() } else { old.parts.len() } - 1;
    let z = end(last + 1);
    // the last folder shown: bold and bright
    let style = |part: Option<usize>| match part {
        None => fg(dim(0.5)),
        Some(i) if i == last => fg(TEXT).bold(),
        Some(_) => fg(dim(0.8)),
    };
    if start(old.parts.len()) == start(new.parts.len()) && start(new.parts.len()) == 0 {
        // it all fits: the still title is fine
        return None;
    }
    let mut spans = new.head.clone();
    // cut: "…/" before what shows (not "…//" where the cut falls on a slash)
    let s = if s > 0 && cells.get(s).is_some_and(|(c, _)| *c == '/') { s + 1 } else { s };
    if s > 0 {
        spans.push(Span::styled("…", fg(dim(0.5))));
        spans.push(Span::styled("/", fg(dim(0.5))));
    }
    // runs of one style
    let mut run = String::new();
    let mut run_st = Style::default();
    for &(c, part) in cells.get(s..z.min(cells.len())).unwrap_or(&[]) {
        let st = style(part);
        if st != run_st && !run.is_empty() {
            spans.push(Span::styled(std::mem::take(&mut run), run_st));
        }
        run_st = st;
        run.push(c);
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, run_st));
    }
    Some(spans)
}

/// A size cell in the configured format.
pub(super) fn size_cell(cfg: &crate::config::Config, bytes: u64, estimate: bool, folder: bool, width: usize, shade: impl Fn(Color) -> Color) -> Vec<Span<'static>> {
    // folders: in parentheses, (12.3G); exact bytes have none, so they're dimmed instead
    if cfg.magnitude_sizes() {
        size_magnitude(bytes, estimate, folder, width, 1.0, shade)
    } else {
        size_spans(bytes, estimate, width, if folder { 0.5 } else { 1.0 }, cfg.size_underline, shade)
    }
}

/// A size with one decimal and a unit (`942`, `12.3k`, `1.2M`, `456.0G`): the decimal
/// points line up, which scans better than significant digits.
/// Returns the number and the unit index (0 bytes, 1 k, 2 M, 3 G, 4 T, 5 P).
pub fn magnitude(bytes: u64) -> (String, usize) {
    if bytes < 1000 {
        return (bytes.to_string(), 0);
    }
    let mut unit = 0;
    let mut v = bytes as f64;
    while v >= 1000.0 && unit < 5 {
        v /= 1000.0;
        unit += 1;
    }
    let fmt = |v: f64| format!("{v:.1}");
    let mut s = fmt(v);
    // 999.97k rounds to "1000.0": that is 1.0M
    if s.parse::<f64>().is_ok_and(|x| x >= 1000.0) && unit < 5 {
        unit += 1;
        s = fmt(v / 1000.0);
    }
    (s, unit)
}

/// The color of a size's magnitude, as in eza: the bigger the unit, the stronger.
pub(super) fn magnitude_color(unit: usize) -> Color {
    match unit {
        0 => blend(TEXT, BASE, 0.45),
        1 => blend(TEXT, BASE, 0.7),
        2 => TEXT,
        3 => blend(PEACH, TEXT, 0.65),
        _ => blend(RED, TEXT, 0.7),
    }
}

/// A size with one decimal, right aligned in `width`, colored by magnitude;
/// the unit letter dimmer. `k` scales the brightness (folders: 0.5). With `bracket` the
/// size is put in parentheses, `(12.3G)`, which don't move the number: the last column
/// is kept for the closing one, and bytes put it where the unit goes.
pub(super) fn size_magnitude(bytes: u64, estimate: bool, bracket: bool, width: usize, k: f32, shade: impl Fn(Color) -> Color) -> Vec<Span<'static>> {
    let (num, unit) = magnitude(bytes);
    let letter = ["", "k", "M", "G", "T", "P"][unit];
    let color = blend(magnitude_color(unit), BASE, k);
    let faint = fg(shade(blend(color, BASE, 0.6)));
    // number, unit column, bracket column
    let text_w = usize::from(estimate) + num.len() + 2;
    let mut spans = vec![Span::raw(" ".repeat(width.saturating_sub(text_w + usize::from(bracket))))];
    if bracket {
        spans.push(Span::styled("(", faint));
    }
    if estimate {
        spans.push(Span::styled("~", faint));
    }
    spans.push(Span::styled(num, fg(shade(color))));
    let tail = match (letter.is_empty(), bracket) {
        (true, true) => ") ".to_string(),
        (true, false) => "  ".to_string(),
        (false, true) => format!("{letter})"),
        (false, false) => format!("{letter} "),
    };
    spans.push(Span::styled(tail, faint));
    spans
}

/// A size in bytes, right aligned in `width`, without separators. Each digit's brightness
/// is its place in its group of three (hundreds 100 %, tens 80 %, ones 70 %), times the
/// group's (80 % for the last group, 5 % more per group towards the front), times `k`
/// (folders: 0.5). With `underline`, the hundreds digit of each group is underlined.
pub(super) fn size_spans(bytes: u64, estimate: bool, width: usize, k: f32, underline: bool, shade: impl Fn(Color) -> Color) -> Vec<Span<'static>> {
    let digits = bytes.to_string();
    let n = digits.len();
    let mut spans = Vec::new();
    spans.push(Span::raw(" ".repeat(width.saturating_sub(n + usize::from(estimate)))));
    if estimate {
        spans.push(Span::styled("~", fg(shade(blend(TEXT, BASE, 0.6 * k)))));
    }
    for (i, c) in digits.chars().enumerate() {
        let pos = n - 1 - i; // 0 for the ones
        let place = [0.7, 0.8, 1.0][pos % 3];
        let group = (0.8 + 0.05 * (pos / 3) as f32).min(1.0);
        let mut st = fg(shade(blend(TEXT, BASE, place * group * k)));
        if underline && pos % 3 == 2 {
            st = st.underlined();
        }
        spans.push(Span::styled(c.to_string(), st));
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
pub(super) fn ext_start(name: &str) -> Option<usize> {
    name.rfind('.').filter(|&i| i > 0 && i + 1 < name.len())
}

/// Where `name`'s extension starts in `shown` (the name, maybe cut in the middle), in
/// characters: None when there's none or the cut took it.
pub(super) fn ext_in(name: &str, shown: &str) -> Option<usize> {
    let ext = &name[ext_start(name)?..];
    shown.ends_with(ext).then(|| shown.chars().count() - ext.chars().count()).filter(|&i| i > 0)
}

/// A name in `style`, its extension (with the dot) at 80 % toward `bg`; cut in the
/// middle to `room` columns, the cut shaded.
pub(super) fn name_spans(name: &str, is_dir: bool, room: usize, style: Style, bg: Color) -> Vec<Span<'static>> {
    let shown = trunc_middle(name, room);
    // (a folder's `/` as quiet as an extension)
    let tail = if is_dir { shown.ends_with('/').then(|| shown.chars().count() - 1) } else { ext_in(name, &shown) };
    let mut spans = match tail {
        Some(at) => {
            let cut = shown.char_indices().nth(at).map_or(shown.len(), |(b, _)| b);
            let ext_fg = style.fg.map_or(SUBTEXT, |c| blend(c, BASE, 0.8));
            vec![Span::styled(shown[..cut].to_string(), style), Span::styled(shown[cut..].to_string(), style.fg(ext_fg))]
        }
        None => vec![Span::styled(shown.clone(), style)],
    };
    if shown != name {
        spans = shade_cut(spans, bg);
    }
    spans
}

/// A row of the list, and how wide its columns at the right are (size, bar, date).
pub(super) fn list_row(app: &App, r: usize, w: usize, ctx: &RowCtx) -> (Line<'static>, usize) {
    let now = ctx.now;
    let e = app.row(r).expect("row in view");
    let matched = app.is_match(r);
    let dim = !app.filter.is_empty() && !matched;
    let selected = app.selection.contains(&e.path);
    let cursor = r == app.cursor;
    // the go-to panel has the focus: the cursor faded, not lifted
    let quiet = cursor && matches!(app.mode, Mode::History(_)) && !app.reading;
    let mut bg = match (selected, cursor) {
        (true, true) if quiet => blend(YELLOW, BASE, SELECT_TINT + 0.04),
        (true, true) => blend(YELLOW, BASE, 0.30),
        (true, false) => blend(YELLOW, BASE, SELECT_TINT),
        (false, true) if quiet => blend(LAVENDER, BASE, QUIET_CURSOR_TINT),
        (false, true) => cursor_bg(),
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
    let icon_color = if e.broken { RED } else { crate::theme::file_color(&e.name, e.kind) };
    let name_base = if e.broken {
        RED
    } else if selected {
        YELLOW
    } else {
        name_tint(e.kind)
    };
    // git: ignored items dimmed like hidden ones; changes marked beside the size
    let git = app.git.as_deref();
    let ignored = git.is_some_and(|g| g.ignored(&e.path));
    // hidden at 55 %; ignored by git: labeled, and at 75 % (icon too) where the ignoring
    // starts (inside an ignored folder every row is: dimming them all says nothing)
    let ignored_here = ignored && !git.is_some_and(|g| g.ignored(&app.cwd));
    let name_color = shade(if e.hidden && !selected {
        blend(name_base, BASE, 0.55)
    } else if ignored_here && !selected {
        blend(name_base, BASE, 0.75)
    } else {
        name_base
    });

    let size_w = ctx.size_w;
    // inside an archive a folder's size comes from its index
    let known = if e.is_dir && app.archive.is_none() { app.sizes.get(&e.path) } else { crate::sizes::Size::Exact(e.size) };
    let bytes = match known {
        crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => Some(b),
        _ => None,
    };
    let size = match known {
        crate::sizes::Size::Exact(b) => size_cell(&app.cfg, b, false, e.is_dir, size_w, shade),
        crate::sizes::Size::Estimate(b) => size_cell(&app.cfg, b, true, true, size_w, shade),
        crate::sizes::Size::Scanning => vec![Span::styled(format!("{:>size_w$}", "…"), fg(shade(blend(TEXT, BASE, 0.3))))],
        crate::sizes::Size::Unknown => vec![Span::raw(" ".repeat(size_w))],
    };
    let date = e.modified.map(|t| dates::list(t, now)).unwrap_or_default();
    // the folder's newest date brightest, its oldest dimmest
    let fresh = dates::freshness(e.modified, now, ctx.ages);
    // a column that just got room fades in over the next RAMP columns of width (and out the
    // same way as the list narrows: in a transition, or as the window is resized)
    let ramp = |at: usize| ((w + 1).saturating_sub(at) as f32 / RAMP).min(1.0);
    // reading a file (or too narrow for the columns, beside command output): names only
    let cols_at = size_w + 2 + 16 + 1 + 24;
    let (right_w, cols_k) = if app.reading || w < cols_at { (0, 0.0) } else { (size_w + 2 + 16 + 1, ramp(cols_at)) };
    // the size bar, when there's room for it too
    let bar_at = right_w + BAR_W + 1 + 32;
    let (bar_w, bar_k) = match ctx.max_size {
        // (not in a collection: its rows come from anywhere, so their sizes compare nothing)
        Some(_) if right_w > 0 && w >= bar_at && app.collection.is_none() => (BAR_W + 1, ramp(bar_at)),
        _ => (0, 0.0),
    };
    // the git mark: two columns, in a repository
    let git_w = if right_w > 0 && git.is_some() { 2 } else { 0 };
    let right_w = right_w + bar_w + git_w;

    let icon = file_icon(&e.name, e.kind);
    let busy = app.busy(&e.path);
    let mut spans = vec![
        // in a queued operation: its mark in the gutter before the icon (a selected row
        // keeps its bar; the cursor's row shows by its background)
        match busy {
            Some(now) if !selected => busy_mark(now, bg),
            // inside a selected folder: taken along by what's done to it
            _ if !selected && app.selected_through(&e.path).is_some() => Span::styled("•", fg(blend(YELLOW, bg, 0.7))),
            _ if quiet && !selected => Span::styled("▌", fg(blend(LAVENDER, BASE, 0.4))),
            _ => row_mark(selected, cursor),
        },
        Span::styled(icon.to_string(), fg(shade(if ignored_here { blend(icon_color, BASE, 0.75) } else { icon_color }))),
        // the focused file's content is here too (a folder: somewhere inside): a green dot
        // in the gap after the icon
        if app.twin(&e.path) { Span::styled("•", fg(shade(TEAL))) } else { Span::raw(" ") },
    ];
    let mut name = e.name.clone();
    if e.is_dir {
        name.push('/');
    }
    // an empty folder says so; one with only (empty) folders below, once counted, too
    // in a collection: a path that is gone says so
    let what = if e.broken && app.collection.is_some() {
        Some("gone")
    } else if e.empty {
        Some("empty")
    } else if e.is_dir && matches!(app.sizes.get(&e.path), crate::sizes::Size::Exact(_)) && app.sizes.files(&e.path) == Some(0) {
        Some("no files")
    } else if let Some(Some(what)) = app.enterable.get(&e.path) {
        Some(match *what {
            "snapshot" => "snapshot",
            "collection" => "collection",
            _ => "zip",
        })
    } else if ignored_here || (ignored && e.is_dir) {
        // (files inside an ignored folder: the title says it, not every row)
        Some("ignored")
    } else {
        None
    };
    // then what's unusual about its permissions; the ones worth a second look in peach
    // in a collection: where each row is, before its name (rows come from anywhere), as
    // the search shows its hits: the folders shaded
    let folder = app.collection.as_ref().and_then(|_| e.path.parent()).map(|p| format!("{}/", crate::ui::tilde(p).trim_end_matches('/')));
    let mut words: Vec<(&str, bool)> = what.map(|w| (w, false)).into_iter().collect();
    if app.cfg.permission_marks {
        words.extend(e.perm.words());
    }
    let hint_w = if words.is_empty() { 0 } else { 4 + words.iter().map(|(w, _)| w.width()).sum::<usize>() + 2 * (words.len() - 1) };
    // the same content is in another folder too (the duplicate index said so)
    // (the focused row only: after a backup every file has one, and a mark on each says
    // nothing; where they are shows as teal dots and ticks in the lists)
    let copied = cursor && app.has_copies.contains(&e.path) && app.collection.is_none();
    // narrow: the notes go before the name gets short (at least 10 of its characters stay)
    let room = w.saturating_sub(right_w + 1 + icon.width() + 1 + 1 + usize::from(app.enterable.contains_key(&e.path)) + 2 * usize::from(copied));
    let name_w = e.name.width() + usize::from(e.is_dir);
    let hint_w = if hint_w > 0 && room < hint_w + name_w.min(10) {
        words.clear();
        0
    } else {
        hint_w
    };
    let name_room = w.saturating_sub(right_w + 1 + icon.width() + 1 + 1 + hint_w + usize::from(app.enterable.contains_key(&e.path)) + 2 * usize::from(copied));
    // the folder gets what the name leaves, folded as the search folds its paths
    let folder = folder.map(|f| crate::ui::folder_spans(&f, &name, name_room, fg(shade(blend(name_color, BASE, 0.5))), bg)).unwrap_or_default();
    let name_room = name_room.saturating_sub(folder.iter().map(|s| s.width()).sum());
    spans.extend(folder);
    let shown = trunc_middle(&name, name_room);
    let mut style = fg(name_color);
    if e.is_dir {
        style = style.add_modifier(Modifier::BOLD);
    }
    // the extension (with its dot) at 80 %; the filter's matched characters underlined
    // (only when the name wasn't cut)
    let ext_style = style.fg(blend(name_color, BASE, 0.8));
    // (a folder's `/` as quiet as an extension)
    let ext_at = if e.is_dir { shown.ends_with('/').then(|| shown.chars().count() - 1) } else { ext_in(&name, &shown) };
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
    if shown != name {
        spans = shade_cut(spans, bg);
    }
    // an archive or snapshot: it opens as a folder
    if app.enterable.contains_key(&e.path) {
        spans.push(Span::styled("/", fg(shade(blend(MAUVE, bg, 0.7)))));
    }
    if e.is_symlink {
        spans.push(Span::styled(format!(" {}", icons().link), fg(shade(OVERLAY0))));
    }
    if copied {
        spans.push(Span::styled(" ≡", fg(shade(blend(TEAL, bg, 0.75)))));
    }
    if !words.is_empty() {
        // over the row's own background (the cursor's, a selection's), so it reads on any
        let dim = fg(shade(blend(TEXT, bg, 0.4))).italic();
        spans.push(Span::styled("  (", dim));
        for (i, (w, warn)) in words.iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled(", ", dim));
            }
            spans.push(Span::styled(w.to_string(), if *warn { fg(shade(blend(PEACH, bg, 0.85))).italic() } else { dim }));
        }
        spans.push(Span::styled(")", dim));
    }
    if e.is_dir && app.has_selection_below(&e.path) {
        spans.push(Span::styled(" ●", fg(YELLOW)));
    }
    let used: usize = spans.iter().map(|s| s.width()).sum();
    let pad = w.saturating_sub(used + right_w);
    spans.push(Span::raw(" ".repeat(pad)));
    if app.reading {
        if cursor && !quiet {
            lift_row(&mut spans);
        }
        return (Line::from(spans).style(Style::default().bg(bg)), 0);
    }
    let mut right = Vec::new();
    if git_w > 0 {
        use crate::git::Level;
        right.push(match git.and_then(|g| g.mark(&e.path, e.is_dir)) {
            Some(m) => {
                let c = match m.level {
                    Level::Conflict => RED,
                    Level::Changed => PEACH,
                    Level::Untracked => TEAL,
                    Level::Staged => GREEN,
                };
                Span::styled(format!("{} ", m.ch), fg(shade(c)).bold())
            }
            None => Span::raw("  "),
        });
    }
    right.extend(size);
    // the size bar, right of the size
    if bar_w > 0 {
        let bar = bytes.zip(ctx.max_size).map_or_else(|| " ".repeat(BAR_W), |(b, m)| size_bar(b, m, BAR_W));
        right.push(Span::raw(" "));
        // over the row's own ground (the cursor's, a selection's): lighter than it, always
        let mut bar = Span::styled(bar, fg(shade(blend(if e.is_dir { BLUE } else { SUBTEXT }, bg, 0.18))));
        fade_spans(std::slice::from_mut(&mut bar), bg, bar_k);
        right.push(bar);
    }
    right.push(Span::raw("  "));
    right.push(Span::styled(format!("{date:>16} "), fg(shade(blend(TEXT, BASE, fresh)))));
    fade_spans(&mut right, bg, ctx.fade.min(cols_k));
    let fixed: usize = right.iter().map(|s| s.content.width()).sum();
    spans.extend(right);
    if cursor && !quiet {
        lift_row(&mut spans);
    }
    (Line::from(spans).style(Style::default().bg(bg)), fixed)
}

/// How far the active list has come in getting wider (eased, 0 to 1); None when it isn't.
pub(super) fn across(app: &App) -> Option<f32> {
    app.anim.widening(if app.active_left { super::layout::PanelId::ListLeft } else { super::layout::PanelId::ListRight })
}

/// Fade spans toward the background `bg`: `k` 1 as they are, 0 gone.
pub(super) fn fade_spans(spans: &mut [Span<'static>], bg: Color, k: f32) {
    if k >= 1.0 {
        return;
    }
    for s in spans {
        if let Some(c) = s.style.fg {
            s.style = s.style.fg(blend(c, bg, k));
        }
    }
}

/// An item in a queued operation, one column (the gutter before the icon): a spinner
/// while it's worked on, a quiet dot while it waits.
pub(super) fn busy_mark(now: bool, bg: Color) -> Span<'static> {
    if now {
        const SPIN: [char; 8] = ['⣾', '⣽', '⣻', '⢿', '⡿', '⣟', '⣯', '⣷'];
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        Span::styled(SPIN[(ms / 100 % 8) as usize].to_string(), fg(YELLOW))
    } else {
        Span::styled("·", fg(blend(YELLOW, bg, 0.6)).bold())
    }
}

/// The color of a drive's free space, `share` of it free: orange below `low`, red below a
/// third of that.
pub(super) fn free_color(share: f64, low: f64) -> Color {
    if share < low / 3.0 {
        RED
    } else if share < low {
        PEACH
    } else {
        OVERLAY0
    }
}
