//! The preview.
use super::*;

pub(super) fn draw_preview(f: &mut Frame, area: Rect, app: &mut App) {
    app.hits.preview = Rect::default();
    app.hits.preview_facets.clear();
    let panel = area;
    // no frame: the room goes to the content; rows line up with the list's
    let inner = Rect { x: area.x + 2, y: area.y + 1, width: area.width.saturating_sub(4), height: area.height.saturating_sub(2) };
    if let Some(p) = &app.picker {
        let fs = p.font_size();
        app.preview_px = (inner.width as u32 * fs.width as u32, inner.height as u32 * fs.height as u32);
    }
    let area = inner;
    if app.cmd_output_shown() {
        return draw_command_output(f, area, app);
    }
    if matches!(app.mode, Mode::Edit(_)) {
        // editing: the panel gets the focus outline (the list's is dimmed while reading)
        f.render_widget(panel_block(LAVENDER), panel);
        draw_editor(f, area, app);
        return;
    }
    let Some(e) = app.preview_entry() else { return };
    let width = area.width as usize;
    // the same content elsewhere (the duplicate index): a section of its own at the bottom,
    // the whole path a row each (it comes late: the rows above don't move for it)
    // (copies on an external drive left out, unless this file is on that drive too: a
    // backup stick says nothing about where things are here)
    let external = |p: &Path| app.drives.iter().find(|d| !d.internal && p.starts_with(&d.root)).map(|d| d.root.clone());
    let here = external(&e.path);
    let copies: Vec<std::path::PathBuf> = app.copies.as_ref().filter(|(p, _)| *p == e.path).map(|(_, c)| c.iter().filter(|c| external(c).is_none_or(|r| Some(r) == here)).cloned().collect()).unwrap_or_default();
    let area = match Some(&copies).filter(|c| !c.is_empty()) {
        Some(copies) if area.height > 8 => {
            let n = copies.len();
            // two lines each: its folder (whole, folded only when it must be), then its name
            let rows = n.min(5).min((area.height as usize - 6) / 4).max(1);
            let mut also = vec![section_title("Also in", area.width, Some(n))];
            for c in copies.iter().take(rows) {
                let name = c.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let folder = format!("{}/", crate::ui::tilde(c.parent().unwrap_or(c)).trim_end_matches('/'));
                let chars: Vec<char> = folder.chars().collect();
                let shown: String = crate::ui::fold_path(&folder, width).into_iter().map(|a| a.map_or('…', |i| chars[i])).collect();
                also.push(Line::from(list::shade_cut(vec![Span::styled(shown, fg(TEAL))], BASE)));
                // the same name as this one: quieter (the folder is what differs)
                let same = c.file_name() == e.path.file_name();
                also.push(Line::from(vec![Span::raw("  "), Span::styled(trunc_middle(&name, width.saturating_sub(2)), fg(if same { OVERLAY0 } else { TEXT }))]));
            }
            if n > rows {
                also.push(Line::styled(format!("and {} more · :collect_copies lists them", n - rows), fg(OVERLAY0)));
            }
            let h = also.len() as u16;
            f.render_widget(Paragraph::new(also), Rect { y: area.y + area.height - h, height: h, ..area });
            Rect { height: area.height - h - 1, ..area }
        }
        _ => area,
    };
    let mut lines = vec![Line::from(vec![
        Span::styled(format!("{} ", file_icon(&e.name, e.kind)), fg(crate::theme::file_color(&e.name, e.kind))),
        Span::styled(trunc(&e.name, width.saturating_sub(3)), fg(if app.reading { LAVENDER } else { TEXT }).bold()),
    ])];
    let kv = |k: &str, v: String| {
        Line::from(vec![Span::styled(format!("{k:<10}"), fg(OVERLAY0)), Span::styled(trunc(&v, width.saturating_sub(10)), fg(SUBTEXT))])
    };
    lines.push(Line::raw(""));
    // a search hit: its whole folder, wrapped (the list folds long paths in the middle)
    if matches!(app.mode, Mode::Search(_))
        && let Some(dir) = e.path.parent()
    {
        let text = format!("{}/", tilde(dir).trim_end_matches('/'));
        let room = width.saturating_sub(10).max(10);
        for (n, part) in wrap_path(&text, room).into_iter().enumerate() {
            let label = if n == 0 { "Folder" } else { "" };
            // the separators shaded, as in the list
            let mut spans = vec![Span::styled(format!("{label:<10}"), fg(OVERLAY0))];
            for piece in part.split_inclusive('/') {
                let (name, slash) = piece.strip_suffix('/').map_or((piece, ""), |n| (n, "/"));
                spans.push(Span::styled(name.to_string(), fg(SUBTEXT)));
                if !slash.is_empty() {
                    spans.push(Span::styled("/", fg(blend(SUBTEXT, BASE, 0.5))));
                }
            }
            lines.push(Line::from(spans));
        }
    }
    if !e.is_dir {
        // small files: just the bytes ("102 bytes", not "102 (102 bytes)")
        let short = human_size(e.size);
        if short == e.size.to_string() {
            lines.push(kv("Size", format!("{} {}", e.size, if e.size == 1 { "byte" } else { "bytes" })));
        } else {
            // the exact count shaded, like the age after the date
            let mut l = kv("Size", short);
            l.spans.push(Span::styled(format!(" ({} bytes)", group_digits(e.size)), fg(OVERLAY0)));
            lines.push(l);
        }
    } else {
        match app.sizes.get(&e.path) {
            crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => {
                match app.sizes.files(&e.path) {
                    // nothing below: no "0 in 0 files"
                    Some(0) => lines.push(kv("Total", "no files below".into())),
                    files => {
                        // "7.0G in 10561 files", the little words shaded
                        let mut spans = vec![Span::styled(format!("{:<10}", "Total"), fg(OVERLAY0)), Span::styled(crate::sizes::label(app.sizes.get(&e.path)), fg(SUBTEXT))];
                        if let Some(n) = files {
                            spans.push(Span::styled(" in ", fg(OVERLAY0)));
                            spans.push(Span::styled(n.to_string(), fg(SUBTEXT)));
                            spans.push(Span::styled(if n == 1 { " file" } else { " files" }, fg(OVERLAY0)));
                        } else {
                            // the part counted so far
                            spans.push(Span::styled(" so far, counting…", fg(OVERLAY0)));
                        }
                        // from the drive's index, not counted yet: how old that is
                        if let Some(t) = app.sizes.index_age(&e.path) {
                            spans.push(Span::styled(format!(" · index {}", dates::ago(t, std::time::SystemTime::now())), fg(OVERLAY0)));
                        }
                        lines.push(Line::from(spans));
                    }
                }
                let _ = b;
            }
            crate::sizes::Size::Scanning => lines.push(kv("Total", "counting…".into())),
            crate::sizes::Size::Unknown => {}
        }
        // on a drive with an index: how far it is
        if let Some((state, saved)) = app.sizes.index_state(&e.path) {
            use crate::sizes::IndexState;
            let ago = saved.map(|t| format!(" · saved {}", dates::ago(t, std::time::SystemTime::now()))).unwrap_or_default();
            lines.push(kv(
                "Index",
                match state {
                    IndexState::Complete => format!("complete{ago}"),
                    IndexState::Filling => "unfinished, filling in the gaps…".into(),
                    IndexState::Unfinished => "unfinished · :index_drive counts it".into(),
                },
            ));
        }
    }
    if let Some(t) = e.modified {
        let ago = dates::ago(t, std::time::SystemTime::now());
        let mut l = kv("Modified", dates::long(t));
        if width > 10 + 19 + ago.width() + 3 {
            l.spans.push(Span::styled(format!(" ({ago})"), fg(OVERLAY0)));
        }
        lines.push(l);
    }
    // permissions (Unix): the whole mode, and the owner when it isn't you
    if let Some(mode) = e.mode {
        let mut l = kv("Mode", crate::listing::mode_text(mode));
        if let Some(o) = crate::listing::other_owner(e.uid) {
            l.spans.push(Span::styled(format!(" · {o}"), fg(OVERLAY0)));
        }
        lines.push(l);
    }
    if e.is_symlink {
        let target = std::fs::read_link(&e.path).map(|t| t.display().to_string()).unwrap_or_default();
        lines.push(kv(if e.broken { "Broken" } else { "Link to" }, target));
    }
    let preview = app.preview.clone().filter(|p| p.path == e.path);
    if let Some(p) = &preview {
        // beside the list (not reading): the length instead of the seek bar (scrubbing is
        // for the wide view); the same row several times once, counted (four audio tracks)
        let mut facts: Vec<(String, String, usize)> = Vec::new();
        for (k, v) in &p.facts {
            let (k, v) = match v.rsplit_once(" / ") {
                Some((_, d)) if k == "At" && !app.reading => ("Duration".to_string(), d.to_string()),
                _ => (k.clone(), v.clone()),
            };
            match facts.last_mut() {
                Some((lk, lv, n)) if *lk == k && *lv == v => *n += 1,
                _ => facts.push((k, v, 1)),
            }
        }
        for (k, v, n) in facts {
            lines.push(kv(&k, if n > 1 { format!("{n} × {v}") } else { v }));
        }
    }
    // the next picture still being made: the one before stays where it was (its fact
    // rows left empty, so it doesn't jump) until the new one is there
    let before = if preview.is_none() && !e.is_dir { app.picture_before() } else { None };
    if let Some((_, rows)) = &before {
        lines.extend(std::iter::repeat_n(Line::raw(""), *rows));
    }
    // a folder: what everything below it is made of (collected by the size scanner)
    if e.is_dir
        && let Some(st) = app.sizes.stats(&e.path)
        && st.sizes.iter().any(|&n| n > 0)
    {
        let exts = st.sorted_exts();
        let mut sizes = [0usize; crate::search::SIZE_BUCKETS];
        for (a, b) in sizes.iter_mut().zip(st.sizes) {
            *a = b as usize;
        }
        let fine: Vec<usize> = st.fine.iter().map(|&b| b as usize).collect();
        let view = StatsView { exts: &exts, sizes, fine: Some(&fine), ext_active: None, size_active: None, all_exts: false, more: false, ext_offset: 0 };
        // the room it needs, leaving a few rows for the folder's contents
        let room = (area.height as usize).saturating_sub(lines.len() + 6);
        let (more, clicks) = stats_lines(&view, width, room);
        // a click on an extension or size searches this folder for those files
        let top = lines.len() as u16;
        for (row, span, facet) in clicks {
            let (x, w) = span.map(|(x, w)| (area.x + x, w)).unwrap_or((area.x, area.width));
            app.hits.preview_facets.push((Rect { x, y: area.y + top + row, width: w, height: 1 }, facet));
        }
        lines.extend(more);
    }
    // an archive: what's inside, drawn like a folder's stats
    if let Some(p) = &preview
        && let Some((exts, sizes)) = &p.stats
    {
        let view = StatsView { exts, sizes: *sizes, fine: None, ext_active: None, size_active: None, all_exts: false, more: false, ext_offset: 0 };
        let room = (area.height as usize).saturating_sub(lines.len() + 6);
        lines.extend(stats_lines(&view, width, room).0);
    }
    // a thin rule between the facts and the content
    lines.push(Line::styled("─".repeat(width), fg(SURFACE1)));
    let head = lines.len() as u16;
    f.render_widget(Paragraph::new(lines), area);
    let body = Rect { y: area.y + head, height: area.height.saturating_sub(head), ..area };
    if body.height == 0 {
        return;
    }
    let Some(p) = preview else {
        match before.and_then(|(path, _)| app.image_for(&path)) {
            Some(proto) => f.render_stateful_widget(ratatui_image::StatefulImage::default(), body, proto),
            None => f.render_widget(Paragraph::new(Line::styled("…", fg(OVERLAY0))), body),
        }
        return;
    };
    match &p.body {
        crate::preview::Body::Text(t) => {
            // a binary file: 16 bytes a row where they fit (else the 8 of the body)
            let wide;
            let t = match &p.hex {
                Some(b) if body.width as usize >= crate::preview::hexdump_width(16) => {
                    wide = crate::preview::hexdump(b, 16);
                    &wide
                }
                _ => t,
            };
            // `/` while reading: the text looked for, the match shown; its bar takes the
            // last row
            let find = app.read_find.as_ref().filter(|_| app.reading).map(|f| (f.input.text(), f.typing, f.current.as_ref().filter(|(q, _)| *q == e.path).map(|c| c.1)));
            let body = if find.is_some() { Rect { height: body.height.saturating_sub(1), ..body } } else { body };
            // the wheel over it scrolls
            let h = body.height as usize;
            // (wrapping: the rows are counted below, from the line on top)
            let at = app.preview_offset(&e.path).min(if app.wrap { t.len().saturating_sub(1) } else { t.len().saturating_sub(h) });
            app.hits.preview = body;
            app.hits.preview_lines = t.len();
            // a content search hit: its line marked (or the match found with /)
            let grep_mark = app.grep_line(&e.path).map(|l| p.shown_line(l.saturating_sub(1) as usize));
            let mark = match &find {
                Some((_, _, current)) => *current,
                None => grep_mark,
            };
            // ... and the searched text, wherever it shows, as in the paths
            let grep = match &find {
                Some((q, _, _)) => Some(q.clone()),
                None => app.search().filter(|_| grep_mark.is_some()).map(|s| s.grep.text().to_string()),
            }
            .filter(|g| !g.is_empty());
            // every line with it, for ticks in the scrollbar
            let ticks = grep.as_ref().map(|g| app.find_lines(&e.path, g)).unwrap_or_default();
            let re = grep.as_ref().and_then(|g| regex::RegexBuilder::new(&regex::escape(g)).case_insensitive(true).build().ok());
            // a line as shown: the marked line's background, the searched text
            let decorate = |n: usize| {
                let l = if Some(n) == mark { t[n].clone().style(Style::default().bg(blend(PEACH, BASE, 0.18))) } else { t[n].clone() };
                match &re {
                    Some(re) => mark_matches(l, re),
                    None => l,
                }
            };
            let shown: Vec<Line> = if app.wrap && !t.is_empty() {
                // long lines wrap, like in quick edit (Alt+Z switches both); Markdown items
                // hang under their text. The rows are made here, so scrolling goes by rows.
                let (w, md) = (body.width as usize, p.line_map.is_some());
                let wrap = |n: usize| crate::markdown::wrap_rows(decorate(n), w, md);
                let first = wrap(at);
                let (mut top, mut sub) = (at, app.preview_sub(&e.path).min(first.len().saturating_sub(1)));
                let mut rows: Vec<Line> = first.into_iter().skip(sub).collect();
                let mut n = at + 1;
                while rows.len() < h && n < t.len() {
                    rows.extend(wrap(n));
                    n += 1;
                }
                // the end reached: the view filled from the end up (scrolled no further)
                while rows.len() < h && (sub > 0 || top > 0) {
                    if sub == 0 {
                        top -= 1;
                        sub = wrap(top).len();
                    }
                    sub -= 1;
                    rows.insert(0, wrap(top)[sub].clone());
                }
                app.hits.preview_end = n >= t.len() && rows.len() <= h;
                rows.truncate(h);
                if app.preview_scroll.is_some() && (top, sub) != (app.preview_offset(&e.path), app.preview_sub(&e.path)) {
                    app.preview_scroll = Some((e.path.clone(), top, sub));
                }
                rows
            } else {
                app.hits.preview_end = false;
                (at..t.len().min(at + h)).map(decorate).collect()
            };
            let widths: Vec<usize> = shown.iter().map(|l| l.width()).collect();
            f.render_widget(Paragraph::new(shown), body);
            // not wrapping: a faint › where a line goes on past the edge
            if !app.wrap && body.width > 0 {
                for (i, _) in widths.iter().enumerate().filter(|(i, w)| **w > body.width as usize && (*i as u16) < body.height) {
                    if let Some(c) = f.buffer_mut().cell_mut((body.x + body.width - 1, body.y + i as u16)) {
                        c.set_symbol("›").set_fg(OVERLAY0);
                    }
                }
            }
            let bar = Rect { y: body.y, height: body.height, ..panel };
            scrollbar(f, bar, t.len(), h, at, SURFACE1);
            // where the matches are in the whole text: a tick each in the scrollbar
            if t.len() > h && bar.width > 0 && bar.height > 0 {
                for &l in &ticks {
                    let y = bar.y + (l * bar.height as usize / t.len()) as u16;
                    if let Some(c) = f.buffer_mut().cell_mut((bar.x + bar.width - 1, y)) {
                        c.set_symbol("━").set_fg(if Some(l) == mark { PEACH } else { blend(PEACH, BASE, 0.6) });
                    }
                }
            }
            if let Some((q, typing, current)) = find {
                let row = Rect { y: body.y + body.height, height: 1, ..body };
                let mut spans = vec![Span::styled("/ ", fg(LAVENDER).bold())];
                match app.read_find.as_ref().filter(|_| typing) {
                    Some(rf) => spans.extend(input_line(&rf.input, (row.width as usize).saturating_sub(30)).spans),
                    None => spans.push(Span::styled(q.clone(), fg(TEXT))),
                }
                let n = current.and_then(|c| ticks.iter().position(|&l| l == c)).map_or(0, |i| i + 1);
                let count = if q.is_empty() { String::new() } else if ticks.is_empty() { "  not found".into() } else { format!("  {n}/{}", ticks.len()) };
                spans.push(Span::styled(count, fg(if ticks.is_empty() && !q.is_empty() { RED } else { SUBTEXT })));
                spans.push(Span::styled(if typing { "  ↓↑ next  enter done  esc close" } else { "  n N next  / again  esc close" }, fg(OVERLAY0)));
                f.render_widget(Paragraph::new(Line::from(spans)), row);
            }
        }
        crate::preview::Body::Image(img) => match app.image_mode {
            // a PDF: the wheel over it turns pages
            _ if p.pages.is_some_and(|n| n > 1) && {
                app.hits.preview = body;
                false
            } => {}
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

/// The parts of `line` that `re` matches in peach, underlined (across span borders).
pub(super) fn mark_matches(line: Line<'static>, re: &regex::Regex) -> Line<'static> {
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    let found: Vec<(usize, usize)> = re.find_iter(&text).map(|m| (m.start(), m.end())).filter(|(a, b)| a < b).collect();
    if found.is_empty() {
        return line;
    }
    let mut spans = Vec::new();
    let mut at = 0;
    for span in line.spans {
        let end = at + span.content.len();
        // cut the span where matches start and end
        let mut cuts = vec![at, end];
        for &(a, b) in &found {
            cuts.extend([a, b].into_iter().filter(|&c| c > at && c < end));
        }
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            let piece = &span.content[w[0] - at..w[1] - at];
            let hit = found.iter().any(|&(a, b)| w[0] >= a && w[1] <= b);
            let style = if hit { span.style.fg(PEACH).underlined() } else { span.style };
            spans.push(Span::styled(piece.to_string(), style));
        }
        at = end;
    }
    Line { spans, ..line }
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

// ----- footer, toast, help -----
