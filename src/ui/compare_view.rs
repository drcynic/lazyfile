//! The compare view: two folders side by side, what differs, the diff of a file.
use super::*;

/// A time apart, roughly: `40s`, `5m`, `3h`, `2d`, `3w`, `4mo`, `2y`.
pub(super) fn apart(d: std::time::Duration) -> String {
    let s = d.as_secs();
    let (m, h, day) = (60, 3600, 86400);
    match s {
        _ if s < m => format!("{s}s"),
        _ if s < h => format!("{}m", s / m),
        _ if s < day => format!("{}h", s / h),
        _ if s < 14 * day => format!("{}d", s / day),
        _ if s < 60 * day => format!("{}w", s / (7 * day)),
        _ if s < 365 * day => format!("{}mo", s / (30 * day)),
        _ => format!("{}y", s / (365 * day)),
    }
}

/// The differences inside a pair of files, `width` columns wide: text lines with a bar
/// in their side's color (left green, right blue), binary rows in hex with the bytes that
/// differ bright.
pub(super) fn diff_lines(d: &crate::compare::Diff, width: usize, wrap: bool) -> Vec<Line<'static>> {
    use crate::compare::{DLine, Diff};
    let dim = fg(OVERLAY0);
    // wrapping: whole lines (the paragraph wraps them); else cut at the edge
    let cut = |t: &str, w: usize| -> String {
        let t = t.replace('\t', "    ");
        if wrap { t } else { trunc(&t, w) }
    };
    match d {
        Diff::None(why) => vec![Line::styled(why.clone(), dim)],
        Diff::Text { lines, left_only, right_only, spots } => {
            let mut out = vec![Line::from(vec![
                Span::styled(format!("{left_only} line{}", if *left_only == 1 { "" } else { "s" }), fg(GREEN)),
                Span::styled(" only left · ", dim),
                Span::styled(format!("{right_only} line{}", if *right_only == 1 { "" } else { "s" }), fg(BLUE)),
                Span::styled(" only right", dim),
            ])];
            out.extend(spots_lines(spots, width));
            out.push(Line::raw(""));
            // a run of left lines followed by a run of right ones: the k-th of each are
            // two versions of a line, compared by words
            let mut partner: Vec<Option<usize>> = vec![None; lines.len()];
            let mut i = 0;
            while i < lines.len() {
                let l0 = i;
                while i < lines.len() && matches!(lines[i], DLine::Left(_)) {
                    i += 1;
                }
                let r0 = i;
                while i < lines.len() && matches!(lines[i], DLine::Right(_)) {
                    i += 1;
                }
                for k in 0..(r0 - l0).min(i - r0) {
                    partner[l0 + k] = Some(r0 + k);
                    partner[r0 + k] = Some(l0 + k);
                }
                if i == l0 {
                    i += 1;
                }
            }
            let text_of = |l: &DLine| match l {
                DLine::Left(t) | DLine::Right(t) | DLine::Same(t) => t.replace('\t', "    "),
                DLine::Skipped(_) => String::new(),
            };
            let room = width.saturating_sub(2);
            // a changed line: its changed words bright on a stronger ground; starting
            // shortly before the first change when that would be past the edge
            // the first change of a pair of lines (both start there, so they line up)
            let first_change = |p: &crate::compare::Marked| p.iter().take_while(|(_, k)| !k).map(|(p, _)| p.width()).sum::<usize>();
            let changed_line = |pieces: crate::compare::Marked, first: usize, col: Color| -> Line<'static> {
                let mut skip = if !wrap && first + 8 > room { first.saturating_sub(room / 3) } else { 0 };
                let mut spans = vec![Span::styled("▌ ", fg(col))];
                let mut used = 0;
                if skip > 0 {
                    spans.push(Span::styled("…", fg(OVERLAY0)));
                    used += 1;
                }
                for (p, k) in pieces {
                    let mut p: String = p;
                    if skip > 0 {
                        let n = p.chars().count();
                        let drop = skip.min(n);
                        p = p.chars().skip(drop).collect();
                        skip -= drop;
                        if p.is_empty() {
                            continue;
                        }
                    }
                    if !wrap && used >= room {
                        break;
                    }
                    let p = if wrap { p } else { trunc(&p, room - used) };
                    used += p.width();
                    spans.push(Span::styled(p, if k { fg(TEXT).bold().bg(blend(col, BASE, 0.35)) } else { fg(TEXT) }));
                }
                Line::from(spans).style(Style::default().bg(blend(col, BASE, 0.12)))
            };
            for (i, l) in lines.iter().enumerate() {
                out.push(match (l, partner[i]) {
                    (DLine::Left(_), Some(j)) => {
                        let (a, b) = crate::compare::word_marks(&text_of(l), &text_of(&lines[j]));
                        let first = first_change(&a).min(first_change(&b));
                        changed_line(a, first, GREEN)
                    }
                    (DLine::Right(_), Some(j)) => {
                        let (a, b) = crate::compare::word_marks(&text_of(&lines[j]), &text_of(l));
                        let first = first_change(&a).min(first_change(&b));
                        changed_line(b, first, BLUE)
                    }
                    (DLine::Same(t), _) => Line::from(vec![Span::styled("  ", dim), Span::styled(cut(t, room), fg(SUBTEXT))]),
                    (DLine::Left(t), None) => Line::from(vec![Span::styled("▌ ", fg(GREEN)), Span::styled(cut(t, room), fg(TEXT))]).style(Style::default().bg(blend(GREEN, BASE, 0.12))),
                    (DLine::Right(t), None) => Line::from(vec![Span::styled("▌ ", fg(BLUE)), Span::styled(cut(t, room), fg(TEXT))]).style(Style::default().bg(blend(BLUE, BASE, 0.12))),
                    (DLine::Skipped(n), _) => Line::styled(format!("  ⋯ {n} same lines"), dim.italic()),
                });
            }
            out
        }
        Diff::Binary { rows, differing, left_len, right_len, spots, .. } => {
            let mut out = vec![
                Line::from(vec![Span::styled(format!("{differing} byte{}", if *differing == 1 { "" } else { "s" }), fg(PEACH)), Span::styled(" differ", dim)]),
            ];
            out.extend(spots_lines(spots, width));
            out.push(Line::raw(""));
            // a hex dump, the two sides stacked: the address once, the left bytes and
            // their text, then under them the right ones; the bytes that differ bright.
            // 16 bytes a row when there's room, else 8
            let digits = format!("{:x}", (*left_len).max(*right_len).max(1)).len().max(4);
            let k = if width >= digits + 1 + 16 * 3 + 16 { 16 } else { 8 };
            let text_of = |x: u8| if x.is_ascii_graphic() || x == b' ' { x as char } else { '.' };
            // a gap in the addresses: an empty line
            let mut next: Option<u64> = None;
            for row in rows {
                for (part, (a, b)) in row.left.chunks(k).zip(row.right.chunks(k)).enumerate() {
                    if a == b {
                        continue;
                    }
                    let at = row.offset + (part * k) as u64;
                    if next.is_some_and(|n| n != at) {
                        out.push(Line::raw(""));
                    }
                    next = Some(at + k as u64);
                    for (first, side, other, c) in [(true, a, b, GREEN), (false, b, a, BLUE)] {
                        let lead = if first { format!("{:0digits$x} ", row.offset + (part * k) as u64) } else { " ".repeat(digits + 1) };
                        let mut spans = vec![Span::styled(lead, dim)];
                        let style = |i: usize, x: &u8| if other.get(i) != Some(x) { fg(c).bold() } else { fg(OVERLAY0) };
                        for (i, x) in side.iter().enumerate() {
                            spans.push(Span::styled(format!("{x:02x} "), style(i, x)));
                        }
                        spans.push(Span::raw(" ".repeat((k - side.len()) * 3)));
                        for (i, x) in side.iter().enumerate() {
                            spans.push(Span::styled(text_of(*x).to_string(), style(i, x)));
                        }
                        out.push(Line::from(spans));
                    }
                }
            }
            out
        }
    }
}

/// Two folders, short: as many last parts as tell them apart, one parent before those
/// (`…/` when more was cut). Each as (the parent part, the telling part).
pub(super) fn telling_apart(a: &Path, b: &Path) -> ((String, String), (String, String)) {
    let parts = |p: &Path| -> Vec<String> { tilde(p).split('/').filter(|s| !s.is_empty()).map(String::from).collect() };
    let (pa, pb) = (parts(a), parts(b));
    let max = pa.len().max(pb.len()).max(1);
    let k = (1..=max).find(|&k| pa[pa.len().saturating_sub(k)..] != pb[pb.len().saturating_sub(k)..]).unwrap_or(max);
    let side = |p: &[String]| -> (String, String) {
        let own_at = p.len().saturating_sub(k);
        let parent_at = own_at.saturating_sub(1);
        let mut parent = String::new();
        if parent_at > 0 {
            parent.push_str("…/");
        } else if p.first().is_some_and(|f| f != "~" && !f.ends_with(':')) {
            parent.push('/');
        }
        for x in &p[parent_at..own_at] {
            parent.push_str(x);
            parent.push('/');
        }
        (parent, p[own_at..].join("/"))
    };
    (side(&pa), side(&pb))
}

/// Bytes with a space between thousands: `1 834 567`.
pub fn grouped(n: u64) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// A value that differs: the left one over the right one, from the first character that
/// changes to the end in bold (so the smaller units below the change stand out too).
pub(super) fn changed_pair(label: &str, l: &str, r: &str) -> Vec<Line<'static>> {
    let (lc, rc): (Vec<char>, Vec<char>) = (l.chars().collect(), r.chars().collect());
    let first = lc.iter().zip(&rc).take_while(|(a, b)| a == b).count();
    let line = |lead: &str, mine: &[char]| -> Line<'static> {
        let cut = first.min(mine.len());
        Line::from(vec![
            Span::styled(lead.to_string(), fg(OVERLAY0)),
            Span::styled(mine[..cut].iter().collect::<String>(), fg(TEXT)),
            Span::styled(mine[cut..].iter().collect::<String>(), fg(TEXT).bold()),
        ])
    };
    vec![line(label, &lc), line(&" ".repeat(label.chars().count()), &rc)]
}

/// Where in a file the changes are, as two lines of braille: a dot (peach, the upper
/// line's bottom row) over each spot that changed, right on the file's length as dots
/// (dim, the lower line's top row); two columns a character.
pub(super) fn spots_lines(spots: &[bool], width: usize) -> [Line<'static>; 2] {
    let cols = width.max(1) * 2;
    let n = spots.len().max(1);
    let changed = |c: usize| {
        let (a, b) = (c * n / cols, ((c + 1) * n / cols).max(c * n / cols + 1).min(n));
        spots[a..b].iter().any(|&s| s)
    };
    // the bottom dots of the left and the right column
    let marks: String = (0..width)
        .map(|i| {
            let bits = (if changed(2 * i) { 0x40 } else { 0 }) | (if changed(2 * i + 1) { 0x80 } else { 0 });
            if bits == 0 { ' ' } else { char::from_u32(0x2800 + bits).unwrap_or(' ') }
        })
        .collect();
    [Line::styled(marks.trim_end().to_string(), fg(PEACH)), Line::styled("⠉".repeat(width), fg(SURFACE1))]
}

/// The color of a compare state.
pub(super) fn state_color(s: crate::compare::State) -> Color {
    match s {
        crate::compare::State::Same => OVERLAY0,
        crate::compare::State::Left => GREEN,
        crate::compare::State::Right => BLUE,
        crate::compare::State::Differs => PEACH,
    }
}

/// `:compare`: the list of pairs, the options and counts on top, the focused pair's
/// facts on the right (at the width of the two panels' preview; hidden when narrow).
pub(super) fn draw_compare(f: &mut Frame, area: Rect, app: &mut App) {
    use crate::compare::State;
    let dates_c = lit_style(app, Lit::CompareDates, SUBTEXT);
    let shown_c = lit_style(app, Lit::CompareShown, SUBTEXT);
    let (magnitude_sizes, underline, wrap) = (app.cfg.magnitude_sizes(), app.cfg.size_underline, app.wrap);
    let Mode::Compare(c) = &mut app.mode else { return };
    // the focused pair on the right: narrow, or (→, reading its differences) wide
    let facts_w = if c.reading { area.width * 60 / 100 } else if area.width >= 110 { (area.width as u32 * 30 / 100 * 7 / 10 + 6) as u16 } else { 0 };
    let list_area = Rect { width: area.width - facts_w, ..area };
    let facts_area = Rect { x: area.x + list_area.width, width: facts_w, ..area };
    // where the wheel scrolls the differences (none when the pane is hidden)
    app.hits.preview = facts_area;
    let border = LAVENDER;
    // the top rule: ⇄ in the middle, each folder against it (the left one ending there,
    // the right one starting there): one parent (dim) and the part that tells the two
    // apart (bright)
    let (mut lname, mut rname) = telling_apart(&c.left, &c.right);
    // a side narrowed to its selection: how many; on a read-only drive: that
    for (name, only, ro) in [(&mut lname, &c.only[0], c.read_only[0]), (&mut rname, &c.only[1], c.read_only[1])] {
        let mut notes = Vec::new();
        if let Some(v) = only {
            notes.push(format!("{} selected", v.len()));
        }
        if ro {
            notes.push("read-only".to_string());
        }
        if !notes.is_empty() {
            name.1.push_str(&format!(" ({})", notes.join(", ")));
        }
    }
    let named = |(parent, own): (String, String), col: Color| vec![Span::styled(parent, fg(blend(col, BASE, 0.55))), Span::styled(own, fg(col).bold())];
    let top_rule = {
        let w = list_area.width.saturating_sub(2) as usize;
        let mid = " ⇄ ";
        let room = w.saturating_sub(mid.width() + 2) / 2;
        let fit = |(parent, own): (String, String)| -> (String, String) {
            if parent.width() + own.width() <= room {
                (parent, own)
            } else {
                (String::new(), trunc_middle(&own, room))
            }
        };
        let (l, r) = (fit(lname), fit(rname));
        let lw = l.0.width() + l.1.width();
        let rw = r.0.width() + r.1.width();
        let line_c = fg(border);
        let left_fill = (w.saturating_sub(mid.width()) / 2).saturating_sub(lw + 1);
        let mut v = vec![Span::styled("─".repeat(left_fill), line_c), Span::raw(" ")];
        v.extend(named(l, GREEN));
        v.push(Span::styled(mid, fg(PEACH).bold()));
        v.extend(named(r, BLUE));
        v.push(Span::raw(" "));
        let used = left_fill + 1 + lw + mid.width() + rw + 1;
        v.push(Span::styled("─".repeat(w.saturating_sub(used)), line_c));
        Line::from(v)
    };
    let mut bottom: Vec<(String, Color)> = Vec::new();
    if let Some(o) = c.outcome.as_ref().or(c.found.as_ref()) {
        if !o.skipped.is_empty() {
            bottom.push((format!("skipped {}", o.skipped.len()), MAUVE));
        }
        if !o.unreadable.is_empty() {
            bottom.push((format!("{} unreadable", o.unreadable.len()), RED));
        }
        if c.outcome.is_none() {
            // still comparing: the list grows; how far it got
            bottom.push((progress_text(&app.sizes, c), PEACH));
        }
        let empty = if c.outcome.is_none() {
            "none yet"
        } else if empty_note(c).1.is_empty() {
            "no differences"
        } else {
            "none listed"
        };
        bottom.push((if c.view.is_empty() { empty.into() } else { format!("{}/{}", c.cursor + 1, c.view.len()) }, OVERLAY0));
    }
    let t = c.tally();
    let mut sync_sum: Option<(crate::app::SyncPlan, bool)> = None;
    if c.outcome.is_some() || c.found.is_some() {
        // the counts that belong to neither side
        if t.differ > t.newer_left + t.newer_right {
            bottom.insert(0, (format!("≠ {} differ, neither newer", t.differ - t.newer_left - t.newer_right), state_color(State::Differs)));
        }
        if t.moved > 0 {
            bottom.insert(0, (format!("↘ {} moved", t.moved), TEAL));
        }
        bottom.insert(0, (format!("= {} same", t.same), OVERLAY0));
        // what a sync would copy each way: the chosen rows (yellow), else all that could
        // go (dim)
        let chosen = c.plan(false);
        // moves: what's chosen, else what could be (as the copies)
        let moves_chosen = c.moves(false).len();
        let any = chosen[0].0 + chosen[1].0 + moves_chosen > 0;
        let moves_n = if any { moves_chosen } else { c.moves(true).len() };
        if moves_n > 0 {
            bottom.insert(0, (format!("{moves_n} to move"), if any { YELLOW } else { OVERLAY0 }));
        }
        sync_sum = Some((if any { chosen } else { c.plan(true) }, any));
    }
    // the options in the bottom rule, on the left
    let rule = fg(blend(border, BASE, 0.6));
    let options = Line::from(vec![
        Span::styled("─ ", fg(border)),
        Span::styled("by ", fg(OVERLAY0)),
        Span::styled(if c.opts.quick { "size and date" } else { "content" }, dates_c),
        Span::styled(" (b)", fg(OVERLAY0)),
        Span::styled(" · ", rule),
        Span::styled("showing ", fg(OVERLAY0)),
        Span::styled(c.show.label(), shown_c),
        Span::styled(" (f) ", fg(OVERLAY0)),
    ]);
    // one way only: said beside it
    let options = match c.one_way {
        Some(d) => {
            let mut v = options.spans;
            v.push(Span::styled("· ", rule));
            v.push(Span::styled(if d == crate::compare::Dir::ToRight { "only ▶" } else { "only ◀" }, fg(PEACH)));
            v.push(Span::styled(if d == crate::compare::Dir::ToRight { " (]) " } else { " ([) " }, fg(OVERLAY0)));
            Line::from(v)
        }
        None => options,
    };
    // in the middle of the bottom rule, under the arrows: what goes each way, mirrored
    // (the chosen rows, yellow; with none chosen, what could go, dim)
    let sync_line = sync_sum.filter(|([r, l], _)| r.0 + l.0 > 0).map(|([(rn, rb, _), (ln, lb, _)], any)| {
        let col = if any { YELLOW } else { OVERLAY0 };
        let left = if rn > 0 { format!(" {rn} · {} ▶ ", human_size(rb)) } else { " ".into() };
        let right = if ln > 0 { format!(" ◀ {ln} · {} ", human_size(lb)) } else { " ".into() };
        // the shorter half filled with rule, so the middle is the middle
        let w = left.width().max(right.width());
        let rule = |n: usize| Span::styled("─".repeat(n), fg(border));
        Line::from(vec![rule(w - left.width()), Span::styled(left, fg(col)), Span::styled("┊", fg(blend(border, BASE, 0.6))), Span::styled(right.clone(), fg(col)), rule(w - right.width())]).centered()
    });
    let mut block = panel_block(border).title(top_rule).title_bottom(options);
    if let Some(l) = sync_line {
        block = block.title_bottom(l);
    }
    let block = block.title_bottom(segs(&bottom, border));
    let inner = block.inner(list_area);
    f.render_widget(block, list_area);
    if inner.height < 2 {
        return;
    }
    // each folder over its half, with its counts at the half's end: only there, and newer
    // there (with the marks the rows use)
    {
        let half = (inner.width as usize).saturating_sub(5) / 2;
        // what would go across, mirrored: "3 new ▶  28 newer ≠▶" on the left (copied
        // over: missing there / replacing an older one), "◀≠ 0 newer  ◀ 55 new" on the right
        let counts = |only: usize, newer: usize, left: bool| -> Vec<Span<'static>> {
            if c.outcome.is_none() && c.found.is_none() {
                return Vec::new();
            }
            let col = if left { GREEN } else { BLUE };
            let n = |k: usize| fg(if k == 0 { OVERLAY0 } else { col });
            if left {
                vec![
                    Span::styled(format!("{only}"), n(only)),
                    Span::styled(" new ", fg(OVERLAY0)),
                    Span::styled("▶   ", n(only)),
                    Span::styled(format!("{newer}"), n(newer)),
                    Span::styled(" newer ", fg(OVERLAY0)),
                    Span::styled("≠▶", n(newer)),
                ]
            } else {
                vec![
                    Span::styled("◀≠ ", n(newer)),
                    Span::styled(format!("{newer}"), n(newer)),
                    Span::styled(" newer   ", fg(OVERLAY0)),
                    Span::styled("◀ ", n(only)),
                    Span::styled(format!("{only}"), n(only)),
                    Span::styled(" new", fg(OVERLAY0)),
                ]
            }
        };
        // both against the middle: the left ones end there, the right ones start there
        let mut line = vec![Span::raw(" ")];
        let left = counts(t.only_left, t.newer_left, true);
        let lw: usize = left.iter().map(|s| s.content.width()).sum();
        line.push(Span::raw(" ".repeat(half.saturating_sub(lw))));
        line.extend(left);
        line.push(Span::raw("    "));
        line.extend(counts(t.only_right, t.newer_right, false));
        f.render_widget(Paragraph::new(Line::from(line)), Rect { height: 1, ..inner });
    }
    let list = Rect { y: inner.y + 1, height: inner.height - 1, ..inner };
    app.hits.list = list;
    let Some(o) = c.outcome.as_ref().or(c.found.as_ref()) else {
        f.render_widget(Paragraph::new(Line::styled(format!(" {}", progress_text(&app.sizes, c)), fg(OVERLAY0))), list);
        return;
    };
    // scrolled so the cursor shows
    let h = list.height as usize;
    if c.cursor < c.offset {
        c.offset = c.cursor;
    } else if c.cursor >= c.offset + h {
        c.offset = c.cursor + 1 - h;
    }
    // on the border beside the rows only, so the rounded corners stay
    scrollbar(f, Rect { y: list.y, height: list.height, ..list_area }, c.view.len(), h, c.offset, border);
    let total = c.view.len();
    grab_into(&mut app.hits.scrollbars, Rect { y: list.y, height: list.height, ..list_area }, crate::app::Scrolls::Compare, total, h);
    // two equal halves (name, size, date) and the state between them; the dates go
    // when a half gets narrow
    const MID: usize = 4;
    let w = list.width as usize;
    let half = w.saturating_sub(MID + 1) / 2;
    let dated = half >= 48;
    let now = SystemTime::now();
    // sizes as in the list; dates shaded by age as in the list, over both sides at once
    let metas = || o.rows.iter().flat_map(|r| [r.left.as_ref(), r.right.as_ref()]).flatten();
    let size_w = if magnitude_sizes { 8 } else { metas().map(|m| m.size).max().unwrap_or(0).to_string().len().max(4) + 1 };
    let ages = crate::dates::age_range(metas().filter_map(|m| m.modified), now);
    let fresh = |t: Option<SystemTime>| crate::dates::freshness(t, now, ages);
    let cols_w = if dated { size_w + 1 + 17 } else { size_w + 1 };
    let name_w = half.saturating_sub(cols_w + 1);
    // one half: the name (folder part dimmed), size, date. `ghost`: not there, but would
    // be copied there: the name very faint. `tone`: how strong (faded when the same).
    // `role`: 1 copied from here (chosen: selection yellow), 2 replaced by the copy
    // (crossed out), 0 neither
    let side = |rel: &str, dir: bool, m: Option<&crate::compare::Meta>, ghost: bool, tone: f32, accent: Color, role: u8| -> Vec<Span<'static>> {
        let name = if dir { format!("{rel}/") } else { rel.to_string() };
        let shown = trunc_middle(&name, name_w);
        // the folder part dim: up to the last / still shown (also when shortened)
        let cut = if shown == name { crate::compare::folder_of(rel).len() + usize::from(rel.contains('/')) } else { shown.trim_end_matches('/').rfind('/').map_or(0, |i| i + 1) };
        let (head, tail) = shown.split_at(cut);
        let pad = " ".repeat(name_w.saturating_sub(shown.width()) + 1);
        let Some(m) = m else {
            if !ghost {
                return vec![Span::raw(" ".repeat(half))];
            }
            let faint = fg(blend(TEXT, BASE, 0.12));
            return vec![Span::styled(format!("{head}{tail}"), faint), Span::raw(pad), Span::raw(" ".repeat(cols_w))];
        };
        let name_c = if role == 1 { YELLOW } else if dir { BLUE } else { accent };
        let mut v = shade_cut(vec![
            Span::styled(head.to_string(), fg(blend(OVERLAY0, BASE, tone))),
            Span::styled(tail.to_string(), { let st = fg(blend(name_c, BASE, tone)); if dir { st.bold() } else { st } }),
        ], BASE);
        v.push(Span::raw(pad));
        let shade = |c: Color| blend(c, BASE, tone);
        v.extend(if magnitude_sizes { size_magnitude(m.size, false, dir, size_w, 1.0, shade) } else { size_spans(m.size, false, size_w, if dir { 0.5 } else { 1.0 }, underline, shade) });
        v.push(Span::raw(" "));
        if dated {
            let date = if m.is_dir && m.files > 0 { format!("{} files", m.files) } else { m.modified.map(|t| crate::dates::list(t, now)).unwrap_or_default() };
            v.push(Span::styled(format!("{date:<16} "), fg(blend(TEXT, BASE, fresh(m.modified) * tone))));
        }
        if role == 2 {
            for s in v.iter_mut().filter(|s| !s.content.trim().is_empty()) {
                s.style = s.style.add_modifier(Modifier::CROSSED_OUT);
            }
        }
        v
    };
    let armed = c.asking.is_some();
    // where each row is, for the arrows of moved rows towards their other half
    let at: std::collections::HashMap<&str, usize> = if o.rows.iter().any(|r| r.moved.is_some()) { o.rows.iter().enumerate().map(|(i, r)| (r.rel.as_str(), i)).collect() } else { Default::default() };
    // the focused row moved: its other half (view position) and whether the focused one
    // is on the left. A line joins the two in the middle; the other half is tinted
    let link: Option<(usize, bool)> = c.other_half().map(|v| (v, c.focused().is_some_and(|r| r.left.is_some())));
    let tint = blend(TEAL, BASE, 0.18);
    let mut lines = Vec::new();
    for (row, &i) in c.view.iter().enumerate().skip(c.offset).take(h) {
        let r = &o.rows[i];
        let cursor = row == c.cursor;
        let dir = r.is_dir();
        let both = r.left.is_some() && r.right.is_some();
        // the same: faded; differing: in full
        let tone = if r.state == State::Same { 0.45 } else { 1.0 };
        // which way it goes (as proposed, or set by hand: then peach)
        let go = c.dir(r);
        let by_hand = go != r.proposed();
        use crate::compare::Dir;
        // the name that goes across bright, the one it would replace clearly dimmer
        let older = blend(SUBTEXT, BASE, 0.55);
        let (lc, rc) = match go {
            Dir::ToRight => (TEXT, older),
            Dir::ToLeft => (older, TEXT),
            Dir::Skip => (TEXT, TEXT),
        };
        // state and direction in one: ≠▶ different, to the right; ▶ only left, to the
        // right; a row without a direction: ≠, or · when it's on one side only. Not
        // chosen: the direction small and dim
        let chosen = go != Dir::Skip && c.chosen.contains(&r.rel);
        let (to_r, to_l) = if chosen { ('▶', '◀') } else { ('▸', '◂') };
        let mid: String = match (go, r.state, both) {
            // renamed in place: ≈ between the two names, with the direction as for ≠
            (Dir::ToRight, ..) if r.renamed().is_some() => format!(" ≈{to_r}"),
            (Dir::ToLeft, ..) if r.renamed().is_some() => format!("{to_l}≈ "),
            (Dir::Skip, ..) if r.renamed().is_some() => " ≈ ".into(),
            (_, State::Same, _) => " = ".into(),
            (Dir::ToRight, _, true) => format!(" ≠{to_r}"),
            (Dir::ToLeft, _, true) => format!("{to_l}≠ "),
            (Dir::ToRight, _, false) => format!("  {to_r}"),
            (Dir::ToLeft, _, false) => format!("{to_l}  "),
            (Dir::Skip, _, true) => " ≠ ".into(),
            // moved: a diagonal arrow towards the other half (above or below it)
            (Dir::Skip, _, false) if r.moved.is_some() => {
                let below = r.moved.as_ref().and_then(|m| at.get(m.row.as_str())).is_some_and(|&j| j > i);
                match (r.left.is_some(), below) {
                    (true, true) => "  ↘".into(),
                    (true, false) => "  ↗".into(),
                    (false, true) => "↙  ".into(),
                    (false, false) => "↖  ".into(),
                }
            }
            (Dir::Skip, _, false) => " · ".into(),
        };
        // the arrow: hot (peach) while the sync is armed; else its side's color, mauve
        // when set by hand; dim when not chosen
        let arrow_c = match go {
            _ if chosen && armed => PEACH,
            _ if by_hand => MAUVE,
            Dir::ToLeft => state_color(State::Right),
            _ => state_color(State::Left),
        };
        let arrow_k = if chosen { tone } else { 0.45 };
        // chosen: the source in selection yellow, what it would replace crossed out
        let (lrole, rrole) = match go {
            Dir::ToRight if chosen => (1, 2),
            Dir::ToLeft if chosen => (2, 1),
            _ => (0, 0),
        };
        let mut spans = vec![Span::styled(if cursor { "▌" } else { " " }, fg(LAVENDER))];
        let mut lspans = side(&r.rel, dir, r.left.as_ref(), go == Dir::ToLeft && r.left.is_none(), tone, lc, lrole);
        let mut rspans = side(r.rels().1, dir, r.right.as_ref(), go == Dir::ToRight && r.right.is_none(), tone, rc, rrole);
        // the middle: three cells and the space before the right half
        let mut cells: Vec<char> = mid.chars().chain([' ']).collect();
        if let Some((vj, cur_left)) = link
            && (c.cursor.min(vj)..=c.cursor.max(vj)).contains(&row)
        {
            if row == c.cursor || row == vj {
                // an end: the line leaves its half (left: towards the middle; right: from
                // it, into the right half's name with an arrow: → it became that row
                // (renamed, or moved whole), ⇥ it went inside it (into a folder there)
                let on_left = if row == c.cursor { cur_left } else { !cur_left };
                let top = row == c.cursor.min(vj);
                let left_row = c.view.get(if cur_left { c.cursor } else { vj }).map(|&k| &o.rows[k]);
                let inside = left_row.and_then(|r| r.moved.as_ref()).is_some_and(|m| !m.path.is_empty() && m.path != m.row);
                let head = if inside { '⇥' } else { '→' };
                cells = match (on_left, top) {
                    (true, true) => "─╮  ".chars().collect(),
                    (true, false) => "─╯  ".chars().collect(),
                    (false, true) => vec![' ', '╭', '─', head],
                    (false, false) => vec![' ', '╰', '─', head],
                };
            } else {
                // between: down the middle; at the list's edge, where it goes on
                let last = c.offset + h - 1;
                cells[1] = if row == last && vj > last { '↓' } else if row == c.offset && vj < c.offset { '↑' } else { '│' };
            }
            if row == vj {
                for s in if cur_left { &mut rspans } else { &mut lspans } {
                    s.style = s.style.bg(tint);
                }
            }
        }
        spans.extend(lspans);
        for ch in cells {
            let st = match ch {
                '≠' => fg(blend(PEACH, BASE, tone)),
                '≈' => fg(TEAL).bold(),
                '▶' | '◀' | '▸' | '◂' => fg(blend(arrow_c, BASE, arrow_k)).bold(),
                // moved, all of it and by content: full; else fainter
                '↗' | '↘' | '↖' | '↙' => fg(blend(TEAL, BASE, if r.moved.as_ref().is_some_and(|m| m.whole() && m.sure) { 1.0 } else { 0.6 })).bold(),
                '─' | '│' | '╮' | '╯' | '╭' | '╰' | '↑' | '↓' | '→' | '⇥' => fg(TEAL).bold(),
                _ => fg(blend(state_color(State::Same), BASE, tone)),
            };
            spans.push(Span::styled(ch.to_string(), st));
        }
        spans.extend(rspans);
        let mut line = Line::from(spans);
        if cursor {
            line = line.style(Style::default().bg(SURFACE0));
        }
        lines.push(line);
    }
    f.render_widget(Paragraph::new(lines), list);
    // done and nothing listed: why, and what the other views (f) hold
    if c.view.is_empty() && c.outcome.is_some() {
        let (none, others) = empty_note(c);
        let mut note = vec![Line::styled(format!(" {none}"), fg(SUBTEXT))];
        if c.one_way.is_some() {
            note.push(Line::styled(format!(" {others}"), fg(OVERLAY0)));
        } else if !others.is_empty() {
            note.push(Line::from(vec![Span::styled(" f", fg(LAVENDER).bold()), Span::styled(format!(" switches the view: {others}"), fg(OVERLAY0))]));
        }
        f.render_widget(Paragraph::new(note), list);
    }
    // a file on one side only (not moved): its preview, as in the list (nothing to compare)
    let alone = c.focused().is_some_and(|r| r.moved.is_none() && r.left.is_none() != r.right.is_none() && r.left.as_ref().or(r.right.as_ref()).is_some_and(|m| !m.is_dir));
    if facts_area.width > 0 && alone {
        return draw_preview(f, facts_area, app);
    }
    // the focused pair's facts
    if facts_area.width > 0 {
        let mut fl: Vec<Line> = Vec::new();
        if let Some(r) = c.focused() {
            let dim = fg(OVERLAY0);
            fl.push(Line::from(Span::styled(r.rel.rsplit('/').next().unwrap_or(&r.rel).to_string(), fg(LAVENDER).bold())));
            fl.push(Line::raw(""));
            // size and date: once when the same; else left over right, the characters
            // that change bright
            let exact = |m: &crate::compare::Meta| if m.is_dir && m.files > 0 { format!("{} files", m.files) } else { grouped(m.size) };
            let when = |m: &crate::compare::Meta| m.modified.map(crate::dates::long).unwrap_or_default();
            let short = |m: &crate::compare::Meta| human_size(m.size);
            match (&r.left, &r.right) {
                (Some(l), Some(rt)) => {
                    if l.size == rt.size {
                        fl.push(Line::from(vec![Span::styled("Size      ", dim), Span::styled(short(l), fg(TEXT)), Span::styled(format!("  ({})", exact(l)), dim)]));
                    } else {
                        // the short sizes padded alike, so the brackets line up
                        let w = short(l).len().max(short(rt).len());
                        let (el, er) = (exact(l), exact(rt));
                        let ew = el.len().max(er.len());
                        fl.extend(changed_pair("Size      ", &format!("{:<w$}  ({el:>ew$})", short(l)), &format!("{:<w$}  ({er:>ew$})", short(rt))));
                    }
                    let (wl, wr) = (when(l), when(rt));
                    if wl == wr {
                        fl.push(Line::from(vec![Span::styled("Modified  ", dim), Span::styled(wl, fg(TEXT))]));
                    } else {
                        fl.extend(changed_pair("Modified  ", &wl, &wr));
                    }
                }
                (Some(m), None) | (None, Some(m)) => {
                    let c = if r.left.is_some() { GREEN } else { BLUE };
                    fl.push(Line::from(vec![Span::styled("Size      ", dim), Span::styled(short(m), fg(c)), Span::styled(format!("  ({})", exact(m)), dim)]));
                    fl.push(Line::from(vec![Span::styled("Modified  ", dim), Span::styled(when(m), fg(c))]));
                }
                (None, None) => {}
            }
            fl.push(Line::raw(""));
            let verdict = match (r.state, &r.left, &r.right) {
                _ if r.renamed().is_some() => "renamed".to_string(),
                (State::Same, ..) if r.same_content => "the same contents, only the date differs".to_string(),
                (State::Same, ..) => "the same".to_string(),
                (State::Left, Some(_), None) => "only on the left".into(),
                (State::Right, None, Some(_)) => "only on the right".into(),
                (s @ (State::Left | State::Right), Some(l), Some(rt)) => {
                    let gap = match (l.modified, rt.modified) {
                        (Some(a), Some(b)) => apart(a.duration_since(b).unwrap_or_else(|e| e.duration())),
                        _ => String::new(),
                    };
                    format!("{} is newer by {gap}", if s == State::Left { "left" } else { "right" })
                }
                _ => "they differ, neither is newer".into(),
            };
            fl.push(Line::styled(verdict, fg(if r.renamed().is_some() { TEAL } else { state_color(r.state) }).bold()));
            // moved: where it is on the other side, how much of it, and how sure
            if let Some(m) = &r.moved {
                let other = if r.left.is_some() { "right" } else { "left" };
                let place = if m.path.is_empty() { "the top".to_string() } else if r.is_dir() { format!("{}/", m.path) } else { m.path.clone() };
                let what = if let Some(new) = r.renamed() {
                    format!("on the {other}: {new}{}", if r.is_dir() { "/" } else { "" })
                } else if !r.is_dir() {
                    format!("moved: on the {other} as {place}")
                } else if m.whole() {
                    format!("moved: all {} files on the {other} in {place}", m.of)
                } else {
                    format!("partly moved: {} of {} files on the {other} in {place}", m.files, m.of)
                };
                fl.push(Line::styled(what, fg(TEAL).bold()));
                // what each direction would move (the one set bright)
                use crate::compare::Dir;
                let go = c.dir(r);
                for (d, key, side) in [(Dir::ToRight, ">", "right"), (Dir::ToLeft, "<", "left")] {
                    if let Some((from, to)) = r.move_for(d) {
                        let col = if go == d { YELLOW } else { OVERLAY0 };
                        fl.push(Line::from(vec![Span::styled(format!("{key} "), fg(col).bold()), Span::styled(format!("on the {side}: {from} → {to}"), fg(col))]));
                    }
                }
                if let Some((vj, _)) = link {
                    let n = vj.abs_diff(c.cursor);
                    fl.push(Line::styled(format!("tab: the other half, {n} row{} {}", if n == 1 { "" } else { "s" }, if vj > c.cursor { "down" } else { "up" }), fg(OVERLAY0)));
                }
                fl.push(Line::styled(if m.sure { "the same contents" } else { "probably: the same name, size and date (not read)" }, fg(OVERLAY0)));
            }
            // the differences inside: below the facts; reading, in place of them
            let width = facts_w.saturating_sub(3) as usize;
            // (two files that differ, or a probable move: its two paths)
            if c.diff_paths(r).is_some() {
                let body = match c.diffs.get(&r.rel) {
                    Some(d) => diff_lines(d, width, wrap),
                    _ => vec![Line::styled("reading both…", dim)],
                };
                if c.reading {
                    let head = fl[0].clone();
                    let verdict_line = fl[fl.len() - 1].clone();
                    let room = (facts_area.height as usize).saturating_sub(4);
                    c.diff_scroll = c.diff_scroll.min(body.len().saturating_sub(room));
                    fl = vec![head, verdict_line, Line::raw("")];
                    fl.extend(body.into_iter().skip(c.diff_scroll));
                } else {
                    // the wheel scrolls it here too
                    let room = (facts_area.height as usize).saturating_sub(fl.len() + 2);
                    c.diff_scroll = c.diff_scroll.min(body.len().saturating_sub(room));
                    fl.push(Line::raw(""));
                    fl.extend(body.into_iter().skip(c.diff_scroll));
                }
            }
        }
        // moved, the same bytes: the file's preview below the facts
        let rows_w = facts_area.width.saturating_sub(3).max(1) as usize;
        let used: u16 = fl.iter().map(|l| l.width().max(1).div_ceil(rows_w) as u16).sum();
        let below = c.focused().is_some_and(|r| r.moved.as_ref().is_some_and(|m| m.sure) && r.left.as_ref().or(r.right.as_ref()).is_some_and(|m| !m.is_dir));
        f.render_widget(Paragraph::new(fl).wrap(ratatui::widgets::Wrap { trim: false }), Rect { x: facts_area.x + 2, width: facts_area.width.saturating_sub(3), y: facts_area.y + 1, height: facts_area.height.saturating_sub(1) });
        if below && used + 4 < facts_area.height {
            draw_preview(f, Rect { y: facts_area.y + used + 1, height: facts_area.height - used - 1, ..facts_area }, app);
        }
    }
}

/// How far a running comparison got: the share of the two folders' bytes passed and the
/// time left at the rate so far (their sizes known), else the items and bytes passed. By
/// content and slow, the way to a quick one: `b`, by size and date.
pub(super) fn progress_text(sizes: &crate::sizes::Sizes, c: &crate::app::CompareView) -> String {
    use std::sync::atomic::Ordering::Relaxed;
    let items = c.seen.items.load(Relaxed);
    if c.seen.matching.load(Relaxed) {
        let (done, total) = (c.seen.match_done.load(Relaxed), c.seen.match_total.load(Relaxed));
        let mut s = format!("comparing… moved files, {items} items");
        if total > 0 {
            s = format!("comparing… moved files {} %", (done as f64 * 100.0 / total as f64).min(99.0) as u64);
            let since = c.seen.match_started.lock().ok().and_then(|s| *s).map(|t| t.elapsed());
            if let Some(l) = since.and_then(|e| crate::ui::footer::time_left(done, total, e)) {
                s.push_str(&format!("  {l}"));
            }
        }
        return s;
    }
    let mut s = format!("comparing by {}…", if c.opts.quick { "size and date" } else { "content" });
    let done = c.seen.bytes.load(Relaxed);
    let size = |p: &std::path::Path| match sizes.get(p) {
        crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => Some(b),
        _ => None,
    };
    let total = size(&c.left).zip(size(&c.right)).map(|(l, r)| l + r).filter(|&t| t > 0);
    let elapsed = c.started.elapsed();
    match total {
        // (folders left out by search_skip are in the sizes: never quite all of it)
        Some(t) => s.push_str(&format!(" {} %", (done as f64 * 100.0 / t as f64).min(99.0) as u64)),
        None => s.push_str(&format!(" {items} items, {}", crate::listing::rough_size(done))),
    }
    if let Some(l) = total.and_then(|t| crate::ui::footer::time_left(done, t, elapsed)) {
        s.push_str(&format!("  {l}"));
    }
    // reading takes a while: the quick way, said where the wait is
    let slow = match total {
        Some(t) if done > 0 && done < t => elapsed.as_secs_f64() * (t - done) as f64 / done as f64 > 60.0,
        _ => elapsed.as_secs() >= 20,
    };
    if !c.opts.quick && slow {
        s.push_str("  b: by size and date, quicker");
    }
    s
}

/// An empty compare list: what the view (`f`) found none of, and what the others hold
/// (`2 new · 15 moved`; empty: nothing anywhere).
fn empty_note(c: &crate::app::CompareView) -> (&'static str, String) {
    use crate::app::Show;
    use crate::compare::Dir;
    // one way only: that is what hides the rest
    match c.one_way {
        Some(Dir::ToRight) => return ("Nothing goes to the right.", "] shows both ways".into()),
        Some(Dir::ToLeft) => return ("Nothing goes to the left.", "[ shows both ways".into()),
        _ => {}
    }
    let t = c.tally();
    let none = match c.show {
        Show::Changed => "No changed files.",
        Show::ChangedNew => "Nothing changed or new.",
        Show::Moved => "Nothing moved.",
        Show::All => "Nothing in either folder.",
    };
    let counts = [(t.differ, "changed"), (t.only_left + t.only_right, "new"), (t.moved, "moved"), (t.same, "same")];
    let others: Vec<String> = counts.iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
    (none, others.join(" · "))
}
