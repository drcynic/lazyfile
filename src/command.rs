//! The command line (`:`): lazyfile's named commands (the actions of `keymap::ACTIONS`,
//! some with arguments: `:sort size`, `:cd ~/Pictures`), and after `!` a shell command run
//! in the shown folder, its output shown in the preview area. Shell commands bypass the
//! journal: they can't be undone.
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::input::TextInput;

/// Lines of output kept (the oldest go).
const KEEP: usize = 20_000;
/// Lines of the command history kept between runs.
pub const HISTORY_KEPT: usize = 200;
/// Named commands remembered as used.
const USED: usize = 50;

/// How often a named command ran, and when last (seconds since 1970).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Use {
    pub name: String,
    pub count: u32,
    pub last: u64,
}

impl Use {
    /// How much it belongs in the recent list: its runs, worth less the longer ago the
    /// last one was (half after a day, a quarter after three).
    pub fn score(&self, now: u64) -> f64 {
        let days = now.saturating_sub(self.last) as f64 / 86_400.0;
        self.count as f64 / (1.0 + days)
    }
}

/// Now, in seconds since 1970.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The row: what's typed, the commands run before (newest last), the last run.
#[derive(Default)]
pub struct CmdLine {
    pub input: TextInput,
    pub history: Vec<String>,
    /// Browsing the history with ↑↓: the entry shown, and what was typed before.
    pub back: Option<usize>,
    pub draft: String,
    pub run: Option<Run>,
    /// Long output lines wrap (Alt+Z); else they run past the edge, marked with ›.
    pub wrap: bool,
    /// The chosen row in the list of matching commands.
    pub pick: usize,
    /// `↓` on an empty line: choosing from the list of all commands (the last used
    /// first) with [`Self::pick`].
    pub listing: bool,
    /// A help topic open in the command panel (its name), and how far it's scrolled.
    pub topic: Option<&'static str>,
    pub topic_scroll: usize,
    /// The first line of the command panel shown (kept, so it scrolls only as needed).
    pub list_scroll: usize,
    /// The named commands run, the last one last (no repeats).
    pub used: Vec<String>,
    /// How often and when each named command ran: the panel's recent list.
    pub runs: Vec<Use>,
    next_id: u64,
}

/// What a line typed after `:` asks for.
#[derive(Debug, PartialEq)]
pub enum Parsed {
    Empty,
    /// `!cmd`: a shell command.
    Shell(String),
    /// A named command and its arguments.
    Named(String, Vec<String>),
}

pub fn parse(text: &str) -> Parsed {
    let t = text.trim();
    if let Some(c) = t.strip_prefix('!') {
        return Parsed::Shell(c.trim().to_string());
    }
    let mut w = words(t);
    if w.is_empty() {
        return Parsed::Empty;
    }
    let name = w.remove(0);
    Parsed::Named(name, w)
}

/// Words as the shell splits them: spaces, '…' and "…" quotes, `\` escapes.
pub fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let mut quote: Option<char> = None;
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') | (None, '\\') => {
                if let Some(n) = it.next() {
                    cur.push(n);
                }
                has = true;
            }
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                has = true;
            }
            (None, c) if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                has = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Other names for commands: vim's and the shell's habits.
pub const ALIASES: &[(&str, &str)] = &[("q", "quit"), ("cd", "goto"), ("mkdir", "new_folder"), ("touch", "new_file"), ("indexdrive", "index_drive"), ("unpack", "extract")];

/// The action a command name means (an action's name or an alias).
pub fn find(name: &str) -> Option<&'static crate::keymap::Action> {
    let name = ALIASES.iter().find(|(a, _)| *a == name).map_or(name, |(_, n)| n);
    crate::keymap::ACTIONS.iter().find(|a| a.name == name)
}

/// The arguments a command takes, for the list (None: it takes none).
pub fn usage(name: &str) -> Option<&'static str> {
    Some(match name {
        "sort" => "name | date | size | type (none: the next)",
        "goto" => "<folder or file> (relative, ~; none: asks)",
        "filter" => "<text> (none: start typing)",
        "chmod" => "644 | 600 | +x | -x | g-w | a+rX (-R: everything inside)",
        _ => return None,
    })
}

/// The notes (help rows that are no command) matching what's typed: the key itself, or
/// (from three letters) a word of what it says.
pub fn matching_notes(typed: &str) -> Vec<&'static crate::keymap::Note> {
    let t = typed.to_lowercase();
    crate::keymap::NOTES.iter().filter(|n| n.key == typed || (t.chars().count() > 2 && n.what.to_lowercase().contains(&t))).collect()
}

/// The command name being typed: the first word, while nothing follows it.
pub fn naming(text: &str) -> Option<&str> {
    let t = text.trim_start();
    (!t.is_empty() && !t.starts_with('!') && !t.contains(char::is_whitespace)).then_some(t)
}

/// The commands matching what's typed, best first, by the shared scorer ([`crate::rank`]):
/// the name or an alias, then (from three letters) what it does, at half weight.
#[cfg(test)]
pub fn matches(typed: &str) -> Vec<&'static crate::keymap::Action> {
    matches_used(typed, &[])
}

/// As [`matches`]; matching alike (`c`: every command starting with it), the ones used
/// come first, in the order of `recent` (the last one run first: [`CmdLine::recent`]).
pub fn matches_used(typed: &str, recent: &[String]) -> Vec<&'static crate::keymap::Action> {
    let t = typed.to_lowercase();
    let mut v: Vec<(f64, usize, &'static crate::keymap::Action)> = crate::keymap::ACTIONS
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let by_alias = ALIASES.iter().filter(|(_, n)| *n == a.name).filter_map(|(al, _)| crate::rank::text(al, &t)).fold(None, |m: Option<f64>, s| Some(m.map_or(s, |m| m.max(s))));
            let by_what = (t.chars().count() > 2 && a.what.to_lowercase().contains(&t)).then_some(crate::rank::LETTERS * 0.5);
            [crate::rank::text(a.name, &t), by_alias, by_what].into_iter().flatten().reduce(f64::max).map(|s| (s, i, a))
        })
        .collect();
    let used = |a: &crate::keymap::Action| recent.iter().position(|n| n == a.name).unwrap_or(usize::MAX);
    v.sort_by(|a, b| b.0.total_cmp(&a.0).then(used(a.2).cmp(&used(b.2))).then(a.1.cmp(&b.1)));
    v.into_iter().map(|(_, _, a)| a).collect()
}

pub struct Run {
    pub id: u64,
    pub command: String,
    pub dir: PathBuf,
    pub lines: Vec<String>,
    pub status: Status,
    pub started: Instant,
    pub ended: Option<Instant>,
    /// Lines scrolled up from the end (0: follows the output).
    pub scroll: usize,
    child: Arc<Mutex<Option<Child>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Running,
    Exited(i32),
    /// Ended by a signal (also: stopped with Ctrl+C).
    Stopped,
    Failed(String),
}

pub enum Event {
    Line(String),
    Done(Status),
}

/// The shell commands go to: `$SHELL -c`, else `sh -c`; on Windows `cmd /C`.
pub fn shell() -> (String, &'static str) {
    if cfg!(windows) {
        ("cmd".into(), "/C")
    } else {
        (std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "sh".into()), "-c")
    }
}

/// A command's words, split at spaces, with "…" keeping spaces in one word (the editor
/// command on Windows, run without a shell).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn split_words(s: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
}

impl CmdLine {
    pub fn running(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.status == Status::Running)
    }

    /// A named command ran: it moves to the end of [`Self::used`] and counts once more in
    /// [`Self::runs`].
    pub fn used(&mut self, name: &str) {
        self.ran(name, now_secs());
        self.used.retain(|n| n != name);
        self.used.push(name.to_string());
        let extra = self.used.len().saturating_sub(USED);
        self.used.drain(..extra);
    }

    /// A named command ran at `when` (seconds since 1970): counted. The least used go
    /// beyond [`USED`].
    pub fn ran(&mut self, name: &str, when: u64) {
        match self.runs.iter_mut().find(|u| u.name == name) {
            Some(u) => {
                u.count = u.count.saturating_add(1);
                u.last = u.last.max(when);
            }
            None => self.runs.push(Use { name: name.to_string(), count: 1, last: when }),
        }
        if self.runs.len() > USED {
            self.runs.sort_by(|a, b| b.score(when).total_cmp(&a.score(when)));
            self.runs.truncate(USED);
        }
    }

    /// The commands for the recent list, `n` at most: the last one run first (`:` `↓`
    /// `Enter` runs it again), then by how often and how recently ([`Use::score`]).
    pub fn recent(&self, n: usize, now: u64) -> Vec<String> {
        // (the order run decides within the same second)
        let last = self.used.last().and_then(|n| self.runs.iter().find(|u| &u.name == n)).or_else(|| self.runs.iter().max_by_key(|u| u.last));
        let mut rest: Vec<&Use> = self.runs.iter().filter(|u| Some(*u) != last).collect();
        rest.sort_by(|a, b| b.score(now).total_cmp(&a.score(now)).then(b.last.cmp(&a.last)));
        last.into_iter().chain(rest).take(n).map(|u| u.name.clone()).collect()
    }

    /// Remember `command` (no repeats in a row) and leave the history.
    pub fn remember(&mut self, command: &str) {
        if self.history.last().map(String::as_str) != Some(command) {
            self.history.push(command.to_string());
        }
        self.back = None;
    }

    /// ↑ (older) or ↓ (newer) through the history; past the newest: what was typed.
    pub fn browse(&mut self, older: bool) {
        let n = self.history.len();
        let next = match (self.back, older) {
            (None, true) if n > 0 => Some(n - 1),
            (None, _) => return,
            (Some(i), true) => Some(i.saturating_sub(1)),
            (Some(i), false) if i + 1 < n => Some(i + 1),
            (Some(_), false) => None,
        };
        if self.back.is_none() {
            self.draft = self.input.text();
        }
        self.back = next;
        let text = next.map_or_else(|| self.draft.clone(), |i| self.history[i].clone());
        self.input.set(&text);
    }

    /// Text made by lazyfile itself (`:find_duplicates`), shown as a finished command's
    /// output.
    pub fn show_text(&mut self, title: &str, dir: &Path, lines: Vec<String>) {
        self.next_id += 1;
        let now = Instant::now();
        self.run = Some(Run { id: self.next_id, command: title.to_string(), dir: dir.to_path_buf(), lines, status: Status::Exited(0), started: now, ended: Some(now), scroll: 0, child: Arc::new(Mutex::new(None)) });
    }

    /// Run `command` in `dir` in the background; `send` gets its output and its end.
    pub fn start(&mut self, command: &str, dir: &Path, send: impl Fn(u64, Event) + Send + Sync + 'static) {
        self.next_id += 1;
        let id = self.next_id;
        let child = Arc::new(Mutex::new(None));
        self.run = Some(Run {
            id,
            command: command.to_string(),
            dir: dir.to_path_buf(),
            lines: Vec::new(),
            status: Status::Running,
            started: Instant::now(),
            ended: None,
            scroll: 0,
            child: child.clone(),
        });
        let (sh, flag) = shell();
        let mut cmd = Command::new(sh);
        cmd.arg(flag).arg(command).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // its own process group: stopping it stops what it started, too
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let send = Arc::new(send);
        let mut c = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return send(id, Event::Done(Status::Failed(e.to_string()))),
        };
        let readers: Vec<_> = [c.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>), c.stderr.take().map(|e| Box::new(e) as Box<dyn Read + Send>)]
            .into_iter()
            .flatten()
            .map(|r| {
                let send = send.clone();
                std::thread::spawn(move || {
                    let mut r = BufReader::new(r);
                    let mut buf = Vec::new();
                    while r.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
                        send(id, Event::Line(clean(&String::from_utf8_lossy(&buf))));
                        buf.clear();
                    }
                })
            })
            .collect();
        *child.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
        std::thread::spawn(move || {
            for r in readers {
                let _ = r.join();
            }
            let status = child.lock().unwrap_or_else(|e| e.into_inner()).take().map(|mut c| c.wait());
            send(id, Event::Done(match status {
                Some(Ok(s)) => s.code().map_or(Status::Stopped, Status::Exited),
                Some(Err(e)) => Status::Failed(e.to_string()),
                None => Status::Stopped,
            }));
        });
    }

    /// Stop the running command (and what it started).
    pub fn stop(&mut self) {
        let Some(run) = &self.run else { return };
        if let Some(c) = run.child.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            #[cfg(unix)]
            // SAFETY: kill() with the process group lazyfile created for this command
            unsafe {
                libc::kill(-(c.id() as i32), libc::SIGTERM);
            }
            #[cfg(not(unix))]
            let _ = c.kill();
        }
    }

    /// Output or the end of run `id` (older runs are ignored).
    pub fn on_event(&mut self, id: u64, e: Event) -> bool {
        let Some(run) = self.run.as_mut().filter(|r| r.id == id) else { return false };
        match e {
            Event::Line(l) => {
                run.lines.push(l);
                if run.lines.len() > KEEP {
                    run.lines.drain(..run.lines.len() - KEEP);
                }
                if run.scroll > 0 {
                    run.scroll += 1;
                }
            }
            Event::Done(s) => {
                run.status = s;
                run.ended = Some(Instant::now());
            }
        }
        true
    }
}

/// One line of output as text to show: without colors and other escape codes, what a
/// carriage return overwrote, and tabs expanded.
pub fn clean(s: &str) -> String {
    let s = s.trim_end_matches(['\n', '\r']);
    let s = s.rsplit('\r').next().unwrap_or(s);
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x1b' => match it.next() {
                // CSI: up to a final byte in @..~
                Some('[') => {
                    for c in it.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ESC \
                Some(']') => {
                    while let Some(c) = it.next() {
                        if c == '\x07' || (c == '\x1b' && it.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\t' => {
                let w = unicode_width::UnicodeWidthStr::width(out.as_str());
                out.push_str(&" ".repeat(8 - w % 8));
            }
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recent_list_weighs_how_often_and_how_recently() {
        let day = 86_400;
        let now = 100 * day;
        let mut c = CmdLine::default();
        // sort: often, a week ago; hidden: twice, yesterday; zip: once, two weeks ago;
        // compare: once, just now
        for _ in 0..20 {
            c.ran("sort", now - 7 * day);
        }
        c.ran("hidden", now - day);
        c.ran("hidden", now - day);
        c.ran("zip", now - 14 * day);
        c.ran("compare", now - 60);
        // the last one first (to run it again), then by weight: twenty a week ago beat
        // two yesterday, which beat one two weeks ago
        assert_eq!(c.recent(5, now), ["compare", "sort", "hidden", "zip"]);
        assert_eq!(c.recent(2, now), ["compare", "sort"]);
        // typed: among the commands that match alike, the used ones first
        let first = |typed: &str| matches_used(typed, &c.recent(usize::MAX, now))[0].name;
        assert_eq!(first("c"), "compare", "the last one run");
        assert_eq!(first("s"), "sort");
        assert_eq!(first("zip"), "zip", "a better match still wins");
        assert_ne!(matches("c")[0].name, "compare", "(unused: the table's order)");
        // a month on, yesterday's pair is as old as the rest: the count decides
        assert_eq!(c.recent(5, now + 30 * day)[1], "sort");
        // counted at most USED commands: the lightest go
        for i in 0..USED {
            c.ran(&format!("x{i}"), now);
        }
        assert_eq!(c.runs.len(), USED);
        assert!(c.runs.iter().any(|u| u.name == "sort"), "the heavy one stays");
        assert!(!c.runs.iter().any(|u| u.name == "zip"), "the light old one goes");
    }

    #[test]
    fn words_split_with_quotes() {
        assert_eq!(split_words(r#""C:\Program Files\Notepad++\notepad++.exe" -multiInst"#), [r"C:\Program Files\Notepad++\notepad++.exe", "-multiInst"]);
        assert_eq!(split_words("  code  --wait "), ["code", "--wait"]);
        assert_eq!(split_words(r#"a "" b"#), ["a", "", "b"]);
    }

    #[test]
    fn lines_are_parsed_into_commands_and_shell_commands() {
        assert_eq!(parse("  "), Parsed::Empty);
        assert_eq!(parse("!du -sh *"), Parsed::Shell("du -sh *".into()));
        assert_eq!(parse("sort size"), Parsed::Named("sort".into(), vec!["size".into()]));
        assert_eq!(parse(r#"cd "My Pictures/2026" a\ b ''"#), Parsed::Named("cd".into(), vec!["My Pictures/2026".into(), "a b".into(), "".into()]));
        assert_eq!(naming("so"), Some("so"));
        assert_eq!(naming("sort "), None);
        assert_eq!(naming("!ls"), None);
    }

    #[test]
    fn matching_commands_best_first() {
        let names = |t: &str| matches(t).iter().map(|a| a.name).collect::<Vec<_>>();
        assert_eq!(names("sort")[0], "sort");
        assert_eq!(names("q")[0], "quit", "alias q");
        assert_eq!(names("cd")[0], "goto", "alias cd");
        assert!(names("nf").contains(&"new_folder"), "letters in order");
        assert_eq!(names("ren")[0], "rename");
        assert!(names("clipboard").starts_with(&["clipboard_copy", "clipboard_paste"]));
        assert!(names("trash").contains(&"trash"));
        assert!(names("zzzz").is_empty());
        assert_eq!(find("q").map(|a| a.name), Some("quit"));
        assert!(find("nope").is_none());
    }
    #[cfg(unix)]
    use std::sync::mpsc;

    #[test]
    fn output_is_cleaned() {
        assert_eq!(clean("\x1b[1;31merror\x1b[0m: no\n"), "error: no");
        assert_eq!(clean("10%\r50%\r100%\n"), "100%");
        assert_eq!(clean("a\tb"), "a       b");
        assert_eq!(clean("\x1b]0;title\x07text"), "text");
    }

    #[test]
    fn history_goes_back_and_returns_to_the_draft() {
        let mut c = CmdLine::default();
        c.remember("ls");
        c.remember("du -sh");
        c.remember("du -sh");
        assert_eq!(c.history, ["ls", "du -sh"], "no repeats in a row");
        c.input.set("gi");
        c.browse(true);
        assert_eq!(c.input.text(), "du -sh");
        c.browse(true);
        c.browse(true);
        assert_eq!(c.input.text(), "ls", "stops at the oldest");
        c.browse(false);
        c.browse(false);
        assert_eq!(c.input.text(), "gi", "back to what was typed");
    }

    #[cfg(unix)]
    fn finish(c: &mut CmdLine, rx: &mpsc::Receiver<(u64, Event)>) -> Status {
        while let Ok((id, e)) = rx.recv_timeout(std::time::Duration::from_secs(10)) {
            c.on_event(id, e);
            if !c.running() {
                break;
            }
        }
        c.run.as_ref().unwrap().status.clone()
    }

    #[cfg(unix)]
    #[test]
    fn runs_in_the_folder_and_reports_the_exit_code() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "").unwrap();
        let mut c = CmdLine::default();
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        c.start("ls; echo oops >&2; exit 3", d.path(), move |id, e| {
            let _ = tx.lock().unwrap().send((id, e));
        });
        assert_eq!(finish(&mut c, &rx), Status::Exited(3));
        let mut lines = c.run.as_ref().unwrap().lines.clone();
        lines.sort();
        assert_eq!(lines, ["a.txt", "oops"], "stdout and stderr, run in the folder");
    }

    #[cfg(unix)]
    #[test]
    fn a_running_command_can_be_stopped() {
        let d = tempfile::tempdir().unwrap();
        let mut c = CmdLine::default();
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        c.start("sleep 30; echo late", d.path(), move |id, e| {
            let _ = tx.lock().unwrap().send((id, e));
        });
        std::thread::sleep(std::time::Duration::from_millis(200));
        c.stop();
        let t = Instant::now();
        assert_eq!(finish(&mut c, &rx), Status::Stopped);
        assert!(t.elapsed().as_secs() < 5 && c.run.as_ref().unwrap().lines.is_empty());
    }
}
