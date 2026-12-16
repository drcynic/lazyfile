//! Documents as Markdown, for the preview: HTML, Word (.docx), OpenDocument (.odt,
//! .ods, .odp), PowerPoint (.pptx), Excel (.xlsx), EPUB and RTF. Only what reads well
//! in a terminal is kept: headings, paragraphs, lists, quotes, tables, links, bold and
//! italic. No external tools; the Office formats are zips of XML.
use std::io::Read;
use std::path::Path;
use unicode_width::UnicodeWidthStr;

/// A document read for the preview: as Markdown, and facts about it.
pub struct Doc {
    pub markdown: String,
    pub facts: Vec<(String, String)>,
}

/// The most read from a document's XML parts (a zip entry, an HTML file).
const PART_MAX: u64 = 32 << 20;
/// The most Markdown made (a long book: its start).
const OUT_MAX: usize = 400_000;
/// Rows of a spreadsheet shown, and the widest a table cell gets.
const ROWS_MAX: usize = 300;
const CELL_MAX: usize = 40;

/// The file as Markdown, when it is one of the formats read here (by extension).
/// None for any other file, or one that can't be read (then it previews as before).
pub fn read(path: &Path, max_bytes: u64) -> Option<Doc> {
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    let (markdown, mut facts) = match ext.as_str() {
        "html" | "htm" | "xhtml" => {
            let s = read_text(path, max_bytes.max(1 << 20))?;
            let (md, title) = html(&s);
            (md, title.map(|t| vec![("Title".to_string(), t)]).unwrap_or_default())
        }
        "rtf" => (rtf(&read_text(path, max_bytes.max(4 << 20))?), Vec::new()),
        "docx" | "docm" | "dotx" => (docx(&part(path, "word/document.xml")?), Vec::new()),
        "odt" | "ott" | "ods" | "odp" => (odf(&part(path, "content.xml")?), Vec::new()),
        "pptx" => pptx(path)?,
        "xlsx" | "xlsm" => xlsx(path)?,
        "epub" => (epub(path)?, Vec::new()),
        _ => return None,
    };
    let words = markdown.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
    if !matches!(ext.as_str(), "xlsx" | "xlsm" | "ods") {
        facts.push(("Words".into(), words.to_string()));
    }
    Some(Doc { markdown, facts })
}

fn read_text(path: &Path, max: u64) -> Option<String> {
    let mut buf = Vec::new();
    std::fs::File::open(path).ok()?.take(max).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn zip_of(path: &Path) -> Option<zip::ZipArchive<std::io::BufReader<std::fs::File>>> {
    zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path).ok()?)).ok()
}

fn entry(z: &mut zip::ZipArchive<std::io::BufReader<std::fs::File>>, name: &str) -> Option<String> {
    let e = z.by_name(name).ok()?;
    let mut buf = Vec::new();
    e.take(PART_MAX).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// One part of a zip-based document.
fn part(path: &Path, name: &str) -> Option<String> {
    entry(&mut zip_of(path)?, name)
}

// ----- markup -----

#[derive(Debug, PartialEq)]
enum Tok<'a> {
    /// A start tag: its name (lower case), its attributes, whether it closes itself.
    Open(String, &'a str, bool),
    Close(String),
    Text(&'a str),
}

/// HTML or XML as tags and text; lenient (a stray `<` is text). The contents of
/// `script` and `style` are skipped.
fn tokens(s: &str) -> Vec<Tok<'_>> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'<' {
            // (from i itself, not i + 1: that may be inside a character, like か)
            let e = s[i..].find('<').map_or(s.len(), |e| i + e);
            out.push(Tok::Text(&s[i..e]));
            i = e;
            continue;
        }
        let rest = &s[i..];
        if rest.starts_with("<!--") {
            i = rest.find("-->").map_or(s.len(), |e| i + e + 3);
            continue;
        }
        if let Some(c) = rest.strip_prefix("<![CDATA[") {
            let e = c.find("]]>").unwrap_or(c.len());
            out.push(Tok::Text(&c[..e]));
            i += 9 + e + 3;
            continue;
        }
        let next = b.get(i + 1).copied().unwrap_or(b' ');
        if !(next.is_ascii_alphabetic() || matches!(next, b'/' | b'!' | b'?')) {
            out.push(Tok::Text("<"));
            i += 1;
            continue;
        }
        // the end of the tag: the first > outside quotes
        let mut j = i + 1;
        let mut quote = 0u8;
        while j < b.len() {
            match b[j] {
                q @ (b'"' | b'\'') if quote == 0 => quote = q,
                q if q == quote => quote = 0,
                b'>' if quote == 0 => break,
                _ => {}
            }
            j += 1;
        }
        let inner = &s[i + 1..j.min(s.len())];
        i = (j + 1).min(s.len());
        if matches!(next, b'!' | b'?') {
            continue;
        }
        if let Some(name) = inner.strip_prefix('/') {
            out.push(Tok::Close(name.trim().to_ascii_lowercase()));
            continue;
        }
        let closes = inner.ends_with('/');
        let inner = inner.trim_end_matches('/');
        let (name, attrs) = inner.split_once(|c: char| c.is_whitespace()).unwrap_or((inner, ""));
        let name = name.to_ascii_lowercase();
        if !closes && matches!(name.as_str(), "script" | "style") {
            // to its end tag, unread
            let end = format!("</{name}");
            i = find_ci(s, i, &end).unwrap_or(s.len());
        }
        out.push(Tok::Open(name, attrs, closes));
    }
    out
}

fn find_ci(s: &str, from: usize, needle: &str) -> Option<usize> {
    let (h, n) = (s.as_bytes(), needle.as_bytes());
    (from..h.len().saturating_sub(n.len() - 1)).find(|&k| h[k..k + n.len()].eq_ignore_ascii_case(n))
}

/// An attribute's value (`name="…"`, `name='…'` or `name=…`).
fn attr(attrs: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(k) = attrs[from..].find(name).map(|k| k + from) {
        from = k + name.len();
        let before_ok = k == 0 || attrs[..k].ends_with(|c: char| c.is_whitespace());
        let after = attrs[from..].trim_start();
        let Some(v) = after.strip_prefix('=').filter(|_| before_ok) else { continue };
        let v = v.trim_start();
        let val = match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or(""),
            _ => v.split(|c: char| c.is_whitespace()).next().unwrap_or(""),
        };
        return Some(decode(val));
    }
    None
}

/// Character references: `&amp;`, `&#233;`, `&#xE9;` and the common named ones.
fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(k) = rest.find('&') {
        out.push_str(&rest[..k]);
        rest = &rest[k..];
        let end = rest[1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).map(|e| e + 1);
        let Some(end) = end.filter(|&e| rest[e..].starts_with(';') && e > 1) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = if let Some(n) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
            u32::from_str_radix(n, 16).ok().and_then(char::from_u32)
        } else if let Some(n) = name.strip_prefix('#') {
            n.parse().ok().and_then(char::from_u32)
        } else {
            named(name)
        };
        match ch {
            Some(c) => out.push(c),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn named(n: &str) -> Option<char> {
    Some(match n {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "laquo" => '«',
        "raquo" => '»',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "bdquo" => '„',
        "bull" => '•',
        "middot" => '·',
        "euro" => '€',
        "deg" => '°',
        "times" => '×',
        "auml" => 'ä',
        "ouml" => 'ö',
        "uuml" => 'ü',
        "Auml" => 'Ä',
        "Ouml" => 'Ö',
        "Uuml" => 'Ü',
        "szlig" => 'ß',
        "eacute" => 'é',
        "egrave" => 'è',
        "aacute" => 'á',
        "agrave" => 'à',
        "ccedil" => 'ç',
        _ => return None,
    })
}

/// Markdown being written: blocks apart by a blank line, quotes prefixed.
#[derive(Default)]
struct Md {
    out: String,
    quote: usize,
}

impl Md {
    fn trim_end(&mut self) {
        while self.out.ends_with([' ', '\t']) {
            self.out.pop();
        }
    }
    /// A new block (a blank line before it).
    fn block(&mut self) {
        self.trim_end();
        if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            self.out.push_str(if self.out.ends_with('\n') { "\n" } else { "\n\n" });
        }
    }
    /// A new line (a list item, a table row).
    fn line(&mut self) {
        self.trim_end();
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }
    fn lead(&mut self) {
        if self.out.is_empty() || self.out.ends_with('\n') {
            for _ in 0..self.quote {
                self.out.push_str("> ");
            }
        }
    }
    fn push(&mut self, s: &str) {
        self.lead();
        self.out.push_str(s);
    }
    /// Running text: white space collapsed, none at a line's start.
    fn text(&mut self, s: &str) {
        let mut t = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() {
            if !s.is_empty() && !self.out.is_empty() && !self.out.ends_with([' ', '\n']) {
                self.out.push(' ');
            }
            return;
        }
        if s.starts_with(char::is_whitespace) && !self.out.is_empty() && !self.out.ends_with([' ', '\n']) {
            t.insert(0, ' ');
        }
        if s.ends_with(char::is_whitespace) {
            t.push(' ');
        }
        self.push(&t);
    }
    fn table(&mut self, rows: &[Vec<String>]) {
        self.block();
        let lines = table(rows);
        for l in lines {
            self.push(&l);
            self.out.push('\n');
        }
        self.block();
    }
    fn done(self) -> String {
        let mut s = String::with_capacity(self.out.len());
        let mut blank = 0;
        for l in self.out.lines() {
            let l = l.trim_end();
            if l.trim_start_matches("> ").trim().is_empty() && !l.starts_with('>') {
                blank += 1;
                if blank > 1 {
                    continue;
                }
                s.push('\n');
            } else {
                blank = 0;
                s.push_str(l);
                s.push('\n');
            }
        }
        s.trim().to_string()
    }
}

/// Rows as a Markdown table, the columns padded alike (the preview shows tables as
/// they are), cells cut at `CELL_MAX`.
fn table(rows: &[Vec<String>]) -> Vec<String> {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return Vec::new();
    }
    let cut = |s: &str| -> String {
        let s = s.replace('|', "/");
        if s.width() <= CELL_MAX {
            s
        } else {
            let mut t: String = s.chars().take(CELL_MAX - 1).collect();
            t.push('…');
            t
        }
    };
    let cells: Vec<Vec<String>> = rows.iter().map(|r| (0..cols).map(|c| cut(r.get(c).map_or("", |s| s.trim()))).collect()).collect();
    let widths: Vec<usize> = (0..cols).map(|c| cells.iter().map(|r| r[c].width()).max().unwrap_or(0).max(1)).collect();
    let mut out = Vec::new();
    for (n, r) in cells.iter().enumerate() {
        let parts: Vec<String> = r.iter().zip(&widths).map(|(c, &w)| format!("{c}{}", " ".repeat(w - c.width()))).collect();
        out.push(format!("| {} |", parts.join(" | ")));
        if n == 0 && cells.len() > 1 {
            let rule: Vec<String> = widths.iter().map(|&w| "-".repeat(w)).collect();
            out.push(format!("| {} |", rule.join(" | ")));
        }
    }
    out
}

// ----- HTML -----

/// HTML as Markdown, and its title.
fn html(src: &str) -> (String, Option<String>) {
    let mut md = Md::default();
    let mut skip = 0usize;
    let mut lists: Vec<Option<usize>> = Vec::new();
    let mut links: Vec<Option<String>> = Vec::new();
    let mut pre = false;
    let mut title: Option<String> = None;
    let mut in_title = false;
    let mut has_h1 = false;
    let mut rows: Vec<Vec<String>> = Vec::new();
    // a table cell being read: its text goes here, not into the page
    let mut cell: Option<Md> = None;
    for t in tokens(src) {
        if md.out.len() > OUT_MAX {
            break;
        }
        let w: &mut Md = cell.as_mut().unwrap_or(&mut md);
        match t {
            Tok::Text(s) => {
                if in_title {
                    title.get_or_insert_with(String::new).push_str(&decode(s));
                }
                if skip > 0 {
                    continue;
                }
                let s = decode(s);
                if pre {
                    w.push(&s);
                } else {
                    w.text(&s);
                }
            }
            Tok::Open(n, a, closes) => match n.as_str() {
                "title" if !closes => in_title = true,
                "script" | "style" | "head" | "noscript" | "svg" | "template" | "iframe" | "select" if !closes => skip += 1,
                _ if skip > 0 => {}
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    has_h1 |= n == "h1";
                    w.block();
                    w.push(&format!("{} ", "#".repeat(n[1..].parse().unwrap_or(1))));
                }
                "p" | "div" | "section" | "article" | "header" | "footer" | "main" | "nav" | "aside" | "figure" | "figcaption" | "dl" | "dt" | "dd" | "form" | "address" | "br" | "details" | "summary" => w.block(),
                "hr" => {
                    w.block();
                    w.push("---");
                    w.block();
                }
                "ul" | "ol" => {
                    lists.push((n == "ol").then_some(0));
                    w.line();
                }
                "li" => {
                    w.line();
                    let depth = lists.len().max(1);
                    let mark = match lists.last_mut() {
                        Some(Some(k)) => {
                            *k += 1;
                            format!("{k}. ")
                        }
                        _ => "- ".into(),
                    };
                    w.push(&format!("{}{mark}", "  ".repeat(depth - 1)));
                }
                "strong" | "b" => w.push("**"),
                "em" | "i" => w.push("*"),
                "del" | "s" | "strike" => w.push("~~"),
                "code" | "kbd" | "tt" if !pre => w.push("`"),
                "pre" => {
                    w.block();
                    w.push("```\n");
                    pre = true;
                }
                "a" if !closes => {
                    links.push(attr(a, "href").filter(|h| !h.starts_with('#') && !h.starts_with("javascript:")));
                    w.push("[");
                }
                "img" => {
                    if let Some(alt) = attr(a, "alt").filter(|s| !s.trim().is_empty()) {
                        w.push(&format!("![{}](image)", alt.trim()));
                    }
                }
                "blockquote" => {
                    w.block();
                    w.quote += 1;
                }
                "table" => rows.clear(),
                "tr" => rows.push(Vec::new()),
                "td" | "th" => cell = Some(Md::default()),
                _ => {}
            },
            Tok::Close(n) => match n.as_str() {
                "title" => in_title = false,
                "script" | "style" | "head" | "noscript" | "svg" | "template" | "iframe" | "select" => skip = skip.saturating_sub(1),
                _ if skip > 0 => {}
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "section" | "article" | "header" | "footer" | "main" | "nav" | "aside" | "figure" | "figcaption" | "dl" | "dt" | "dd" | "form" | "address" | "details" | "summary" => {
                    w.block()
                }
                "ul" | "ol" => {
                    lists.pop();
                    if lists.is_empty() {
                        w.block();
                    } else {
                        w.line();
                    }
                }
                "strong" | "b" => w.push("**"),
                "em" | "i" => w.push("*"),
                "del" | "s" | "strike" => w.push("~~"),
                "code" | "kbd" | "tt" if !pre => w.push("`"),
                "pre" => {
                    w.line();
                    w.push("```");
                    w.block();
                    pre = false;
                }
                "a" => match links.pop().flatten() {
                    Some(h) => w.push(&format!("]({h})")),
                    None => w.push("]"),
                },
                "blockquote" => {
                    w.quote = w.quote.saturating_sub(1);
                    w.block();
                }
                "td" | "th" => {
                    if let (Some(c), Some(r)) = (cell.take(), rows.last_mut()) {
                        r.push(c.done().replace('\n', " "));
                    }
                }
                "table" => {
                    let r = std::mem::take(&mut rows);
                    md.table(&r);
                }
                _ => {}
            },
        }
    }
    let title = title.map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty());
    let mut out = md.done();
    // links without text (an icon) leave "[](…)"; drop those
    out = out.replace("[]", "");
    if let Some(t) = title.as_ref().filter(|_| !has_h1) {
        out = format!("# {t}\n\n{out}");
    }
    (out, title)
}

// ----- Word -----

/// A paragraph being read (Word, OpenDocument): its text and what it is.
#[derive(Default)]
struct Para {
    text: String,
    heading: usize,
    list: bool,
    bold: bool,
    italic: bool,
}

impl Para {
    /// Text of a run with its marks; marks change only where the run's do.
    fn run(&mut self, s: &str, bold: bool, italic: bool) {
        if s.is_empty() {
            return;
        }
        if (bold, italic) != (self.bold, self.italic) {
            self.close();
            let lead = s.len() - s.trim_start().len();
            self.text.push_str(&s[..lead]);
            if bold {
                self.text.push_str("**");
            }
            if italic {
                self.text.push('*');
            }
            self.bold = bold;
            self.italic = italic;
            self.text.push_str(&s[lead..]);
        } else {
            self.text.push_str(s);
        }
    }
    fn close(&mut self) {
        let trail = self.text.len() - self.text.trim_end().len();
        let spaces = self.text.split_off(self.text.len() - trail);
        if self.italic {
            self.text.push('*');
        }
        if self.bold {
            self.text.push_str("**");
        }
        self.text.push_str(&spaces);
        self.bold = false;
        self.italic = false;
    }
    /// The finished paragraph as a Markdown line ("" when empty).
    fn finish(mut self) -> String {
        self.close();
        let t = self.text.split_whitespace().collect::<Vec<_>>().join(" ").replace("****", "");
        if t.is_empty() || t == "**" || t == "*" {
            return String::new();
        }
        if self.heading > 0 {
            format!("{} {}", "#".repeat(self.heading.min(6)), t.trim_matches('*').trim())
        } else if self.list {
            format!("- {t}")
        } else {
            t
        }
    }
}

/// Paragraphs and tables written as they end.
#[derive(Default)]
struct Body {
    md: Md,
    last_list: bool,
    /// tables being read (nested ones kept apart): their rows
    tables: Vec<Vec<Vec<String>>>,
}

impl Body {
    fn para(&mut self, p: Para) {
        let list = p.list;
        let line = p.finish();
        if line.is_empty() {
            return;
        }
        if let Some(t) = self.tables.last_mut() {
            if let Some(cell) = t.last_mut().and_then(|r| r.last_mut()) {
                if !cell.is_empty() {
                    cell.push(' ');
                }
                cell.push_str(&line);
            }
            return;
        }
        if list && self.last_list {
            self.md.line();
        } else {
            self.md.block();
        }
        self.md.push(&line);
        self.last_list = list;
    }
    fn row(&mut self) {
        if let Some(t) = self.tables.last_mut() {
            t.push(Vec::new());
        }
    }
    fn cell(&mut self) {
        if let Some(r) = self.tables.last_mut().and_then(|t| t.last_mut()) {
            r.push(String::new());
        }
    }
    fn end_table(&mut self) {
        let Some(rows) = self.tables.pop() else { return };
        match self.tables.last_mut().and_then(|t| t.last_mut()).and_then(|r| r.last_mut()) {
            // nested: its cells as text in the outer cell
            Some(cell) => cell.push_str(&rows.iter().map(|r| r.join(" / ")).collect::<Vec<_>>().join("; ")),
            None => {
                self.md.table(&rows);
                self.last_list = false;
            }
        }
    }
}

fn docx(xml: &str) -> String {
    let mut body = Body::default();
    let mut p: Option<Para> = None;
    let (mut bold, mut italic, mut in_rpr, mut in_t) = (false, false, false, false);
    for t in tokens(xml) {
        if body.md.out.len() > OUT_MAX {
            break;
        }
        match t {
            Tok::Open(n, a, closes) => match n.as_str() {
                "w:p" if !closes => p = Some(Para::default()),
                "w:pstyle" => {
                    if let (Some(p), Some(v)) = (p.as_mut(), attr(a, "w:val")) {
                        let v = v.to_ascii_lowercase().replace(' ', "");
                        if v == "title" {
                            p.heading = 1;
                        } else if let Some(k) = v.strip_prefix("heading").and_then(|k| k.parse::<usize>().ok()) {
                            p.heading = k.max(1);
                        } else if v.starts_with("list") {
                            p.list = true;
                        }
                    }
                }
                "w:numpr" => {
                    if let Some(p) = p.as_mut() {
                        p.list = true;
                    }
                }
                "w:r" if !closes => (bold, italic) = (false, false),
                "w:rpr" if !closes => in_rpr = true,
                "w:b" if in_rpr => bold = !matches!(attr(a, "w:val").as_deref(), Some("0" | "false")),
                "w:i" if in_rpr => italic = !matches!(attr(a, "w:val").as_deref(), Some("0" | "false")),
                "w:t" if !closes => in_t = true,
                "w:tab" | "w:br" | "w:cr" => {
                    if let Some(p) = p.as_mut() {
                        p.run(" ", bold, italic);
                    }
                }
                "w:tbl" if !closes => body.tables.push(Vec::new()),
                "w:tr" if !closes => body.row(),
                "w:tc" if !closes => body.cell(),
                _ => {}
            },
            Tok::Close(n) => match n.as_str() {
                "w:p" => {
                    if let Some(done) = p.take() {
                        body.para(done);
                    }
                }
                "w:rpr" => in_rpr = false,
                "w:t" => in_t = false,
                "w:tbl" => body.end_table(),
                _ => {}
            },
            Tok::Text(s) if in_t => {
                if let Some(p) = p.as_mut() {
                    p.run(&decode(s), bold, italic);
                }
            }
            Tok::Text(_) => {}
        }
    }
    body.md.done()
}

// ----- OpenDocument -----

/// An OpenDocument's content.xml: text (.odt), sheets (.ods) or slides (.odp).
fn odf(xml: &str) -> String {
    let mut body = Body::default();
    // paragraphs nest (a note's text inside a paragraph): the innermost is written to
    let mut paras: Vec<Para> = Vec::new();
    let mut list = 0usize;
    let mut slide = 0usize;
    let mut sheet_rows = 0usize;
    let mut skip = 0usize;
    for t in tokens(xml) {
        if body.md.out.len() > OUT_MAX {
            break;
        }
        match t {
            Tok::Open(n, a, closes) => match n.as_str() {
                "office:annotation" | "text:note-citation" | "office:forms" if !closes => skip += 1,
                _ if skip > 0 => {}
                "text:p" | "text:h" if !closes => {
                    let heading = if n == "text:h" { attr(a, "text:outline-level").and_then(|l| l.parse().ok()).unwrap_or(1) } else { 0 };
                    paras.push(Para { heading, list: list > 0, ..Para::default() });
                }
                "text:list" if !closes => list += 1,
                "text:s" => {
                    let k = attr(a, "text:c").and_then(|c| c.parse().ok()).unwrap_or(1usize);
                    if let Some(p) = paras.last_mut() {
                        p.run(&" ".repeat(k.min(8)), false, false);
                    }
                }
                "text:tab" | "text:line-break" => {
                    if let Some(p) = paras.last_mut() {
                        p.run(" ", false, false);
                    }
                }
                "draw:page" if !closes => {
                    slide += 1;
                    body.md.block();
                    let name = attr(a, "draw:name").filter(|n| !n.to_ascii_lowercase().starts_with("page") && !n.to_ascii_lowercase().starts_with("slide"));
                    body.md.push(&format!("## Slide {slide}{}", name.map(|n| format!(": {n}")).unwrap_or_default()));
                    body.last_list = false;
                }
                "table:table" if !closes => {
                    if let Some(name) = attr(a, "table:name").filter(|_| body.tables.is_empty()) {
                        body.md.block();
                        body.md.push(&format!("## {name}"));
                    }
                    body.tables.push(Vec::new());
                    sheet_rows = 0;
                }
                "table:table-row" if !closes => {
                    sheet_rows += 1;
                    if sheet_rows <= ROWS_MAX {
                        body.row();
                    } else {
                        skip += 1;
                    }
                }
                "table:table-cell" | "table:covered-table-cell" => {
                    // repeated empty cells (to the sheet's edge) are left out
                    let repeat = attr(a, "table:number-columns-repeated").and_then(|r| r.parse().ok()).unwrap_or(1usize);
                    for _ in 0..repeat.min(64) {
                        body.cell();
                    }
                }
                _ => {}
            },
            Tok::Close(n) => match n.as_str() {
                "office:annotation" | "text:note-citation" | "office:forms" => skip = skip.saturating_sub(1),
                "table:table-row" if sheet_rows > ROWS_MAX => skip = skip.saturating_sub(1),
                _ if skip > 0 => {}
                "text:p" | "text:h" => {
                    if let Some(p) = paras.pop() {
                        match paras.last_mut() {
                            Some(outer) => {
                                let t = p.finish();
                                outer.run(&t, false, false);
                            }
                            None => body.para(p),
                        }
                    }
                }
                "text:list" => list = list.saturating_sub(1),
                "table:table" => {
                    // empty trailing rows and columns (a sheet's styled edge) go
                    if let Some(t) = body.tables.last_mut() {
                        trim_grid(t);
                    }
                    body.end_table();
                }
                _ => {}
            },
            Tok::Text(s) if skip == 0 => {
                if let Some(p) = paras.last_mut() {
                    p.run(&decode(s), false, false);
                }
            }
            Tok::Text(_) => {}
        }
    }
    body.md.done()
}

/// Empty rows at the end and empty columns at the right taken off.
fn trim_grid(rows: &mut Vec<Vec<String>>) {
    for r in rows.iter_mut() {
        while r.last().is_some_and(|c| c.trim().is_empty()) {
            r.pop();
        }
    }
    while rows.last().is_some_and(Vec::is_empty) {
        rows.pop();
    }
}

// ----- PowerPoint -----

fn pptx(path: &Path) -> Option<(String, Vec<(String, String)>)> {
    let mut z = zip_of(path)?;
    let mut slides: Vec<(usize, String)> = z
        .file_names()
        .filter_map(Result::ok)
        .map(|n| n.into_owned())
        .collect::<Vec<String>>()
        .into_iter()
        .filter_map(|n| n.strip_prefix("ppt/slides/slide").and_then(|r| r.strip_suffix(".xml")).and_then(|k| k.parse().ok()).map(|k| (k, n.to_string())))
        .collect();
    if slides.is_empty() {
        return None;
    }
    slides.sort();
    let mut md = Md::default();
    for (i, (_, name)) in slides.iter().enumerate() {
        if md.out.len() > OUT_MAX {
            break;
        }
        let Some(xml) = entry(&mut z, name) else { continue };
        md.block();
        md.push(&format!("## Slide {}", i + 1));
        let mut p: Option<Para> = None;
        let mut in_t = false;
        let mut first = true;
        for t in tokens(&xml) {
            match t {
                Tok::Open(n, _, closes) if n == "a:p" && !closes => p = Some(Para::default()),
                Tok::Open(n, _, closes) if n == "a:t" && !closes => in_t = true,
                Tok::Open(n, _, _) if n == "a:br" => {
                    if let Some(p) = p.as_mut() {
                        p.run(" ", false, false);
                    }
                }
                Tok::Close(n) if n == "a:t" => in_t = false,
                Tok::Close(n) if n == "a:p" => {
                    let line = p.take().map(Para::finish).unwrap_or_default();
                    if !line.is_empty() {
                        // the first text is the title, the rest points
                        if first {
                            md.block();
                            md.push(&format!("**{line}**"));
                            first = false;
                        } else {
                            md.line();
                            md.push(&format!("- {line}"));
                        }
                    }
                }
                Tok::Text(s) if in_t => {
                    if let Some(p) = p.as_mut() {
                        p.run(&decode(s), false, false);
                    }
                }
                _ => {}
            }
        }
    }
    Some((md.done(), vec![("Slides".into(), slides.len().to_string())]))
}

// ----- Excel -----

fn xlsx(path: &Path) -> Option<(String, Vec<(String, String)>)> {
    let mut z = zip_of(path)?;
    // the shared strings: cells point into them
    let mut strings = Vec::new();
    if let Some(xml) = entry(&mut z, "xl/sharedStrings.xml") {
        let (mut cur, mut in_si, mut in_t) = (String::new(), false, false);
        for t in tokens(&xml) {
            match t {
                Tok::Open(n, _, false) if n == "si" => (in_si, cur) = (true, String::new()),
                Tok::Close(n) if n == "si" => {
                    in_si = false;
                    strings.push(std::mem::take(&mut cur));
                }
                Tok::Open(n, _, false) if n == "t" => in_t = true,
                Tok::Close(n) if n == "t" => in_t = false,
                Tok::Text(s) if in_si && in_t => cur.push_str(&decode(s)),
                _ => {}
            }
        }
    }
    // the sheets' names, in order (the first is shown)
    let names: Vec<String> = entry(&mut z, "xl/workbook.xml")
        .map(|xml| tokens(&xml).into_iter().filter_map(|t| if let Tok::Open(n, a, _) = t { (n == "sheet").then(|| attr(a, "name")).flatten() } else { None }).collect())
        .unwrap_or_default();
    let xml = entry(&mut z, "xl/worksheets/sheet1.xml")?;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let (mut col, mut kind, mut val, mut in_v) = (0usize, String::new(), String::new(), false);
    let mut more = false;
    for t in tokens(&xml) {
        match t {
            Tok::Open(n, _, closes) if n == "row" && !closes => {
                if rows.len() >= ROWS_MAX {
                    more = true;
                    break;
                }
                rows.push(Vec::new());
            }
            Tok::Open(n, a, closes) if n == "c" => {
                col = attr(a, "r").map_or_else(|| rows.last().map_or(0, Vec::len), |r| column(&r));
                kind = attr(a, "t").unwrap_or_default();
                val.clear();
                if closes {
                    continue;
                }
            }
            Tok::Open(n, _, false) if n == "v" || n == "t" => in_v = true,
            Tok::Close(n) if n == "v" || n == "t" => in_v = false,
            Tok::Text(s) if in_v => val.push_str(&decode(s)),
            Tok::Close(n) if n == "c" => {
                let shown = if kind == "s" { val.trim().parse::<usize>().ok().and_then(|k| strings.get(k).cloned()).unwrap_or_default() } else if kind == "b" { (if val == "1" { "TRUE" } else { "FALSE" }).into() } else { val.clone() };
                if let Some(r) = rows.last_mut()
                    && col < 200
                {
                    if r.len() <= col {
                        r.resize(col + 1, String::new());
                    }
                    r[col] = shown;
                }
            }
            _ => {}
        }
    }
    trim_grid(&mut rows);
    let mut md = Md::default();
    if let Some(n) = names.first() {
        md.push(&format!("## {n}"));
    }
    md.table(&rows);
    if more {
        md.push(&format!("(the first {ROWS_MAX} rows)"));
    }
    let mut facts = vec![("Rows".to_string(), if more { format!("{ROWS_MAX}+") } else { rows.len().to_string() })];
    if names.len() > 1 {
        facts.push(("Sheets".into(), format!("{} (the first shown)", names.len())));
    }
    Some((md.done(), facts))
}

/// A cell reference's column: "C7" → 2.
fn column(r: &str) -> usize {
    r.chars().take_while(char::is_ascii_alphabetic).fold(0, |n, c| n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1)).saturating_sub(1)
}

// ----- EPUB -----

fn epub(path: &Path) -> Option<String> {
    let mut z = zip_of(path)?;
    let container = entry(&mut z, "META-INF/container.xml")?;
    let opf_path = tokens(&container).into_iter().find_map(|t| if let Tok::Open(n, a, _) = t { (n == "rootfile").then(|| attr(a, "full-path")).flatten() } else { None })?;
    let opf = entry(&mut z, &opf_path)?;
    let base = opf_path.rsplit_once('/').map_or(String::new(), |(d, _)| format!("{d}/"));
    let mut items = std::collections::HashMap::new();
    let mut spine = Vec::new();
    for t in tokens(&opf) {
        if let Tok::Open(n, a, _) = t {
            match n.as_str() {
                "item" => {
                    if let (Some(id), Some(href)) = (attr(a, "id"), attr(a, "href")) {
                        items.insert(id, href);
                    }
                }
                "itemref" => spine.extend(attr(a, "idref")),
                _ => {}
            }
        }
    }
    let mut out = String::new();
    for id in spine {
        if out.len() > OUT_MAX {
            break;
        }
        let Some(href) = items.get(&id) else { continue };
        let href = href.split('#').next().unwrap_or(href);
        let Some(page) = entry(&mut z, &format!("{base}{href}")) else { continue };
        let (md, _) = html(&page);
        if !md.trim().is_empty() {
            if !out.is_empty() {
                out.push_str("\n\n---\n\n");
            }
            out.push_str(&md);
        }
    }
    (!out.is_empty()).then_some(out)
}

// ----- RTF -----

/// RTF's text: paragraphs kept, formatting and embedded parts (fonts, pictures)
/// left out.
fn rtf(src: &str) -> String {
    #[derive(Clone, Copy)]
    struct Group {
        skip: bool,
        uc: usize,
    }
    let mut stack = vec![Group { skip: false, uc: 1 }];
    let mut out = String::new();
    let b = src.as_bytes();
    let mut i = 0;
    // characters still to skip after a \u (its stand-in for old readers)
    let mut skip_chars = 0usize;
    let push = |out: &mut String, skip: bool, skip_chars: &mut usize, c: char| {
        if *skip_chars > 0 {
            *skip_chars -= 1;
        } else if !skip {
            out.push(c);
        }
    };
    while i < b.len() {
        if out.len() > OUT_MAX {
            break;
        }
        let g = *stack.last().unwrap_or(&Group { skip: false, uc: 1 });
        match b[i] {
            b'{' => {
                stack.push(g);
                i += 1;
            }
            b'}' => {
                if stack.len() > 1 {
                    stack.pop();
                }
                i += 1;
            }
            b'\\' => {
                i += 1;
                let Some(&c) = b.get(i) else { break };
                if c.is_ascii_alphabetic() {
                    let start = i;
                    while i < b.len() && b[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = &src[start..i];
                    let pstart = i;
                    if i < b.len() && b[i] == b'-' {
                        i += 1;
                    }
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                    let param: Option<i32> = src[pstart..i].parse().ok();
                    if i < b.len() && b[i] == b' ' {
                        i += 1;
                    }
                    let top = stack.last_mut().expect("a group");
                    match word {
                        "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "header" | "footer" | "headerl" | "headerr" | "footerl" | "footerr" | "footnote" | "object" | "themedata" | "colorschememapping" | "latentstyles" | "datastore" | "xmlnstbl" | "listtable" | "listoverridetable" | "rsidtbl" | "generator" | "filetbl" | "revtbl" | "fldinst" | "bkmkstart" | "bkmkend" => top.skip = true,
                        "uc" => top.uc = param.unwrap_or(1).max(0) as usize,
                        "par" | "sect" | "page" => {
                            if !g.skip {
                                out.push_str("\n\n");
                            }
                        }
                        "line" | "row" => {
                            if !g.skip {
                                out.push('\n');
                            }
                        }
                        "tab" | "cell" => push(&mut out, g.skip, &mut skip_chars, ' '),
                        "emdash" => push(&mut out, g.skip, &mut skip_chars, '—'),
                        "endash" => push(&mut out, g.skip, &mut skip_chars, '–'),
                        "bullet" => push(&mut out, g.skip, &mut skip_chars, '•'),
                        "lquote" => push(&mut out, g.skip, &mut skip_chars, '‘'),
                        "rquote" => push(&mut out, g.skip, &mut skip_chars, '’'),
                        "ldblquote" => push(&mut out, g.skip, &mut skip_chars, '“'),
                        "rdblquote" => push(&mut out, g.skip, &mut skip_chars, '”'),
                        "u" => {
                            if let Some(n) = param {
                                let n = if n < 0 { n + 65536 } else { n } as u32;
                                if !g.skip {
                                    out.push(char::from_u32(n).unwrap_or('\u{FFFD}'));
                                }
                                skip_chars = g.uc;
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                i += 1;
                match c {
                    b'*' => stack.last_mut().expect("a group").skip = true,
                    b'\'' => {
                        let hex = src.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
                        i += 2;
                        if let Some(h) = hex {
                            push(&mut out, g.skip, &mut skip_chars, cp1252(h));
                        }
                    }
                    b'~' => push(&mut out, g.skip, &mut skip_chars, ' '),
                    b'_' => push(&mut out, g.skip, &mut skip_chars, '-'),
                    b'\\' | b'{' | b'}' => push(&mut out, g.skip, &mut skip_chars, c as char),
                    b'\n' | b'\r' if !g.skip => out.push_str("\n\n"),
                    _ => {}
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                // a UTF-8 character as it is (RTF is 7-bit, but be kind)
                let ch = src[i..].chars().next().unwrap_or(' ');
                i += ch.len_utf8();
                push(&mut out, g.skip, &mut skip_chars, ch);
            }
        }
    }
    let mut md = Md::default();
    for p in out.split("\n\n") {
        let t = p.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
        if !t.is_empty() {
            md.block();
            md.push(&t);
        }
    }
    md.done()
}

/// A byte of Windows-1252 (RTF's usual code page) as a character.
fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn html_reads_as_markdown() {
        let src = r#"<!DOCTYPE html><html><head><title>A page</title><style>p { color: red }</style>
            <script>if (a < b) { document.write("<p>no</p>") }</script></head>
            <body><h2>Intro</h2><p>Some <b>bold</b> and <em>soft</em> text,
            a <a href="https://example.com">link</a> &amp; &#233;t&eacute;.</p>
            <ul><li>one</li><li>two<ol><li>deep</li></ol></li></ul>
            <blockquote><p>quoted</p></blockquote>
            <table><tr><th>Name</th><th>Size</th></tr><tr><td>photo-001.jpg</td><td>2 MB</td></tr></table>
            <pre>fn main() {
    x < y
}</pre></body></html>"#;
        let (md, title) = html(src);
        assert_eq!(title.as_deref(), Some("A page"));
        assert!(md.starts_with("# A page\n\n## Intro"), "{md}");
        assert!(md.contains("Some **bold** and *soft* text, a [link](https://example.com) & été."), "{md}");
        assert!(md.contains("- one\n- two\n  1. deep"), "{md}");
        assert!(md.contains("> quoted"), "{md}");
        assert!(md.contains("| Name          | Size |\n| ------------- | ---- |\n| photo-001.jpg | 2 MB |"), "{md}");
        assert!(md.contains("```\nfn main() {\n    x < y\n}\n```"), "{md}");
        assert!(!md.contains("color") && !md.contains("no"), "no styles, no scripts: {md}");
    }

    fn zip_with(path: &Path, parts: &[(&str, &str)]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, body) in parts {
            z.start_file(*name, opts).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn text_starting_with_a_wide_character_is_not_cut_inside_it() {
        // it panicked on the "か" right after a tag (and took every preview after it)
        let t = tokens("<p>かな</p>漢字 and <b>x</b>え");
        let texts: Vec<&str> = t.iter().filter_map(|t| if let Tok::Text(s) = t { Some(*s) } else { None }).collect();
        assert_eq!(texts, ["かな", "漢字 and ", "x", "え"]);
    }

    #[test]
    fn word_documents_read_as_markdown() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("letter.docx");
        let xml = r#"<?xml version="1.0"?><w:document><w:body>
            <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Report</w:t></w:r></w:p>
            <w:p><w:r><w:t xml:space="preserve">Plain and </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r><w:r><w:t xml:space="preserve"> words.</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>first</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>second</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr>
            <w:tr><w:tc><w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>2</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            <w:p><w:r><w:delText>gone</w:delText><w:t>end &amp; out</w:t></w:r></w:p>
            </w:body></w:document>"#;
        zip_with(&f, &[("[Content_Types].xml", "<Types/>"), ("word/document.xml", xml)]);
        let doc = read(&f, 1 << 20).unwrap();
        assert_eq!(doc.markdown, "# Report\n\nPlain and **bold** words.\n\n- first\n- second\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\nend & out");
        assert!(doc.facts.contains(&("Words".into(), "13".into())), "{:?}", doc.facts);
    }

    #[test]
    fn open_documents_slides_and_sheets() {
        let d = tempfile::tempdir().unwrap();
        let odt = d.path().join("notes.odt");
        zip_with(&odt, &[("content.xml", r#"<office:document-content><office:body><office:text>
            <text:h text:outline-level="2">Plan</text:h><text:p>Two<text:s text:c="1"/>words<text:tab/>here</text:p>
            <text:list><text:list-item><text:p>item</text:p></text:list-item></text:list>
            </office:text></office:body></office:document-content>"#)]);
        assert_eq!(read(&odt, 1 << 20).unwrap().markdown, "## Plan\n\nTwo words here\n\n- item");
        let pptx = d.path().join("talk.pptx");
        let slide = |t: &str, p: &str| format!("<p:sld><a:p><a:r><a:t>{t}</a:t></a:r></a:p><a:p><a:r><a:t>{p}</a:t></a:r></a:p></p:sld>");
        zip_with(&pptx, &[("ppt/slides/slide10.xml", &slide("Last", "bye")), ("ppt/slides/slide2.xml", &slide("Second", "more")), ("ppt/slides/slide1.xml", &slide("Hello", "a point"))]);
        let doc = read(&pptx, 1 << 20).unwrap();
        assert_eq!(doc.markdown, "## Slide 1\n\n**Hello**\n- a point\n\n## Slide 2\n\n**Second**\n- more\n\n## Slide 3\n\n**Last**\n- bye");
        assert!(doc.facts.contains(&("Slides".into(), "3".into())));
        let xlsx = d.path().join("sheet.xlsx");
        zip_with(&xlsx, &[
            ("xl/workbook.xml", r#"<workbook><sheets><sheet name="Costs" sheetId="1"/><sheet name="Other" sheetId="2"/></sheets></workbook>"#),
            ("xl/sharedStrings.xml", "<sst><si><t>Item</t></si><si><t>Price</t></si><si><t>Tea</t></si></sst>"),
            ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row><row r="2"><c r="A2" t="s"><v>2</v></c><c r="C2"><v>3.5</v></c></row></sheetData></worksheet>"#),
        ]);
        let doc = read(&xlsx, 1 << 20).unwrap();
        assert_eq!(doc.markdown, "## Costs\n\n| Item | Price |     |\n| ---- | ----- | --- |\n| Tea  |       | 3.5 |");
        assert!(doc.facts.contains(&("Sheets".into(), "2 (the first shown)".into())), "{:?}", doc.facts);
    }

    #[test]
    fn epub_chapters_in_order() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("book.epub");
        zip_with(&f, &[
            ("mimetype", "application/epub+zip"),
            ("META-INF/container.xml", r#"<container><rootfiles><rootfile full-path="OEBPS/book.opf"/></rootfiles></container>"#),
            ("OEBPS/book.opf", r#"<package><manifest><item id="c2" href="two.xhtml"/><item id="c1" href="one.xhtml"/></manifest><spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#),
            ("OEBPS/one.xhtml", "<html><body><h1>One</h1><p>first</p></body></html>"),
            ("OEBPS/two.xhtml", "<html><body><h1>Two</h1><p>second</p></body></html>"),
        ]);
        assert_eq!(read(&f, 1 << 20).unwrap().markdown, "# One\n\nfirst\n\n---\n\n# Two\n\nsecond");
    }

    #[test]
    fn rtf_text_without_its_tables() {
        let src = r"{\rtf1\ansi\deff0{\fonttbl{\f0 Times;}}{\colortbl;\red0\green0\blue0;}{\*\generator Writer}
\pard Hello \b world\b0 , caf\'e9 \u8364?.\par
Second {\i para}\tab here.\par}";
        assert_eq!(rtf(src), "Hello world, café €.\n\nSecond para here.");
    }

    #[test]
    fn markup_details() {
        assert_eq!(decode("a &lt;b&gt; &#x41;&#66; &unknown; & c"), "a <b> AB &unknown; & c");
        assert_eq!(attr(r#"class="x" href='a b' data-href="no""#, "href").as_deref(), Some("a b"));
        assert_eq!(column("AB12"), 27);
        assert_eq!(tokens("a < b"), vec![Tok::Text("a "), Tok::Text("<"), Tok::Text(" b")]);
    }
}
