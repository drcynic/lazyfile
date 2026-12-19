//! Markdown in the preview, read like a page: paragraphs joined (the preview wraps them),
//! headings without their `#`, links as underlined text, lists with bullets, quotes,
//! code blocks highlighted. After lazyissue's renderer.
use crate::theme::{BLUE, GREEN, LAVENDER, OVERLAY0, PEACH, SAPPHIRE, SUBTEXT, SURFACE1, TEAL, TEXT};
use ratatui::prelude::*;
use std::path::Path;

/// A rule line: drawn as wide as the preview.
pub const RULE: &str = "\u{2500}";

fn fg(c: Color) -> Style {
    Style::default().fg(c)
}

/// The rendered lines, and for each the source line (0-based) it starts at.
pub fn render(src: &str, max_lines: usize) -> (Vec<Line<'static>>, Vec<usize>) {
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut map: Vec<usize> = Vec::new();
    // a paragraph or list item being joined: its source line, prefix spans, text
    let mut para: Option<(usize, Vec<Span<'static>>, String, Style)> = None;
    let mut code: Option<(String, Vec<String>, usize)> = None;
    let mut in_comment = false;
    let lines: Vec<&str> = src.lines().collect();
    let flush = |para: &mut Option<(usize, Vec<Span<'static>>, String, Style)>, out: &mut Vec<Line<'static>>, map: &mut Vec<usize>| {
        if let Some((at, mut pre, text, base)) = para.take() {
            pre.extend(inline(&text, base));
            out.push(Line::from(pre));
            map.push(at);
        }
    };
    for (n, raw) in lines.iter().enumerate() {
        if out.len() >= max_lines {
            break;
        }
        let l = raw.trim_end_matches('\r');
        let t = l.trim_start();
        // fenced code: collected, then highlighted by its language
        if let Some((lang, body, at)) = code.as_mut() {
            if t.starts_with("```") || t.starts_with("~~~") {
                let fake = format!("x.{}", if lang.is_empty() { "txt" } else { lang.as_str() });
                let text = body.join("\n");
                let hl = crate::preview::highlight_text(Path::new(&fake), &text, max_lines);
                let first = *at;
                for (i, line) in hl.into_iter().enumerate() {
                    let mut spans = vec![Span::raw("  ")];
                    spans.extend(line.spans);
                    out.push(Line::from(spans));
                    map.push(first + 1 + i);
                }
                out.push(Line::styled(format!("  {}", "╌".repeat(24)), fg(SURFACE1)));
                map.push(n);
                code = None;
            } else {
                body.push(l.to_string());
            }
            continue;
        }
        if in_comment {
            in_comment = !l.contains("-->");
            continue;
        }
        if t.starts_with("<!--") {
            in_comment = !l.contains("-->");
            continue;
        }
        if let Some(lang) = t.strip_prefix("```").or_else(|| t.strip_prefix("~~~")) {
            flush(&mut para, &mut out, &mut map);
            let lang = lang.trim().split(|c: char| c.is_whitespace() || c == ',' || c == '{').next().unwrap_or("").to_lowercase();
            out.push(Line::styled(format!("  {}", "╌".repeat(24)), fg(SURFACE1)));
            map.push(n);
            code = Some((lang, Vec::new(), n));
            continue;
        }
        let indent = l.len() - t.len();
        // blank: ends a paragraph; runs of blanks become one
        if t.is_empty() {
            flush(&mut para, &mut out, &mut map);
            if out.last().is_some_and(|l| l.width() > 0) {
                out.push(Line::raw(""));
                map.push(n);
            }
            continue;
        }
        // headings: no #, bold, the top levels underlined
        if t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') {
            flush(&mut para, &mut out, &mut map);
            let level = t.len() - t.trim_start_matches('#').len();
            let text = t.trim_start_matches('#').trim().trim_end_matches('#').trim();
            let style = match level {
                1 => fg(BLUE).bold().underlined(),
                2 => fg(BLUE).bold(),
                3 => fg(LAVENDER).bold(),
                _ => fg(SUBTEXT).bold(),
            };
            out.push(Line::from(inline(text, style)));
            map.push(n);
            continue;
        }
        // rules
        if t.len() >= 3 && (t.chars().all(|c| c == '-' || c == ' ') || t.chars().all(|c| c == '*' || c == ' ') || t.chars().all(|c| c == '_' || c == ' ')) && t.chars().filter(|c| !c.is_whitespace()).count() >= 3 {
            flush(&mut para, &mut out, &mut map);
            out.push(Line::styled(RULE.repeat(3), fg(SURFACE1)));
            map.push(n);
            continue;
        }
        // tables: as they are, faint pipes
        if t.starts_with('|') {
            flush(&mut para, &mut out, &mut map);
            let spans: Vec<Span<'static>> = t
                .split_inclusive('|')
                .flat_map(|cell| {
                    let (text, bar) = cell.strip_suffix('|').map_or((cell, ""), |c| (c, "|"));
                    let mut v = inline(text, fg(TEXT));
                    if !bar.is_empty() {
                        v.push(Span::styled("│", fg(SURFACE1)));
                    }
                    v
                })
                .collect();
            out.push(Line::from(spans));
            map.push(n);
            continue;
        }
        // list items (and task items): a bullet, the text joined with what follows
        let pad = Span::raw(" ".repeat(indent));
        if let Some((marker, rest)) = list_item(t) {
            flush(&mut para, &mut out, &mut map);
            para = Some((n, vec![pad, marker], rest.to_string(), fg(TEXT)));
            continue;
        }
        if let Some(r) = t.strip_prefix('>') {
            // quotes: joined like paragraphs
            let r = r.trim_start();
            match para.as_mut() {
                Some((_, pre, text, _)) if pre.first().is_some_and(|s| s.content == "▎ ") && !r.is_empty() => {
                    text.push(' ');
                    text.push_str(r);
                }
                _ => {
                    flush(&mut para, &mut out, &mut map);
                    para = Some((n, vec![Span::styled("▎ ", fg(SURFACE1))], r.to_string(), fg(SUBTEXT).italic()));
                }
            }
            continue;
        }
        // text: joins the paragraph or list item before it (a hard break "  " or "\" ends
        // the line there)
        let hard = l.ends_with("  ") || l.ends_with('\\');
        let text = t.trim_end_matches('\\').trim_end();
        match para.as_mut() {
            Some((_, pre, buf, _)) if !pre.first().is_some_and(|s| s.content == "▎ ") => {
                if buf.ends_with('\u{0}') {
                    buf.pop();
                    flush(&mut para, &mut out, &mut map);
                    para = Some((n, vec![Span::raw(" ".repeat(indent))], text.to_string(), fg(TEXT)));
                } else {
                    buf.push(' ');
                    buf.push_str(text);
                }
            }
            _ => {
                flush(&mut para, &mut out, &mut map);
                para = Some((n, vec![pad], text.to_string(), fg(TEXT)));
            }
        }
        if hard && let Some((_, _, buf, _)) = para.as_mut() {
            buf.push('\u{0}');
        }
    }
    if let Some(p) = para.as_mut() {
        p.2 = p.2.trim_end_matches('\u{0}').to_string();
    }
    flush(&mut para, &mut out, &mut map);
    for l in &mut out {
        for s in &mut l.spans {
            if s.content.contains('\u{0}') {
                s.content = s.content.replace('\u{0}', "").into();
            }
        }
    }
    (out, map)
}

/// A list item's bullet and text: `- `, `* `, `+ `, `1. `, `1) `, with `[ ]` / `[x]`.
fn list_item(t: &str) -> Option<(Span<'static>, &str)> {
    let rest = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("+ "));
    if let Some(r) = rest {
        if let Some(r) = r.strip_prefix("[ ] ") {
            return Some((Span::styled("☐ ", fg(OVERLAY0)), r));
        }
        if let Some(r) = r.strip_prefix("[x] ").or_else(|| r.strip_prefix("[X] ")) {
            return Some((Span::styled("☑ ", fg(GREEN)), r));
        }
        return Some((Span::styled("• ", fg(LAVENDER)), r));
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits < 10 {
        let after = &t[digits..];
        if let Some(r) = after.strip_prefix(". ").or_else(|| after.strip_prefix(") ")) {
            return Some((Span::styled(format!("{}. ", &t[..digits]), fg(LAVENDER)), r));
        }
    }
    None
}

/// The end of a bare URL at the start of `s`.
fn url_len(s: &str) -> usize {
    let end = s.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ')' | ']' | '|')).unwrap_or(s.len());
    s[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']).len()
}

/// Inline marks: `code`, **bold**, *italic* / _italic_, ~~struck~~, [links](…) as their
/// text underlined, images as their alt text, bare URLs underlined.
pub fn inline(s: &str, base: Style) -> Vec<Span<'static>> {
    let link = base.fg(SAPPHIRE).underlined();
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut rest = s;
    macro_rules! flush {
        () => {
            if !buf.is_empty() {
                out.push(Span::styled(std::mem::take(&mut buf), base));
            }
        };
    }
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('`')
            && let Some(end) = r.find('`')
        {
            flush!();
            out.push(Span::styled(r[..end].to_string(), base.fg(PEACH)));
            rest = &r[end + 1..];
            continue;
        }
        let mut marked = false;
        for (mark, style) in [("**", base.bold()), ("__", base.bold()), ("~~", base.crossed_out())] {
            if let Some(r) = rest.strip_prefix(mark)
                && let Some(end) = r.find(mark)
                && end > 0
            {
                flush!();
                out.extend(inline(&r[..end], style));
                rest = &r[end + mark.len()..];
                marked = true;
                break;
            }
        }
        if marked {
            continue;
        }
        // *italic* / _italic_ (not inside words for _)
        if let Some(c) = rest.chars().next().filter(|c| *c == '*' || *c == '_') {
            let r = &rest[1..];
            let word_before = buf.chars().last().is_some_and(|b| b.is_alphanumeric());
            if !(c == '_' && word_before)
                && !r.starts_with(' ')
                && let Some(end) = r.find(c)
                && end > 0
                && !r[..end].ends_with(' ')
            {
                flush!();
                out.extend(inline(&r[..end], base.italic()));
                rest = &r[end + 1..];
                continue;
            }
        }
        // a linked image: [![alt](img)](url)
        if rest.starts_with("[![")
            && let Some(mid) = rest.find(")](")
            && let Some(end) = rest[mid + 3..].find(')')
        {
            let alt = rest[3..].split(']').next().unwrap_or("image");
            flush!();
            out.push(Span::styled(format!("▣ {alt}"), base.fg(TEAL)));
            rest = &rest[mid + 3 + end + 1..];
            continue;
        }
        let img = rest.starts_with("![");
        if (img || rest.starts_with('['))
            && let Some(close) = rest.find("](")
            && let Some(end) = rest[close..].find(')')
        {
            let text = &rest[if img { 2 } else { 1 }..close];
            if !text.contains('[') || text.starts_with("![") {
                flush!();
                if img {
                    out.push(Span::styled(format!("▣ {}", if text.is_empty() { "image" } else { text }), base.fg(TEAL)));
                } else if text.starts_with("![") {
                    // a linked image (badges): its alt text
                    let alt = text.trim_start_matches("![").split(']').next().unwrap_or("image");
                    out.push(Span::styled(format!("▣ {alt}"), base.fg(TEAL)));
                } else {
                    out.extend(inline(text, link));
                }
                rest = &rest[close + end + 1..];
                continue;
            }
        }
        if (rest.starts_with("<http://") || rest.starts_with("<https://"))
            && let Some(end) = rest.find('>')
        {
            flush!();
            out.push(Span::styled(rest[1..end].to_string(), link));
            rest = &rest[end + 1..];
            continue;
        }
        if (rest.starts_with("http://") || rest.starts_with("https://")) && buf.chars().last().is_none_or(|c| c.is_whitespace() || c == '(') {
            let n = url_len(rest);
            flush!();
            out.push(Span::styled(rest[..n].to_string(), link));
            rest = &rest[n..];
            continue;
        }
        let ch = rest.chars().next().unwrap_or(' ');
        buf.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    flush!();
    out
}

/// `line` as the preview shows it wrapped to `width`: Markdown items hang under their text,
/// then rows break at spaces (a word longer than a row is cut). The preview draws these rows
/// itself, so it can scroll by them.
pub fn wrap_rows(line: Line<'static>, width: usize, markdown: bool) -> Vec<Line<'static>> {
    let parts = if markdown { hang_wrap(vec![line], width) } else { vec![line] };
    parts.into_iter().flat_map(|l| word_rows(l, width)).collect()
}

fn word_rows(line: Line<'static>, width: usize) -> Vec<Line<'static>> {
    use unicode_width::UnicodeWidthChar;
    if width == 0 || line.width() <= width {
        return vec![line];
    }
    let style = line.style;
    let cells: Vec<(char, Style)> = line.spans.iter().flat_map(|s| s.content.chars().map(move |c| (c, s.style))).collect();
    let mut rows = Vec::new();
    let mut start = 0;
    while start < cells.len() {
        let (mut end, mut w) = (start, 0);
        while end < cells.len() {
            let cw = cells[end].0.width().unwrap_or(0);
            if w + cw > width {
                break;
            }
            w += cw;
            end += 1;
        }
        // (a character wider than the row: on a row of its own)
        end = end.max(start + 1);
        if end < cells.len()
            && let Some(sp) = (start + 1..end).rev().find(|&i| cells[i].0 == ' ')
        {
            end = sp + 1;
        }
        let mut spans: Vec<Span<'static>> = Vec::new();
        for &(c, st) in &cells[start..end] {
            match spans.last_mut() {
                Some(l) if l.style == st => l.content.to_mut().push(c),
                _ => spans.push(Span::styled(c.to_string(), st)),
            }
        }
        rows.push(Line::from(spans).style(style));
        start = end;
    }
    rows
}

/// Wrap list items and quotes to `width` with a hanging indent: continuation rows start
/// under the item's text (quotes repeat their bar). Rules stretch to the width. Other
/// lines are left to the paragraph's own wrapping.
pub fn hang_wrap(lines: Vec<Line<'static>>, width: usize) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for line in lines {
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        if !text.is_empty() && text.chars().all(|c| c.to_string() == RULE) {
            out.push(Line::styled(RULE.repeat(width), line.spans.first().map(|s| s.style).unwrap_or_default()));
            continue;
        }
        let lead = text.len() - text.trim_start().len();
        let rest = &text[lead..];
        let marker = ["• ", "☐ ", "☑ ", "▎ "].iter().find(|m| rest.starts_with(**m)).map(|m| m.chars().count()).or_else(|| {
            let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
            (digits > 0 && rest[digits..].starts_with(". ")).then_some(digits + 2)
        });
        let Some(marker) = marker else {
            out.push(line);
            continue;
        };
        let hang = lead + marker;
        if line.width() <= width || hang + 10 > width {
            out.push(line);
            continue;
        }
        let quote = rest.starts_with("▎ ");
        // cells (char, style), then rows at word breaks
        let cells: Vec<(char, Style)> = line.spans.iter().flat_map(|s| s.content.chars().map(move |c| (c, s.style))).collect();
        let bar_style = line.spans.iter().find(|s| s.content.contains('▎')).map(|s| s.style).unwrap_or_default();
        let mut start = 0;
        let mut first = true;
        while start < cells.len() {
            let room = if first { width } else { width - hang };
            let mut end = (start + room).min(cells.len());
            if end < cells.len()
                && let Some(sp) = (start + 1..end).rev().find(|&i| cells[i].0 == ' ')
            {
                end = sp + 1;
            }
            let mut spans: Vec<Span<'static>> = Vec::new();
            if !first {
                if quote {
                    spans.push(Span::raw(" ".repeat(lead)));
                    spans.push(Span::styled("▎ ", bar_style));
                    spans.push(Span::raw(" ".repeat(hang - lead - 2)));
                } else {
                    spans.push(Span::raw(" ".repeat(hang)));
                }
            }
            for &(c, st) in &cells[start..end] {
                match spans.last_mut() {
                    Some(last) if last.style == st => last.content.to_mut().push(c),
                    _ => spans.push(Span::styled(c.to_string(), st)),
                }
            }
            out.push(Line::from(spans));
            start = end;
            first = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(l: &Line) -> String {
        l.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn reads_like_a_page() {
        let src = "# Title\n\nA paragraph that\nruns on.\n\n- one\n  more\n- [x] done\n\n> quoted\n> on\n\nSee [the guide](https://example.com/x) and `code`.\n\n---\n```rust\nfn main() {}\n```\n";
        let (lines, map) = render(src, 1000);
        let t: Vec<String> = lines.iter().map(text).collect();
        assert_eq!(t[0], "Title");
        assert!(lines[0].spans[0].style.add_modifier.contains(Modifier::UNDERLINED));
        assert_eq!(t[2], "A paragraph that runs on.", "lines join");
        assert_eq!(t[4], "• one more");
        assert_eq!(t[5], "☑ done");
        assert_eq!(t[7], "▎ quoted on");
        assert_eq!(t[9], "See the guide and code.", "links show their text");
        assert_eq!(t[11], RULE.repeat(3));
        assert!(t[13].contains("fn main"));
        // where each rendered line starts in the source
        assert_eq!(map[2], 2);
        assert_eq!(map[4], 5);
        assert_eq!(map[13], 16);
    }

    #[test]
    fn hard_breaks_and_badges() {
        let (lines, _) = render("one  \ntwo\n[![CI](https://x/badge.svg)](https://x)\n", 100);
        let t: Vec<String> = lines.iter().map(text).collect();
        assert_eq!(t[0], "one");
        assert_eq!(t[1], "two ▣ CI");
    }

    #[test]
    fn list_items_hang() {
        let l = Line::from(vec![Span::raw("• "), Span::raw("alpha beta gamma delta epsilon zeta")]);
        let rows: Vec<String> = hang_wrap(vec![l], 20).iter().map(text).collect();
        assert_eq!(rows, ["• alpha beta gamma ", "  delta epsilon zeta"]);
    }
}
