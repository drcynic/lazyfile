//! The search.
use super::*;

pub(super) fn draw_search(f: &mut Frame, area: Rect, app: &mut App) {
    let selecting = !app.selection.is_empty();
    let (sort_c, matching_style) = (lit_color(app, Lit::Sort, OVERLAY0), lit_style(app, Lit::Matching, OVERLAY0));
    let s = match (&mut app.mode, &mut app.parked_search, &mut app.mode_parked) {
        (Mode::Search(s), _, _) => s,
        (_, Some(s), _) => s,
        // (behind the command line opened from it)
        (_, _, Some((m, _))) => match &mut **m {
            Mode::Search(s) => s,
            _ => return,
        },
        _ => return,
    };
    let ic = icons();
    let border = PEACH;
    let filters: Vec<String> = s.ext_filter.iter().map(|e| if e.is_empty() { "no extension".to_string() } else { format!(".{e}") }).chain(s.size_filter.map(|b| format!("{}–{}", crate::search::SIZE_LABELS[b], crate::search::SIZE_LABELS.get(b + 1).unwrap_or(&"")))).collect();
    // "12345 files" before narrowing, "123/12345 files" after
    let narrowed = !s.input.text().trim().is_empty() || !filters.is_empty() || s.grepping();
    let count = if narrowed { format!("{}/{} files", s.hits.len(), s.paths.len()) } else { format!("{} files", s.paths.len()) };
    let mut bottom = if s.checking() {
        vec![(format!("{count} · from the index, checking…"), OVERLAY0)]
    } else if !s.done {
        vec![(format!("{count} · listing…"), OVERLAY0)]
    } else if s.capped() {
        vec![(count, OVERLAY0), ("limit reached".to_string(), PEACH)]
    } else {
        vec![(count, OVERLAY0)]
    };
    if s.grepping() && !s.grep_done {
        bottom.push(("searching inside…".to_string(), PEACH));
    }
    bottom.insert(0, (if s.sort.is_some() { format!("by {}", s.sort_label()) } else { s.sort_label().to_string() }, sort_c));
    if !filters.is_empty() {
        bottom.insert(0, (filters.join(" · "), PEACH));
    }
    if selecting {
        bottom.insert(0, (format!("{} selected", app.selection.len()), YELLOW));
    }
    // never hidden in silence: how many in all, last (at the right end), a click opens
    // the list of what hides them
    app.hits.hidden_count = None;
    if s.hidden_total() > 0 || !s.skipped().is_empty() {
        let text = if s.hidden_total() > 0 { format!("{} hidden {}", s.hidden_total(), if s.hidden_open { "▾" } else { "▴" }) } else { format!("ignoring some {}", if s.hidden_open { "▾" } else { "▴" }) };
        let tw = text.width() as u16;
        // right-aligned, before " ─" and the corner
        app.hits.hidden_count = Some(Rect { x: (area.x + area.width).saturating_sub(3 + tw), y: area.y + area.height - 1, width: tw, height: 1 });
        // (hits hidden stand out; folders not read are said as quietly as the rest)
        bottom.push((text, if s.hidden_total() > 0 { MAUVE } else { OVERLAY0 }));
    }
    let block = panel_block(border)
        .title(Line::from(vec![
            Span::styled(format!(" {} Search below ", ic.search), fg(PEACH).bold()),
            Span::styled(format!("{} ", trunc(&tilde(&s.root), 40)), fg(TEXT)),
            if s.bad_regex {
                Span::styled("regex: invalid ", fg(RED))
            } else {
                Span::styled(if s.fuzzy { "fuzzy " } else if s.regex { "regex " } else { "text " }, matching_style)
            },
        ]))
        .title_bottom(segs(&bottom, border));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height < 3 {
        return;
    }
    let w = inner.width as usize;
    // the name query, and under it the text to look for inside files (Tab switches)
    let field = |inp: &crate::input::TextInput, focused: bool, room: usize| -> Vec<Span<'static>> {
        if focused { input_line(inp, room).spans } else { vec![Span::styled(trunc(&inp.text(), room), fg(SUBTEXT))] }
    };
    // one line: the name query on the left, the content query (or its hint) on the right
    let right_w = if s.in_grep || s.grepping() { (w / 2).max(20).min(w.saturating_sub(10)) } else { 28.min(w / 2) };
    let left_w = w.saturating_sub(right_w);
    let mut q = vec![Span::styled(format!(" {} ", ic.search), fg(if s.in_grep { OVERLAY0 } else { PEACH }))];
    q.extend(field(&s.input, !s.in_grep, left_w.saturating_sub(5)));
    f.render_widget(Paragraph::new(Line::from(q)), Rect { height: 1, width: left_w as u16, ..inner });
    let content = if s.in_grep || s.grepping() {
        let mut c = vec![Span::styled("≡ ", fg(if s.in_grep { PEACH } else { OVERLAY0 })), Span::styled("containing ", fg(OVERLAY0))];
        c.extend(field(&s.grep, s.in_grep, right_w.saturating_sub(14)));
        Line::from(c)
    } else {
        Line::from(vec![Span::styled("tab", fg(blend(LAVENDER, BASE, 0.6)).bold()), Span::styled(" search inside files", fg(blend(OVERLAY0, BASE, 0.7)))]).right_aligned()
    };
    f.render_widget(Paragraph::new(content), Rect { x: inner.x + left_w as u16, width: right_w.saturating_sub(1) as u16, height: 1, ..inner });
    // what's hidden: a section under the list, opened by a click on "· n hidden" in the
    // bottom border; a click on a row shows those again
    app.hits.hidden_chips.clear();
    let skipped = s.skipped();
    let mut section: Vec<(Line<'static>, Option<usize>)> = Vec::new();
    if s.hidden_open && (!s.hidden.is_empty() || !skipped.is_empty()) {
        let word_w = s.hidden.iter().map(|h| h.0.width()).max().unwrap_or(0).min(w / 2);
        for (k, (word, n, standing)) in s.hidden.iter().enumerate() {
            // from the config (search_hide): mauve; typed after `|`: peach
            let c = if *standing { MAUVE } else { PEACH };
            let word = trunc(word, word_w);
            section.push((
                Line::from(vec![
                    Span::styled(format!("  {word}{} ", " ".repeat(word_w.saturating_sub(word.width()))), fg(c)),
                    Span::styled(format!("{n:>8} hits "), fg(OVERLAY0)),
                    Span::styled("× show", fg(blend(OVERLAY0, BASE, 0.6))),
                ]),
                Some(k),
            ));
        }
        // the config's search_skip: never read, so no counts and nothing to click
        if !skipped.is_empty() {
            section.push((Line::styled(format!("  ignoring {} (not read)", skipped.join(" ")), fg(blend(OVERLAY0, BASE, 0.7))), None));
        }
    }
    let list_h = inner.height - 2;
    let section_h = if section.is_empty() { 0 } else { (section.len() as u16 + 1).min(list_h / 2) };
    if section_h > 0 {
        let top = inner.y + 2 + list_h - section_h;
        let label = format!(" hidden ({}) ", s.hidden_total());
        let rule = format!("──{label}{}", "─".repeat(w.saturating_sub(label.width() + 2)));
        f.render_widget(Paragraph::new(Line::styled(rule, fg(blend(border, BASE, 0.5)))), Rect { y: top, height: 1, ..inner });
        for (row, (line, k)) in section.into_iter().take(section_h as usize - 1).enumerate() {
            let r = Rect { y: top + 1 + row as u16, height: 1, ..inner };
            if let Some(k) = k {
                app.hits.hidden_chips.push((r, k));
            }
            f.render_widget(Paragraph::new(line), r);
        }
    }
    let list = Rect { y: inner.y + 2, height: list_h - section_h, ..inner };
    let h = list.height as usize;
    let size_w = if app.cfg.magnitude_sizes() { 9 } else { 13 };
    if s.follow {
        if s.cursor < s.offset {
            s.offset = s.cursor;
        } else if s.cursor >= s.offset + h {
            s.offset = s.cursor + 1 - h;
        }
    }
    s.offset = s.offset.min(s.hits.len().saturating_sub(h));
    scrollbar(f, Rect { y: list.y, height: list.height, ..area }, s.hits.len(), h, s.offset, border);
    let total = s.hits.len();
    grab_into(&mut app.hits.scrollbars, Rect { y: list.y, height: list.height, ..area }, crate::app::Scrolls::Search, total, h);
    let mut lines = Vec::new();
    let shown: Vec<(usize, usize)> = s.hits.iter().copied().enumerate().skip(s.offset).take(h).collect();
    for (row, i) in shown {
        let idx = s.positions(i).to_vec();
        let i = &i;
        let (path, is_dir, file_size) = &s.paths[*i];
        let file_size = *file_size;
        let full = s.root.join(path);
        let selected = app.selection.contains(&full);
        let cursor = row == s.cursor;
        let bg = match (selected, cursor) {
            (true, true) => blend(YELLOW, BASE, 0.30),
            (true, false) => blend(YELLOW, BASE, SELECT_TINT),
            (false, true) => cursor_bg(),
            _ => BASE,
        };
        let name_start = path.rfind('/').map(|i| i + 1).unwrap_or(0);
        let kind = kind_of(&path[name_start..], *is_dir);
        let mut spans = vec![row_mark(selected, cursor), Span::styled(format!("{} ", file_icon(&path[name_start..], kind)), fg(crate::theme::file_color(&path[name_start..], kind)))];
        // the size: files from the listing, folders when counted already
        // reading a file: names only
        let size = if app.reading {
            Vec::new()
        } else if *is_dir {
            match app.sizes.get(&full) {
                crate::sizes::Size::Exact(b) => size_cell(&app.cfg, b, false, true, size_w, |c| c),
                crate::sizes::Size::Estimate(b) => size_cell(&app.cfg, b, true, true, size_w, |c| c),
                _ => Vec::new(),
            }
        } else {
            size_cell(&app.cfg, file_size, false, false, size_w, |c| c)
        };
        let mut room = if size.is_empty() { w.saturating_sub(4) } else { w.saturating_sub(4 + size_w + 1) };
        // the matching line of a content search, after the path
        let snippet = s.grep_hits.get(i).map(|(line, text)| (format!("  {line}: "), text.clone()));
        if snippet.is_some() {
            room = room.min((path.chars().count()).max(room / 2));
        }
        // folders end in "/" like in the list
        let room = room.saturating_sub(usize::from(*is_dir));
        // long paths fold in the middle: where they start, …, where they end
        let chars: Vec<char> = path.chars().collect();
        let name_at = path[..name_start].chars().count();
        let fold = fold_path(path, room);
        // (the columns whole folders leave over go after the `…`: names end at one edge)
        let pad = fold_pad(path, &fold, room);
        for at in fold {
            let Some(at) = at else {
                spans.push(Span::styled("…", fg(SUBTEXT)));
                spans.push(Span::raw(" ".repeat(pad)));
                continue;
            };
            let c = chars[at];
            let orig = at as u32;
            let in_name = at >= name_at;
            let color = if selected {
                YELLOW
            } else if in_name {
                name_tint(kind)
            } else {
                OVERLAY0
            };
            // separators at about half of their part's color (on the row's own background,
            // or they vanish in the cursor bar)
            let base = if c == '/' {
                fg(blend(color, bg, 0.6))
            } else if in_name && *is_dir && !selected {
                fg(TEXT).bold()
            } else {
                fg(color)
            };
            let st = if idx.binary_search(&orig).is_ok() { base.fg(PEACH).underlined() } else { base };
            spans.push(Span::styled(c.to_string(), st));
        }
        spans = shade_cut(spans, bg);
        if *is_dir {
            spans.push(Span::styled("/", fg(blend(if selected { YELLOW } else { TEXT }, BASE, 0.5))));
        }
        if let Some((num, text)) = snippet {
            let used: usize = spans.iter().map(|s| s.width()).sum();
            let left = w.saturating_sub(used + if size.is_empty() { 0 } else { size_w + 1 } + 1);
            if left > num.width() + 3 {
                spans.push(Span::styled(num.clone(), fg(blend(TEXT, BASE, 0.4))));
                spans.push(Span::styled(trunc(&text, left - num.width()), fg(blend(TEXT, BASE, 0.75))));
            }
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
