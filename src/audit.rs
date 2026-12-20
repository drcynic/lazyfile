//! The journal made readable (`:journal`): what lazyfile did to files, operation by
//! operation, every path, how it ended. The journal (`ops::Journal`) is one JSON line per
//! event: `start`, then for each step `step` (planned, written before it runs) and `ok`
//! (done), then `done` or `failed`.
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The most of the journal read (its end): older operations aren't shown.
const TAIL: u64 = 4 * 1024 * 1024;
/// Steps shown for one operation; the rest are counted.
const STEPS: usize = 12;

/// One operation as the journal has it.
#[derive(Default)]
struct Op {
    time: i64,
    label: String,
    /// Done steps, as written.
    done: Vec<Value>,
    /// A step planned but never done (it failed, or lazyfile stopped).
    stuck: Option<Value>,
    /// `None`: still running when the journal ends (or lazyfile was stopped).
    ended: Option<Result<(), String>>,
}

/// The newest `max` operations of the journal at `path`, oldest first, as lines.
pub fn lines(path: &Path, max: usize) -> Vec<String> {
    let text = tail(path);
    let mut ops: Vec<Op> = Vec::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let event = v["event"].as_str().unwrap_or_default();
        let label = v["op"].as_str().unwrap_or_default().to_string();
        let detail = v["detail"].clone();
        match event {
            "start" => ops.push(Op { time: v["t"].as_i64().unwrap_or(0), label, ..Op::default() }),
            "step" => {
                if let Some(op) = ops.last_mut() {
                    op.stuck = Some(detail);
                }
            }
            "ok" => {
                if let Some(op) = ops.last_mut() {
                    op.stuck = None;
                    op.done.push(detail);
                }
            }
            "done" | "failed" => {
                if let Some(op) = ops.last_mut() {
                    op.ended = Some(match detail["error"].as_str() {
                        Some(e) => Err(e.to_string()),
                        None => Ok(()),
                    });
                }
            }
            _ => {}
        }
    }
    let skip = ops.len().saturating_sub(max);
    let mut out = Vec::new();
    for op in &ops[skip..] {
        let when = chrono::DateTime::from_timestamp(op.time, 0).map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default();
        let how = match &op.ended {
            Some(Ok(())) => String::new(),
            Some(Err(e)) => format!("  failed: {e}"),
            None => "  (not finished)".to_string(),
        };
        out.push(format!("{when}  {}{how}", op.label));
        for s in op.done.iter().take(STEPS) {
            out.push(format!("    {}", done_line(s)));
        }
        if op.done.len() > STEPS {
            out.push(format!("    … and {} more", op.done.len() - STEPS));
        }
        if let Some(s) = &op.stuck {
            out.push(format!("    not done: {}", planned_line(s)));
        }
    }
    if out.is_empty() {
        out.push("Nothing done yet.".to_string());
    }
    out
}

/// The end of the file, from a line start.
fn tail(path: &Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let from = len.saturating_sub(TAIL);
    if f.seek(SeekFrom::Start(from)).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    let _ = f.read_to_end(&mut bytes);
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // (started in the middle of a line: from the next one)
    match (from > 0, text.find('\n')) {
        (true, Some(i)) => text[i + 1..].to_string(),
        _ => text,
    }
}

fn path(v: &Value) -> String {
    v.as_str().map(|s| crate::ui::tilde(&PathBuf::from(s))).unwrap_or_default()
}

/// `a → b`, or `a → name` when only the name changed.
fn from_to(from: &Value, to: &Value) -> String {
    let (f, t) = (PathBuf::from(from.as_str().unwrap_or_default()), PathBuf::from(to.as_str().unwrap_or_default()));
    if f.parent() == t.parent() {
        format!("{} → {}", path(from), t.file_name().unwrap_or_default().to_string_lossy())
    } else {
        format!("{} → {}", path(from), path(to))
    }
}

/// A step done (`ops::Step`, as serde writes it: `{"Moved": {"from": …, "to": …}}`).
fn done_line(v: &Value) -> String {
    let Some((kind, f)) = v.as_object().and_then(|o| o.iter().next()) else { return v.to_string() };
    match kind.as_str() {
        "Moved" => {
            let same = PathBuf::from(f["from"].as_str().unwrap_or_default()).parent() == PathBuf::from(f["to"].as_str().unwrap_or_default()).parent();
            format!("{}  {}", if same { "renamed " } else { "moved   " }, from_to(&f["from"], &f["to"]))
        }
        "Copied" => format!("copied    {}", from_to(&f["from"], &f["to"])),
        "Trashed" => format!("trashed   {}", path(&f["path"])),
        "Restored" => format!("restored  {} (from the trash)", path(&f["path"])),
        "Created" => format!("made      {}{}", path(&f["path"]), if f["dir"].as_bool() == Some(true) { "/" } else { "" }),
        "Removed" => format!("removed   {} (it was empty)", path(&f["path"])),
        "Uncopied" => format!("removed   the copy {}", path(&f["to"])),
        "Deleted" => format!("deleted   {} (for good)", path(&f["path"])),
        "Rewrote" => format!("saved     {}", path(&f["path"])),
        "Packed" => format!("zipped    {}", from_to(&f["from"], &f["to"])),
        "Archived" => format!("packed    {} into {}", f["from"].as_array().map_or(0, Vec::len), path(&f["to"])),
        "Chmoded" => format!("chmod     {} {:o} → {:o}", path(&f["path"]), f["from"].as_u64().unwrap_or(0), f["to"].as_u64().unwrap_or(0)),
        other => format!("{other} {f}"),
    }
}

/// A step planned (`ops::Planned`: `{"Copy": [from, to]}`, `{"Trash": path}`, …).
fn planned_line(v: &Value) -> String {
    let Some((kind, f)) = v.as_object().and_then(|o| o.iter().next()) else { return v.to_string() };
    let verb = kind.to_lowercase();
    match f {
        Value::Array(a) if a.len() >= 2 && a[0].is_array() => format!("pack {} items into {}", a[0].as_array().map_or(0, Vec::len), path(&a[1])),
        Value::Array(a) if a.len() >= 2 && a[1].is_string() => format!("{verb} {}", from_to(&a[0], &a[1])),
        Value::Array(a) if !a.is_empty() => format!("{verb} {}", path(&a[0])),
        Value::String(_) => format!("{verb} {}", path(f)),
        Value::Object(o) => format!("{verb} {}", o.get("path").map(path).unwrap_or_default()),
        _ => format!("{verb} {f}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{self, Request};

    #[test]
    fn the_journal_reads_as_what_was_done() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        std::fs::create_dir_all(root.join("sorted")).unwrap();
        std::fs::write(root.join("photo-001.jpg"), "x").unwrap();
        let jpath = d.path().join("journal.jsonl");
        let journal = ops::Journal::at(Some(jpath.clone()));
        let trash = ops::FolderTrash::new(d.path().join("trash"));
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut progress = |_: &ops::Progress| {};
        let mut ctx = ops::Ctx { trash: &trash, journal: &journal, cancel: &cancel, progress: &mut progress };
        ops::run(Request::Move { sources: vec![root.join("photo-001.jpg")], dest: root.join("sorted"), conflict: ops::Conflict::Skip, names: ops::Names::Refuse, under: None }, &mut ctx);
        ops::run(Request::Create { path: root.join("new/inner"), dir: true }, &mut ctx);
        // fails: there already
        ops::run(Request::Create { path: root.join("new"), dir: false }, &mut ctx);
        let l = lines(&jpath, 50);
        let all = l.join("\n");
        assert!(l[0].contains("Move"), "{all}");
        assert!(all.contains("moved") && all.contains("photo-001.jpg →") && all.contains("sorted"), "{all}");
        assert!(all.contains("made") && all.contains("new/") && all.contains("inner/"), "{all}");
        assert!(all.contains("failed:") && all.contains("not done: create"), "{all}");
        // only the newest
        assert!(lines(&jpath, 1)[0].contains("failed"));
    }
}
