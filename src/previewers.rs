//! Previewers: outside programs named in the config that turn a file into a picture
//! or text for the preview (camera RAW through exiftool, 3D models through f3d, …). They
//! come before the built-in previews; one that fails leaves the file to those.
//! Plan: agentic/plans/previewers.md.
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;

/// One `[[previewers]]` entry of the config.
#[derive(Debug, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Previewer {
    /// Shown in the facts ("via DICOM"); the program's name when empty.
    #[serde(default)]
    pub name: String,
    /// Which files: names (`*.dcm`, case ignored) or bytes at an offset
    /// (`magic:DICM@128`, `magic:hex:89504e47@0`).
    #[serde(rename = "match")]
    pub matches: Vec<String>,
    /// The program and its arguments, without a shell: `{path}`, `{out}`, `{width}`,
    /// `{height}`, `{page}` are filled in.
    pub command: Vec<String>,
    /// What it gives.
    #[serde(default)]
    pub output: Output,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Output {
    /// A picture written at `{out}` (the program may add an extension).
    #[default]
    Image,
    /// A picture's bytes on stdout.
    ImageStdout,
    /// Text on stdout (colors and other escape codes removed).
    Text,
}

const PLACEHOLDERS: [&str; 5] = ["{path}", "{out}", "{width}", "{height}", "{page}"];

impl Previewer {
    pub fn label(&self) -> String {
        if self.name.is_empty() { self.command.first().cloned().unwrap_or_default() } else { self.name.clone() }
    }

    /// Whether this previewer is for `path`, whose first bytes are `head`.
    pub fn matches(&self, path: &Path, head: &[u8]) -> bool {
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        self.matches.iter().any(|m| match m.strip_prefix("magic:") {
            Some(magic) => magic_at(magic).is_some_and(|(bytes, at)| head.get(at..at + bytes.len()) == Some(&bytes[..])),
            None => crate::index::glob(&m.to_lowercase(), &name),
        })
    }
}

/// `DICM@128` → (b"DICM", 128); `hex:89504e47@0` → the bytes; no `@`: at 0.
fn magic_at(m: &str) -> Option<(Vec<u8>, usize)> {
    let (bytes, at) = match m.rsplit_once('@') {
        Some((b, at)) => (b, at.parse().ok()?),
        None => (m, 0),
    };
    let bytes = match bytes.strip_prefix("hex:") {
        Some(hex) if hex.len().is_multiple_of(2) => (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok()).collect::<Option<Vec<u8>>>()?,
        Some(_) => return None,
        None => bytes.as_bytes().to_vec(),
    };
    (!bytes.is_empty()).then_some((bytes, at))
}

/// What's wrong with the configured previewers, for a warning at start.
pub fn problems(list: &[Previewer]) -> Vec<String> {
    let mut out = Vec::new();
    for p in list {
        let who = format!("previewer {:?}", p.label());
        if p.command.first().is_none_or(|c| c.is_empty()) {
            out.push(format!("{who}: no command"));
        }
        if p.matches.is_empty() {
            out.push(format!("{who}: matches nothing (match = [\"*.ext\"])"));
        }
        for m in &p.matches {
            if let Some(magic) = m.strip_prefix("magic:")
                && magic_at(magic).is_none()
            {
                out.push(format!("{who}: can't read {m:?} (magic:TEXT@OFFSET or magic:hex:BYTES@OFFSET)"));
            }
        }
        for a in &p.command {
            let mut rest = a.as_str();
            while let Some(i) = rest.find('{') {
                let tail = &rest[i..];
                match tail.find('}') {
                    Some(j) if PLACEHOLDERS.contains(&&tail[..=j]) => rest = &tail[j + 1..],
                    Some(j) => {
                        out.push(format!("{who}: unknown placeholder {}", &tail[..=j]));
                        rest = &tail[j + 1..];
                    }
                    None => break,
                }
            }
        }
        if p.output == Output::Image && !p.command.iter().any(|a| a.contains("{out}")) {
            out.push(format!("{who}: output = \"image\" needs {{out}} in the command (or output = \"image-stdout\")"));
        }
    }
    out
}

/// What a previewer gave.
pub enum Shown {
    Image(image::DynamicImage),
    Text(Vec<String>),
}

/// Lines of text kept at most.
const TEXT_LINES_MAX: usize = 5000;

/// Outputs kept in the private folder (the oldest go).
const KEPT: usize = 300;

/// Run `p` on `path`, or take what it gave last time for this version of the file.
pub fn run(p: &Previewer, path: &Path, size: (u32, u32), page: u32) -> Result<Shown, String> {
    let dir = crate::private::dir("previewers")?;
    let m = std::fs::metadata(path).map_err(|e| e.to_string())?;
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&p.command, p.output as u8, path, m.len(), m.modified().ok(), page, size).hash(&mut h);
    let stem = format!("{:016x}", h.finish());
    let out = dir.join(&stem);
    let text_file = dir.join(format!("{stem}.txt"));
    // done before for this file as it is
    if p.output == Output::Text && text_file.is_file() {
        return Ok(Shown::Text(text_lines(&std::fs::read(&text_file).unwrap_or_default())));
    }
    if p.output != Output::Text
        && let Some(f) = written(&dir, &stem)
        && let Ok(img) = crate::preview::decode_upright(&f)
    {
        return Ok(Shown::Image(img));
    }
    let fill = |a: &str| {
        a.replace("{path}", &path.to_string_lossy())
            .replace("{out}", &out.to_string_lossy())
            .replace("{width}", &size.0.to_string())
            .replace("{height}", &size.1.to_string())
            .replace("{page}", &page.to_string())
    };
    let (prog, args) = p.command.split_first().ok_or("no command")?;
    let res = crate::preview::limited(Command::new(fill(prog)).args(args.iter().map(|a| fill(a))));
    let o = match res {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(format!("{prog} isn't installed")),
        Err(e) => return Err(format!("{prog}: {e}")),
    };
    if !o.status.success() {
        let why = String::from_utf8_lossy(&o.stderr).lines().rev().find(|l| !l.trim().is_empty()).map(crate::command::clean).unwrap_or_else(|| format!("ended with {}", o.status));
        return Err(why);
    }
    prune(&dir);
    match p.output {
        Output::Text => {
            let _ = std::fs::write(&text_file, &o.stdout);
            Ok(Shown::Text(text_lines(&o.stdout)))
        }
        Output::ImageStdout => {
            let f = dir.join(format!("{stem}.img"));
            std::fs::write(&f, &o.stdout).map_err(|e| e.to_string())?;
            crate::preview::decode_upright(&f).map(Shown::Image)
        }
        Output::Image => {
            let f = written(&dir, &stem).ok_or("it wrote no picture")?;
            crate::preview::decode_upright(&f).map(Shown::Image)
        }
    }
}

/// The picture a previewer wrote for `stem`: `stem` itself or `stem.<ext>`.
fn written(dir: &Path, stem: &str) -> Option<PathBuf> {
    let exact = dir.join(stem);
    if exact.is_file() {
        return Some(exact);
    }
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|f| {
        let n = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        n.strip_prefix(stem).is_some_and(|rest| rest.starts_with('.') && rest != ".txt")
    })
}

fn text_lines(out: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(out).lines().take(TEXT_LINES_MAX).map(crate::command::clean).collect()
}

/// At most [`KEPT`] outputs: the oldest go.
fn prune(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if files.len() <= KEPT {
        return;
    }
    files.sort();
    for (_, f) in &files[..files.len() - KEPT] {
        let _ = std::fs::remove_file(f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pv(matches: &[&str], command: &[&str], output: Output) -> Previewer {
        Previewer { name: "test".into(), matches: matches.iter().map(|s| s.to_string()).collect(), command: command.iter().map(|s| s.to_string()).collect(), output }
    }

    #[test]
    fn matched_by_name_or_bytes() {
        let p = pv(&["*.dcm", "magic:DICM@128"], &["x", "{path}", "{out}"], Output::Image);
        assert!(p.matches(Path::new("/a/SCAN.DCM"), b""));
        let mut head = vec![0u8; 132];
        head[128..].copy_from_slice(b"DICM");
        assert!(p.matches(Path::new("/a/IM0001"), &head));
        assert!(!p.matches(Path::new("/a/IM0001"), &head[..130]));
        assert!(pv(&["magic:hex:89504e47"], &["x"], Output::Text).matches(Path::new("f"), b"\x89PNG"));
    }

    #[test]
    fn config_mistakes_are_told() {
        let bad = [pv(&[], &[], Output::Image), pv(&["magic:hex:zz"], &["x", "{file}"], Output::Image)];
        let p = problems(&bad);
        assert!(p.iter().any(|m| m.contains("no command")), "{p:?}");
        assert!(p.iter().any(|m| m.contains("matches nothing")));
        assert!(p.iter().any(|m| m.contains("magic:hex:zz")));
        assert!(p.iter().any(|m| m.contains("{file}")));
        assert!(p.iter().any(|m| m.contains("needs {out}")));
        assert!(problems(&[pv(&["*.x"], &["conv", "{path}", "{out}.png"], Output::Image)]).is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn text_and_pictures_from_programs() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("notes.thing");
        std::fs::write(&f, "hello").unwrap();
        // text: the program's output, escape codes removed; a second time from the cache
        let t = pv(&["*.thing"], &["sh", "-c", "printf '\\033[1mbold\\033[0m %s\\n' \"$(cat \"$1\")\"", "sh", "{path}"], Output::Text);
        let Ok(Shown::Text(lines)) = run(&t, &f, (100, 100), 0) else { panic!("text") };
        assert_eq!(lines, ["bold hello"]);
        // a picture written at {out}.png (copied from a PNG made here)
        let png = d.path().join("dot.png");
        image::RgbImage::new(3, 2).save(&png).unwrap();
        let i = pv(&["*.thing"], &["cp", png.to_str().unwrap(), "{out}.png"], Output::Image);
        let Ok(Shown::Image(img)) = run(&i, &f, (100, 100), 0) else { panic!("picture") };
        assert_eq!((img.width(), img.height()), (3, 2));
        // a picture on stdout
        let s = pv(&["*.thing"], &["cat", png.to_str().unwrap()], Output::ImageStdout);
        assert!(matches!(run(&s, &f, (100, 100), 0), Ok(Shown::Image(_))));
        // failing: its last error line; missing: said so
        let e = pv(&["*.thing"], &["sh", "-c", "echo 'cannot read it' >&2; exit 3"], Output::Text);
        assert_eq!(run(&e, &f, (100, 100), 0).err().as_deref(), Some("cannot read it"));
        let m = pv(&["*.thing"], &["no-such-previewer-here", "{path}"], Output::Text);
        assert!(run(&m, &f, (100, 100), 0).is_err_and(|e| e.contains("isn't installed")));
    }
}
