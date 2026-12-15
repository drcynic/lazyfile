//! What files are made of: the extension bar and list, the size histogram.
use super::*;

/// Colors for the extension bar, in order (the rest is gray).
pub(super) const EXT_COLORS: [Color; 6] = [BLUE, PEACH, GREEN, MAUVE, TEAL, PINK];

/// While searching: what the matches are made of. Extensions and size rows are
/// filters: click to narrow the list, click again to widen it. Returns the rows used.
/// (row, columns or the whole row, what a click does)
pub(super) type Click = (u16, Option<(u16, u16)>, Facet);

/// What files are made of, to draw: extensions (most first) and size buckets.
pub(super) struct StatsView<'a> {
    pub(super) exts: &'a [(String, usize, u64)],
    pub(super) sizes: [usize; crate::search::SIZE_BUCKETS],
    /// Four steps per bucket, when known: four thin bars per row.
    pub(super) fine: Option<&'a [usize]>,
    pub(super) ext_active: Option<&'a str>,
    pub(super) size_active: Option<usize>,
    /// List every extension, not only the most common.
    pub(super) all_exts: bool,
    /// Offer "show N more" / "show less".
    pub(super) more: bool,
    /// First row shown while all are listed.
    pub(super) ext_offset: usize,
}

/// The extension bar and list, and the size histogram, in at most `height` rows of
/// `width` columns; with the clickable rows.
pub(super) fn stats_lines(v: &StatsView, width: usize, height: usize) -> (Vec<Line<'static>>, Vec<Click>) {
    let ext_total: usize = v.exts.iter().map(|e| e.1).sum();
    let Some(total) = std::num::NonZeroUsize::new(ext_total) else { return (Vec::new(), Vec::new()) };
    let buckets = match (v.sizes.iter().position(|&n| n > 0), v.sizes.iter().rposition(|&n| n > 0)) {
        (Some(a), Some(b)) => b - a + 1,
        _ => 0,
    };
    // wide enough: extensions and sizes side by side
    let two = width >= 44;
    let (ew, sw) = if two { ((width - 2) / 2, width - 2 - (width - 2) / 2) } else { (width, width) };
    let ext_room = if two { height.saturating_sub(1).max(buckets + 1) } else { height.saturating_sub(1 + 2 + buckets) };
    let (elines, eclicks) = ext_lines(v, ew, ext_room, total);
    let (slines, sclicks) = size_lines(v, sw);
    let mut lines: Vec<Line<'static>> = vec![Line::raw("")];
    let mut clicks: Vec<Click> = Vec::new();
    if two {
        // whole-row clicks become column clicks; line styles (the active row) move to the spans
        let flat = |l: &Line<'static>, w: usize| -> Vec<Span<'static>> {
            let mut spans: Vec<Span<'static>> = l.spans.iter().map(|sp| Span::styled(sp.content.clone(), l.style.patch(sp.style))).collect();
            let used: usize = spans.iter().map(|sp| sp.width()).sum();
            spans.push(Span::styled(" ".repeat(w.saturating_sub(used)), l.style));
            spans
        };
        for i in 0..elines.len().max(slines.len()) {
            let mut spans = elines.get(i).map(|l| flat(l, ew)).unwrap_or_else(|| vec![Span::raw(" ".repeat(ew))]);
            spans.push(Span::raw("  "));
            if let Some(l) = slines.get(i) {
                spans.extend(flat(l, sw));
            }
            lines.push(Line::from(spans));
        }
        clicks.extend(eclicks.into_iter().map(|(r, x, f)| (r + 1, Some(x.unwrap_or((0, ew as u16))), f)));
        clicks.extend(sclicks.into_iter().map(|(r, x, f)| (r + 1, Some(x.map(|(a, w)| (a + ew as u16 + 2, w)).unwrap_or((ew as u16 + 2, sw as u16))), f)));
    } else {
        let top = lines.len() as u16;
        clicks.extend(eclicks.into_iter().map(|(r, x, f)| (r + top, x, f)));
        lines.extend(elines);
        lines.push(Line::raw(""));
        let top = lines.len() as u16;
        clicks.extend(sclicks.into_iter().map(|(r, x, f)| (r + top, x, f)));
        lines.extend(slines);
    }
    lines.truncate(height);
    clicks.retain(|c| (c.0 as usize) < lines.len());
    (lines, clicks)
}

/// The extension bar and list in `width` columns and at most `height` rows.
pub(super) fn ext_lines(v: &StatsView, width: usize, height: usize, total: std::num::NonZeroUsize) -> (Vec<Line<'static>>, Vec<Click>) {
    let dim = |a: f32| fg(blend(TEXT, BASE, a));
    let ext_total = total.get();
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut clicks: Vec<Click> = Vec::new();
    let color_of = |k: usize| if k < EXT_COLORS.len() { blend(EXT_COLORS[k], BASE, 0.8) } else { blend(TEXT, BASE, 0.3) };
    let label = |e: &str| if e.is_empty() { "(none)".to_string() } else { format!(".{e}") };
    lines.push(section_title("Extensions", width as u16, None));
    // the bar: each extension's share of the files, like GitHub's language bar
    let colored = v.exts.len().min(EXT_COLORS.len());
    let mut cells: Vec<Span> = Vec::new();
    let (mut used, mut acc) = (0usize, 0usize);
    let bar_y = lines.len() as u16;
    for (k, e) in v.exts.iter().take(colored).enumerate() {
        acc += e.1;
        let end = (acc * width + ext_total / 2) / total;
        if end > used {
            cells.push(Span::styled("▆".repeat(end - used), fg(color_of(k))));
            clicks.push((bar_y, Some((used as u16, (end - used) as u16)), Facet::Ext(e.0.clone())));
            used = end;
        }
    }
    if used < width {
        cells.push(Span::styled("▆".repeat(width - used), dim(0.3)));
    }
    lines.push(Line::from(cells));
    // the rows: the most common, or all of them; the active one always
    let room = height.saturating_sub(lines.len() + usize::from(v.more)).max(3);
    let limit = if v.all_exts { room } else { colored.min(room) };
    // all listed: scrolled by the wheel
    let from = if v.all_exts { v.ext_offset.min(v.exts.len().saturating_sub(limit)) } else { 0 };
    let mut rows: Vec<usize> = (from..v.exts.len().min(from + limit)).collect();
    if let Some(k) = v.ext_active.and_then(|x| v.exts.iter().position(|e| e.0 == x))
        && !rows.contains(&k)
    {
        rows.pop();
        rows.push(k);
    }
    let count_w = rows.iter().map(|&k| v.exts[k].1.to_string().width()).max().unwrap_or(1);
    for k in rows.iter().copied() {
        let e = &v.exts[k];
        let active = v.ext_active == Some(e.0.as_str());
        let pct = format!("{:>3}%", (e.1 * 100 + ext_total / 2) / total);
        let count = format!("{:>count_w$}", e.1);
        let room = width.saturating_sub(2 + pct.width() + 1 + count.width() + 1);
        let name = trunc(&label(&e.0), room);
        let pad = width.saturating_sub(2 + name.width() + pct.width() + 1 + count.width());
        let mut line = Line::from(vec![
            Span::styled(if active { "▌ " } else { "● " }, fg(if active { PEACH } else { color_of(k) })),
            Span::styled(name, if active { fg(TEXT).bold() } else { fg(SUBTEXT) }),
            Span::raw(" ".repeat(pad)),
            Span::styled(pct, dim(0.6)),
            Span::styled(format!(" {count}"), fg(TEXT)),
        ]);
        if active {
            line = line.style(Style::default().bg(SURFACE0));
        }
        clicks.push((lines.len() as u16, None, Facet::Ext(e.0.clone())));
        lines.push(line);
    }
    let hidden = v.exts.len().saturating_sub(rows.len());
    if v.more && (hidden > 0 || v.all_exts) {
        let text = if v.all_exts {
            if hidden > 0 { format!("  show less · {} of {} (scroll)", rows.len(), v.exts.len()) } else { "  show less".to_string() }
        } else {
            format!("  show {hidden} more")
        };
        clicks.push((lines.len() as u16, None, Facet::MoreExts));
        lines.push(Line::styled(text, fg(blend(PEACH, BASE, 0.8))));
    }
    (lines, clicks)
}

/// Up to four thin bars in one row of braille, one per dot row, top to bottom: two dots
/// per column across, scaled to `max`.
pub(super) fn fine_bar(steps: &[usize], max: usize, width: usize) -> String {
    // dot bits by row: left column 0x01 0x02 0x04 0x40, right column 0x08 0x10 0x20 0x80
    const LEFT: [u32; 4] = [0x01, 0x02, 0x04, 0x40];
    const RIGHT: [u32; 4] = [0x08, 0x10, 0x20, 0x80];
    let halves: Vec<usize> = steps.iter().map(|&n| (n * width * 2).div_ceil(max.max(1))).collect();
    let cols = halves.iter().copied().max().unwrap_or(0).div_ceil(2);
    (0..cols)
        .map(|c| {
            let mut bits = 0u32;
            for (row, &h) in halves.iter().enumerate().take(4) {
                if h > 2 * c {
                    bits |= LEFT[row];
                }
                if h > 2 * c + 1 {
                    bits |= RIGHT[row];
                }
            }
            char::from_u32(0x2800 + bits).unwrap_or(' ')
        })
        .collect()
}

/// The size histogram, a bar per factor of ten, in `width` columns.
pub(super) fn size_lines(v: &StatsView, width: usize) -> (Vec<Line<'static>>, Vec<Click>) {
    let dim = |a: f32| fg(blend(TEXT, BASE, a));
    let mut lines: Vec<Line<'static>> = vec![section_title("Sizes", width as u16, None)];
    let mut clicks: Vec<Click> = Vec::new();
    let mut first = v.sizes.iter().position(|&n| n > 0).unwrap_or(0);
    let mut last = v.sizes.iter().rposition(|&n| n > 0).unwrap_or(0);
    if let Some(b) = v.size_active {
        first = first.min(b);
        last = last.max(b);
    }
    let max = v.sizes.iter().copied().max().unwrap_or(1).max(1);
    // four steps per row when they add up (else one bar per row)
    const N: usize = crate::search::FINE_STEPS;
    let fine = v.fine.filter(|f| f.len() == v.sizes.len() * N && (0..v.sizes.len()).all(|b| f[b * N..b * N + N].iter().sum::<usize>() == v.sizes[b]));
    let fine_max = fine.map_or(1, |f| f.iter().copied().max().unwrap_or(1).max(1));
    let count_w = v.sizes.iter().map(|&n| n.to_string().width()).max().unwrap_or(1);
    for (b, &n) in v.sizes.iter().enumerate().take(last + 1).skip(first) {
        let active = v.size_active == Some(b);
        let count = format!("{:>count_w$}", n);
        let bar_w = width.saturating_sub(6 + 1 + count_w);
        // dotted (braille), two steps per column: lighter than solid blocks
        let bar = match fine {
            Some(f) => fine_bar(&f[b * N..b * N + N], fine_max, bar_w),
            None => {
                let halves = (n * bar_w * 2).div_ceil(max);
                format!("{}{}", "⣿".repeat(halves / 2), if halves % 2 == 1 { "⡇" } else { "" })
            }
        };
        let pad = width.saturating_sub(6 + bar.width() + count.width());
        let mut line = Line::from(vec![
            Span::styled(format!("{:>5} ", crate::search::SIZE_LABELS[b]), if active { fg(PEACH).bold() } else { dim(0.6) }),
            Span::styled(bar, fg(blend(magnitude_color((b + 1) / 3), BASE, 0.7))),
            Span::raw(" ".repeat(pad)),
            Span::styled(count, fg(TEXT)),
        ]);
        if active {
            line = line.style(Style::default().bg(SURFACE0));
        }
        clicks.push((lines.len() as u16, None, Facet::Size(b)));
        lines.push(line);
    }
    (lines, clicks)
}

pub(super) fn draw_search_summary(f: &mut Frame, area: Rect, app: &mut App) -> u16 {
    let Some(s) = app.search() else { return 0 };
    if area.height < 3 {
        return 0;
    }
    let sum = &s.summary;
    let width = area.width as usize;
    let dim = |a: f32| fg(blend(TEXT, BASE, a));
    let mut clicks: Vec<Click> = Vec::new();
    let mut lines = vec![section_title("Matches", area.width, None)];
    lines.push(Line::from(vec![Span::styled(sum.files.to_string(), fg(TEXT).bold()), Span::styled(" files · ", dim(0.6)), Span::styled(human_size(sum.bytes), fg(TEXT).bold())]));
    if s.ext_filter.is_none() && s.size_filter.is_none() {
        lines.push(Line::from(vec![Span::styled(sum.dirs.to_string(), fg(TEXT).bold()), Span::styled(" folders", dim(0.6))]));
    } else {
        lines.push(Line::styled("filtered: click to widen", fg(PEACH)));
    }
    let view = StatsView {
        exts: &sum.exts,
        sizes: sum.sizes,
        fine: Some(&sum.fine),
        ext_active: s.ext_filter.as_deref(),
        size_active: s.size_filter,
        all_exts: s.all_exts,
        more: true,
        ext_offset: s.ext_offset,
    };
    let top = lines.len() as u16;
    let (more_lines, more_clicks) = stats_lines(&view, width, (area.height as usize).saturating_sub(lines.len()));
    // extension rows on screen (whole-row clicks), for the wheel to stop at the end
    let ext_rows = more_clicks.iter().filter(|c| c.1.is_none() && matches!(c.2, Facet::Ext(_))).count();
    lines.extend(more_lines);
    clicks.extend(more_clicks.into_iter().map(|(r, x, f)| (r + top, x, f)));
    lines.truncate(area.height as usize);
    let h = lines.len() as u16;
    f.render_widget(Paragraph::new(lines), area);
    app.hits.ext_rows = ext_rows;
    for (row, span, facet) in clicks {
        if row < h {
            let (x, w) = span.map(|(x, w)| (area.x + x, w)).unwrap_or((area.x, area.width));
            app.hits.facets.push((Rect { x, y: area.y + row, width: w, height: 1 }, facet));
        }
    }
    h
}
