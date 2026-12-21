use super::*;
use ratatui::crossterm::event::KeyEventState;

pub fn key(code: KeyCode) -> KeyEvent {
    KeyEvent { code, modifiers: KeyModifiers::NONE, kind: ratatui::crossterm::event::KeyEventKind::Press, state: KeyEventState::NONE }
}

pub fn ch(c: char) -> KeyEvent {
    let mut k = key(KeyCode::Char(c));
    if c.is_uppercase() {
        k.modifiers = KeyModifiers::SHIFT;
    }
    k
}

pub fn fixture() -> (tempfile::TempDir, App) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("root");
    std::fs::create_dir(&root).unwrap();
    for f in ["alpha.txt", "beta.rs", "Cargo.toml", ".hidden"] {
        std::fs::write(root.join(f), "x").unwrap();
    }
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
    // the tests were written with hidden files hidden, and for the commander keys
    let cfg = Config { show_hidden: false, keys: "commander".into(), ..Config::default() };
    let app = App::new(cfg, root, test_env(d.path()));
    (d, app)
}

/// Wait until the search has listed everything and has hits.
pub fn wait_search(app: &mut App) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(10) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
        app.tick();
        if let Mode::Search(s) = &mut app.mode {
            s.refresh();
            if s.done && !s.hits.is_empty() {
                return;
            }
        }
    }
}

/// The folder the fixture's app starts in.
pub fn root(d: &tempfile::TempDir) -> PathBuf {
    d.path().join("root")
}

/// Trash, journal and undo stack in `<tmp>/side`, no watcher.
pub fn test_env(tmp: &Path) -> Env {
    let side = tmp.join("side");
    Env {
        trash: Arc::new(ops::FolderTrash::new(side.join("trash"))),
        journal: Some(side.join("journal.jsonl")),
        undo: Some(side.join("undo.json")),
        bookmarks: Some(side.join("bookmarks.json")),
        sizes: Some(side.join("sizes.json")),
        index_dir: Some(side.join("index")),
        watch: false,
        config: Some(side.join("config.toml")),
        session: Some(side.join("session.json")),
        folders: None,
        hashes: None,
        collections: Some(side.join("collections")),
    }
}

/// Wait until the worker has finished everything sent.
pub fn settle(app: &mut App) {
    let t = Instant::now();
    while app.pending > 0 && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(50)) {
            app.on_msg(m);
        }
    }
    assert_eq!(app.pending, 0, "worker timed out");
}

fn names(app: &App) -> Vec<String> {
    app.view.iter().map(|&i| app.entries[i].name.clone()).collect()
}

#[cfg(unix)]
#[test]
fn the_command_line_runs_here_and_the_list_shows_what_it_made() {
    let (d, mut app) = fixture();
    app.on_key(ch(':'));
    assert!(app.cmd_shown && matches!(app.mode, Mode::Command));
    for c in "!touch made.txt && echo ok".chars() {
        app.on_key(ch(c));
    }
    assert!(names(&app).iter().all(|n| n != "made.txt"), "typing goes into the row, not the filter");
    app.on_key(key(KeyCode::Enter));
    let t = Instant::now();
    while (app.cmd.running() || app.cmd.run.is_none()) && t.elapsed() < Duration::from_secs(10) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    let r = app.cmd.run.as_ref().unwrap();
    assert_eq!((r.status.clone(), r.lines.clone()), (crate::command::Status::Exited(0), vec!["ok".to_string()]));
    assert!(root(&d).join("made.txt").exists());
    assert!(names(&app).contains(&"made.txt".to_string()), "the folder is read again");
    assert_eq!(app.cmd.input.text(), "", "the row is cleared, the command in the history");
    app.on_key(key(KeyCode::Up));
    assert_eq!(app.cmd.input.text(), "!touch made.txt && echo ok");
    // Alt+Enter: handed to the main loop, to run with the terminal
    app.cmd.input.set("!htop");
    app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
    assert_eq!(app.shell.as_ref().map(|(c, _)| c.as_str()), Some("htop"));
    // Esc leaves the row; Esc again hides it
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal) && app.cmd_shown);
    app.on_key(key(KeyCode::Esc));
    assert!(!app.cmd_shown);
}

#[test]
fn the_free_space_of_this_drive_shows_bottom_left() {
    let (_d, mut app) = fixture();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 20)).unwrap();
    // read in a thread: the first frames may come before the answer
    let mut screen = Vec::new();
    for _ in 0..100 {
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        screen = term.backend().buffer().content.chunks(140).map(|r| r.iter().map(|c| c.symbol()).collect::<String>()).collect();
        if screen.iter().any(|l| l.contains(" free ")) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let row = screen.iter().find(|l| l.contains(" free ")).unwrap_or_else(|| panic!("{}", screen.join("\n")));
    // on the list's bottom rule, left of the order
    assert!(row.contains("─ ") && row.find(" free ") < row.find("by name"), "{row}");
}

#[test]
fn after_trashing_the_focus_goes_on_in_the_browsing_direction() {
    let (d, mut app) = fixture();
    let r = root(&d);
    for n in ["photo-001.jpg", "photo-002.jpg", "photo-003.jpg", "photo-004.jpg", "photo-005.jpg"] {
        std::fs::write(r.join(n), "x").unwrap();
    }
    app.reload();
    let at = |app: &App| app.focused().map(|e| e.name.clone()).unwrap_or_default();
    type_text(&mut app, "photo-004");
    app.on_key(key(KeyCode::Esc));
    assert_eq!(at(&app), "photo-004.jpg");
    // going up: the one above comes next
    app.on_key(key(KeyCode::Up));
    assert_eq!(at(&app), "photo-003.jpg");
    app.on_key(key(KeyCode::Delete));
    settle(&mut app);
    assert_eq!(at(&app), "photo-002.jpg", "browsing up: the one above");
    // going down: the one below
    app.on_key(key(KeyCode::Down));
    assert_eq!(at(&app), "photo-004.jpg");
    app.on_key(key(KeyCode::Delete));
    settle(&mut app);
    assert_eq!(at(&app), "photo-005.jpg", "browsing down: the one below");
}

fn c_sides(app: &App) -> (PathBuf, PathBuf) {
    let Mode::Compare(c) = &app.mode else { panic!() };
    (c.left.clone(), c.right.clone())
}

#[test]
fn up_goes_back_through_the_command_history() {
    let (_d, mut app) = fixture();
    app.cmd.history = vec!["!ls".into(), "hidden".into(), "compare".into()];
    app.on_key(ch(':'));
    app.on_key(key(KeyCode::Up));
    assert_eq!(app.cmd.input.text(), "compare");
    // "compare" names a command, yet ↑ goes on back
    app.on_key(key(KeyCode::Up));
    assert_eq!(app.cmd.input.text(), "hidden");
    app.on_key(key(KeyCode::Up));
    assert_eq!(app.cmd.input.text(), "!ls");
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.cmd.input.text(), "hidden");
}

#[test]
fn a_click_runs_a_command_from_the_list() {
    let (_d, mut app) = fixture();
    app.on_key(ch(':'));
    // (browsing, it is far down: typed, it is near the top)
    for c in "comp".chars() {
        app.on_key(ch(c));
    }
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 40)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let &(r, _) = app.hits.commands.iter().find(|(_, n)| *n == "compare").expect("listed");
    app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 2, row: r.y, modifiers: KeyModifiers::NONE });
    // ran: one list, so it says why not
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("two-panel")), "{:?}", app.message);
    assert!(!matches!(app.mode, Mode::Command));
    assert_eq!(app.cmd.used.last().map(String::as_str), Some("compare"));
}

#[test]
fn the_wheel_moves_through_the_compare_view() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    for i in 0..20 {
        std::fs::write(a.join(format!("file-{i:02}.txt")), "x").unwrap();
    }
    app.go_to(&a);
    app.open_panel(&b);
    app.start_compare();
    let t0 = Instant::now();
    while matches!(&app.mode, Mode::Compare(c) if c.outcome.is_none()) && t0.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let l = app.hits.list;
    let wheel = |kind| MouseEvent { kind, column: l.x + 3, row: l.y + 2, modifiers: KeyModifiers::NONE };
    app.on_mouse(wheel(MouseEventKind::ScrollDown));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.cursor == 3));
    app.on_mouse(wheel(MouseEventKind::ScrollUp));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.cursor == 0));
    // a click focuses that row
    app.on_mouse(wheel(MouseEventKind::Down(MouseButton::Left)));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.cursor == 2));
    // f: remembered for the next compare
    app.on_key(ch('f'));
    assert_eq!(app.compare_show, Show::All);
}

#[test]
fn down_chooses_from_the_command_list() {
    let (_d, mut app) = fixture();
    app.cmd.used("compare");
    app.on_key(ch(':'));
    // ↓: the first of the list, the last used; Enter runs it
    app.on_key(key(KeyCode::Down));
    assert!(app.cmd.listing && app.cmd.pick == 0);
    app.on_key(key(KeyCode::Down));
    app.on_key(key(KeyCode::Up));
    app.on_key(key(KeyCode::Enter));
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("two-panel")), "{:?}", app.message);
    // ↑ at the top stays there (leaving showed the last output, or an empty panel)
    app.on_key(ch(':'));
    app.on_key(key(KeyCode::Down));
    app.on_key(key(KeyCode::Up));
    assert!(app.cmd.listing && app.cmd.pick == 0);
}

#[test]
fn the_next_pairs_differences_are_asked_ahead() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    for i in 0..6 {
        std::fs::write(a.join(format!("f{i}.txt")), format!("left {i}\n")).unwrap();
        std::fs::write(b.join(format!("f{i}.txt")), format!("right {i}\n")).unwrap();
    }
    app.go_to(&a);
    app.open_panel(&b);
    app.start_compare();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(5) && !matches!(&app.mode, Mode::Compare(c) if c.diffs.len() >= 4) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    // the focused one and the next ones, before moving there
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert!(["f0.txt", "f1.txt", "f2.txt", "f3.txt"].iter().all(|n| c.diffs.contains_key(*n)), "{:?}", c.diffs.keys());
}

#[test]
fn a_folder_compared_against_its_snapshot() {
    use crate::compare::State;
    let (d, mut app) = fixture();
    let r = root(&d);
    let live = r.join("install");
    std::fs::create_dir_all(live.join("bin")).unwrap();
    std::fs::write(live.join("bin/tool.dll"), "original").unwrap();
    std::fs::write(live.join("gone.txt"), "x").unwrap();
    std::fs::write(live.join("same.txt"), "same").unwrap();
    let snap = r.join("install.ncdu.json");
    crate::snapshot::write(&live, &snap, &mut |_| {}).unwrap();
    // then: one file changed in place (same size, same date), one gone, one new
    let when = std::fs::metadata(live.join("bin/tool.dll")).unwrap().modified().unwrap();
    std::fs::write(live.join("bin/tool.dll"), "modified").unwrap();
    std::fs::File::options().write(true).open(live.join("bin/tool.dll")).unwrap().set_modified(when).unwrap();
    std::fs::remove_file(live.join("gone.txt")).unwrap();
    std::fs::write(live.join("new.txt"), "n").unwrap();
    // the snapshot opens like a folder
    app.reload();
    let row = app.view.iter().position(|&i| app.entries[i].name == "install.ncdu.json").unwrap();
    app.cursor = row;
    app.on_key(key(KeyCode::Right));
    assert_eq!(app.cwd, snap, "inside the snapshot");
    assert!(app.entries.iter().any(|e| e.name == "bin" && e.is_dir) && app.entries.iter().any(|e| e.name == "gone.txt"));
    // compared: the live folder on the left, the snapshot on the right
    app.go_to(&live);
    app.open_panel(&snap);
    app.start_compare();
    let t0 = Instant::now();
    while !matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()) && t0.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    let Mode::Compare(c) = &app.mode else { panic!("comparing") };
    let rows: Vec<(String, State)> = c.outcome.as_ref().unwrap().rows.iter().map(|r| (r.rel.clone(), r.state)).collect();
    assert!(rows.contains(&("bin/tool.dll".into(), State::Differs)), "changed in place: the checksum tells: {rows:?}");
    assert!(rows.contains(&("same.txt".into(), State::Same)), "{rows:?}");
    assert!(rows.contains(&("gone.txt".into(), State::Right)), "{rows:?}");
    assert!(rows.contains(&("new.txt".into(), State::Left)), "{rows:?}");
    // no syncing into or out of a snapshot
    app.on_key(ch('c'));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.asking.is_none()));
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("read-only")));
}

#[test]
fn a_file_on_one_side_previews_as_in_the_list() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(b.join("notes.txt"), "a line only the right has").unwrap();
    std::fs::write(a.join("both.txt"), "one").unwrap();
    std::fs::write(b.join("both.txt"), "two!").unwrap();
    app.go_to(&a);
    app.open_panel(&b);
    app.start_compare();
    let t0 = Instant::now();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 14)).unwrap();
    let shown = |term: &ratatui::Terminal<ratatui::backend::TestBackend>| term.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>();
    loop {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
        if let Mode::Compare(c) = &mut app.mode
            && let Some(o) = &c.outcome
            && let Some(i) = c.view.iter().position(|&i| o.rows[i].rel == "notes.txt")
            && c.cursor != i
        {
            c.cursor = i;
            app.on_key(key(KeyCode::Null));
        }
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        if shown(&term).contains("a line only the right has") || t0.elapsed() > Duration::from_secs(5) {
            break;
        }
    }
    assert!(shown(&term).contains("a line only the right has"), "the right one's text, in the side pane");
    assert!(matches!(app.mode, Mode::Compare(_)));
}

#[test]
fn a_sync_copies_as_proposed_or_set_and_compares_again() {
    use crate::compare::{Dir, State};
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(a.join("sub")).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(a.join("only-left.txt"), "l").unwrap();
    std::fs::write(a.join("sub/deep.txt"), "deep").unwrap();
    std::fs::write(b.join("only-right.txt"), "r").unwrap();
    std::fs::write(b.join("keep-mine.txt"), "mine").unwrap();
    app.go_to(&a);
    app.open_panel(&b);
    app.start_compare();
    let pump = |app: &mut App, until: &dyn Fn(&App) -> bool| {
        let t0 = Instant::now();
        while !until(app) && t0.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
    };
    pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()));
    // proposed: what's on one side goes across, both ways; nothing chosen yet
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    assert_eq!(c.plan(true), [(2, 5, 0), (2, 5, 0)]);
    assert_eq!(c.plan(false), [(0, 0, 0), (0, 0, 0)]);
    // c with nothing chosen chooses all; any other key: as before
    app.on_key(ch('c'));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.asking.is_some() && c.chosen.len() == 4));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.asking.is_none() && c.chosen.is_empty()));
    // a: all; Space on keep-mine.txt: not that one
    app.on_key(ch('a'));
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    c.cursor = c.view.iter().position(|&i| c.outcome.as_ref().unwrap().rows[i].rel == "keep-mine.txt").unwrap();
    app.on_key(ch(' '));
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert!(!c.chosen.contains("keep-mine.txt") && c.chosen.len() == 3);
    let row = c.outcome.as_ref().unwrap().rows.iter().find(|r| r.rel == "keep-mine.txt").unwrap();
    assert_eq!(c.dir(row), Dir::ToLeft, "its direction stays, it's just not chosen");
    app.on_key(ch('c'));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.asking.as_ref().is_some_and(|q| q.contains("▶ 2") && q.contains("◀ 1"))));
    app.on_key(ch('y'));
    pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if !c.syncing && c.outcome.is_some()) && app.pending == 0);
    assert_eq!(std::fs::read_to_string(b.join("sub/deep.txt")).unwrap(), "deep");
    assert!(b.join("only-left.txt").exists() && a.join("only-right.txt").exists());
    assert!(!a.join("keep-mine.txt").exists(), "left as it is");
    // compared again: only what was left
    let Mode::Compare(c) = &app.mode else { panic!() };
    let left: Vec<(String, State)> = c.view.iter().map(|&i| &c.outcome.as_ref().unwrap().rows[i]).map(|r| (r.rel.clone(), r.state)).collect();
    assert_eq!(left, vec![("keep-mine.txt".to_string(), State::Right)]);
    // chosen to go over a file on the other side: that one crossed out
    std::fs::write(b.join("keep-mine.txt"), "mine, edited").unwrap();
    std::fs::write(a.join("keep-mine.txt"), "older").unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(86_400);
    std::fs::File::options().write(true).open(a.join("keep-mine.txt")).unwrap().set_modified(old).unwrap();
    app.on_key(key(KeyCode::F(5)));
    pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()));
    app.on_key(ch('a'));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 12)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let buf = term.backend().buffer();
    let crossed: String = buf.content.iter().filter(|c| c.modifier.contains(ratatui::style::Modifier::CROSSED_OUT)).map(|c| c.symbol()).collect();
    assert!(crossed.contains("keep-mine.txt"), "the left one, replaced by the newer right one: {crossed:?}");
    app.on_key(ch('a'));
    // one undo takes the whole sync back (the last sync, before this)
    assert_eq!(app.undo.last().map(|b| b.label.as_str()), Some("Sync 3 items"));
    app.on_key(ch('u'));
    pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if !c.syncing && c.outcome.is_some()) && app.pending == 0);
    assert!(!b.join("sub").exists() && !b.join("only-left.txt").exists() && !a.join("only-right.txt").exists());
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert_eq!(c.view.len(), 4, "all as before, compared again");
}

#[test]
fn the_command_panel_has_recent_here_then_every_area() {
    use crate::app::CmdRow;
    let (_d, mut app) = fixture();
    let heads = |app: &App| -> Vec<&str> { app.cmd_rows().iter().filter_map(|r| if let CmdRow::Head(h) = r { Some(*h) } else { None }).collect() };
    // nothing run yet: no recent; what fits the focus, then every area in order
    let h = heads(&app);
    assert_ne!(h[0], "recent");
    let areas: Vec<&str> = crate::keymap::Area::ALL.iter().map(|a| a.title()).collect();
    assert!(h.ends_with(&areas), "{h:?}");
    // every command can be found by browsing (the nine bookmarks: one row), and every note
    let rows = app.cmd_rows();
    for a in crate::keymap::ACTIONS.iter().filter(|a| !a.name.starts_with("bookmark_") || a.name == "bookmark_1") {
        assert!(rows.iter().any(|r| matches!(r, CmdRow::Cmd(c) if c.name == a.name)), "{} missing", a.name);
    }
    assert_eq!(rows.iter().filter(|r| matches!(r, CmdRow::Note(_))).count(), crate::keymap::NOTES.len());
    // what fits comes under "here"
    let ctx = app.context();
    let here_at = rows.iter().position(|r| matches!(r, CmdRow::Head("here"))).expect("something fits the focus");
    let here: Vec<&str> = rows[here_at + 1..].iter().map_while(|r| if let CmdRow::Cmd(a) = r { Some(a.name) } else { None }).collect();
    assert!(!here.is_empty() && here.iter().all(|n| crate::command::find(n).unwrap().fits(&ctx)), "{here:?}");
    // run from the line: first, under "recent", the last one first
    app.cmd.used("compare");
    app.cmd.used("swap_sides");
    assert_eq!(heads(&app)[0], "recent");
    let names: Vec<&str> = app.cmd_list().iter().take(2).map(|a| a.name).collect();
    assert_eq!(names, ["swap_sides", "compare"]);
    app.cmd.used("compare");
    assert_eq!(app.cmd_list()[0].name, "compare");
    // typing: the matches, then the notes that say it
    app.cmd.input.set("eject");
    let rows = app.cmd_rows();
    assert!(rows.iter().any(|r| matches!(r, CmdRow::Note(n) if n.what.contains("eject"))));
}

#[test]
fn compare_shows_how_the_two_panels_differ() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // only with two panels
    app.start_compare();
    assert!(matches!(app.mode, Mode::Normal) && app.message.as_ref().is_some_and(|m| m.0.contains("two-panel")));
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(a.join("same.txt"), "x").unwrap();
    std::fs::copy(a.join("same.txt"), b.join("same.txt")).unwrap();
    let t = std::fs::metadata(a.join("same.txt")).unwrap().modified().unwrap();
    std::fs::File::options().write(true).open(b.join("same.txt")).unwrap().set_modified(t).unwrap();
    std::fs::write(a.join("only-left.txt"), "x").unwrap();
    std::fs::write(b.join("only-right.txt"), "x").unwrap();
    // the right list active: the left one becomes active, and is the left side
    app.go_to(&b);
    app.open_panel(&a);
    app.active_left = false;
    app.on_msg(Msg::Note(String::new()));
    // from the command line: the row goes once the view is open
    app.on_key(ch(':'));
    app.cmd.input.set("compare");
    app.on_key(key(KeyCode::Enter));
    assert!(matches!(app.mode, Mode::Compare(_)) && !app.cmd_shown, "{:?}", app.message);
    app.on_key(key(KeyCode::Esc));
    app.start_compare();
    assert!(app.active_left);
    let Mode::Compare(c) = &app.mode else { panic!("{:?}", app.message) };
    assert_eq!((c.left.clone(), c.right.clone()), (a.clone(), b.clone()), "the active (left) list is the left side");
    // the outcome arrives from a worker
    let t0 = Instant::now();
    while matches!(&app.mode, Mode::Compare(c) if c.outcome.is_none()) && t0.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    let rows = |app: &App| -> Vec<(String, crate::compare::State)> {
        let Mode::Compare(c) = &app.mode else { panic!() };
        c.view.iter().map(|&i| c.outcome.as_ref().unwrap().rows[i].clone()).map(|r| (r.rel, r.state)).collect()
    };
    use crate::compare::State;
    assert_eq!(rows(&app), vec![("only-left.txt".into(), State::Left), ("only-right.txt".into(), State::Right)], "the same file hidden");
    // counted: on one side only, and the same; nothing on both sides differs
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert_eq!(c.tally(), Tally { only_left: 1, only_right: 1, same: 1, ..Default::default() });
    // s: all, the same files too; then only what changed (nothing here); then back
    app.on_key(ch('f'));
    assert!(rows(&app).contains(&("same.txt".into(), State::Same)));
    app.on_key(ch('f'));
    assert!(rows(&app).is_empty(), "nothing on both sides differs");
    app.on_key(ch('f'));
    app.on_key(ch('f'));
    assert!(app.lit(Lit::CompareShown).is_some());
    // drawn: the title and the states
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content.iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("…/root/a ⇄ …/root/b") && screen.contains("only-left.txt") && screen.contains("▶") && screen.contains("Modified"), "{screen}");
    // a text file on both sides, different: → shows its lines by side
    std::fs::write(a.join("notes.txt"), "same line\nleft words\n").unwrap();
    std::fs::write(b.join("notes.txt"), "same line\nright words\n").unwrap();
    app.on_key(key(KeyCode::F(5)));
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
        if let Mode::Compare(c) = &mut app.mode
            && c.outcome.is_some()
        {
            if let Some(i) = c.view.iter().position(|&i| c.outcome.as_ref().unwrap().rows[i].rel == "notes.txt") {
                c.cursor = i;
            }
            if c.focused().is_some_and(|r| r.rel == "notes.txt") && c.diffs.contains_key("notes.txt") {
                break;
            }
        }
        app.ask_diff();
    }
    app.on_key(key(KeyCode::Right));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content.iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("left words") && screen.contains("right words") && screen.contains("1 line only left"), "{screen}");
    app.on_key(key(KeyCode::Left));
    assert!(matches!(&app.mode, Mode::Compare(c) if !c.reading));
    // Ctrl+X swaps the sides, here and behind
    let before = (app.active_left, c_sides(&app));
    app.on_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    assert_eq!((app.active_left, c_sides(&app)), (!before.0, (before.1.1.clone(), before.1.0.clone())));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.tally().only_left == 1 && c.tally().only_right == 1));
    // Shift+Q quits from here too
    app.on_key(ch('Q'));
    assert!(app.quit);
    app.quit = false;
    // Esc: back to the two panels
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal) && app.panel.is_some());
}

#[test]
fn named_commands_run_from_the_command_line() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let run = |app: &mut App, line: &str| {
        app.on_key(ch(':'));
        app.cmd.input.set(line);
        app.on_key(key(KeyCode::Enter));
    };
    // with an argument; the row goes once it ran, as in vim
    run(&mut app, "sort size");
    assert_eq!(app.sort.key, crate::listing::SortKey::Size);
    assert!(matches!(app.mode, Mode::Normal) && !app.cmd_shown);
    // without: the action's key (S: the next sort)
    run(&mut app, "sort");
    assert_eq!(app.sort.key, crate::listing::SortKey::Extension);
    // cd (an alias of goto), relative and quoted
    std::fs::create_dir(r.join("my dir")).unwrap();
    run(&mut app, "cd 'my dir'");
    assert_eq!(app.cwd, r.join("my dir"));
    run(&mut app, "cd ..");
    assert_eq!(app.cwd.canonicalize().unwrap(), r.canonicalize().unwrap());
    // mistakes keep the line, in the row
    run(&mut app, "sort colour");
    assert!(matches!(app.mode, Mode::Command) && app.cmd.input.text() == "sort colour");
    app.on_key(key(KeyCode::Esc));
    run(&mut app, "nosuchthing x");
    assert!(matches!(app.mode, Mode::Command));
    app.on_key(key(KeyCode::Esc));
    // a part of a name: the chosen match runs; ↓ chooses the next, Tab completes
    app.on_key(ch(':'));
    app.cmd.input.set("");
    for c in "hidd".chars() {
        app.on_key(ch(c));
    }
    assert_eq!(app.cmd_list()[0].name, "hidden");
    let before = app.show_hidden;
    app.on_key(key(KeyCode::Enter));
    assert_ne!(app.show_hidden, before, "hidden ran");
    app.on_key(ch(':'));
    for c in "new".chars() {
        app.on_key(ch(c));
    }
    assert_eq!(app.cmd_matches()[0].name, "new_folder");
    app.on_key(key(KeyCode::Down));
    app.on_key(key(KeyCode::Tab));
    assert_eq!(app.cmd.input.text(), "new_file");
    // history: the commands that ran
    app.cmd.input.set("");
    app.on_key(key(KeyCode::Up));
    assert_eq!(app.cmd.input.text(), "hidd");
}

#[test]
fn the_command_list_is_drawn_while_typing_a_name() {
    let (_d, mut app) = fixture();
    app.on_key(ch(':'));
    for c in "so".chars() {
        app.on_key(ch(c));
    }
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: Vec<String> = term.backend().buffer().content.chunks(120).map(|r| r.iter().map(|c| c.symbol()).collect()).collect();
    if std::env::var("SHOW").is_ok() {
        eprintln!("{}", screen.join("\n"));
    }
    let all = screen.join("\n");
    assert!(all.contains("Commands"), "the list's heading");
    assert!(screen.iter().any(|l| l.contains("▌:sort") && l.contains("Sort by")), "sort chosen, with its description");
    assert!(screen.iter().any(|l| l.contains(" :so")), "the prompt");
}

#[test]
fn a_folder_on_a_drive_has_the_drive_as_tab_in_its_title() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.on_msg(Msg::Drives(vec![crate::drives::Drive { root: r.clone(), label: "STICK".into(), fs: "vfat".into(), dev: String::new(), free: 1, total: 2, read_only: false, internal: false }]));
    app.go_to(&r.join("src"));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let top: String = term.backend().buffer().content.iter().take(120).map(|c| c.symbol()).collect();
    assert!(top.contains(" STICK/") && top.contains("src"), "{top}");
    assert!(!top.contains(&r.to_string_lossy().into_owned()), "not the mount path: {top}");
}

#[test]
fn zip_each_asks_then_keeps_or_trashes_the_folder() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // asked; Enter: the zip, the folder stays
    unpack(&mut app, "src", "zip_each", KeyCode::Enter);
    assert!(r.join("src.zip").exists() && r.join("src").is_dir(), "{:?}", app.message);
    // the question says both ways
    std::fs::remove_file(r.join("src.zip")).unwrap();
    app.reload();
    type_text(&mut app, "src");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch(':'));
    app.cmd.input.set("zip_each");
    app.on_key(key(KeyCode::Enter));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("Zip src into src.zip?") && screen.contains("zip, keep the folder") && screen.contains("zip, move the folder to the trash"), "{screen}");
    // t: the folder to the trash once the zip is checked
    app.on_key(ch('t'));
    settle(&mut app);
    assert!(r.join("src.zip").exists() && !r.join("src").exists());
    assert_eq!(app.focused().map(|e| e.name.as_str()), Some("src.zip"), "the zip is focused");
    // a file: refused
    app.on_key(ch(':'));
    app.cmd.input.set("zip_each");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(!r.join("src.zip.zip").exists() && matches!(app.mode, Mode::Normal));
}

#[test]
fn bang_opens_the_command_line_for_a_shell_command_in_vim() {
    // (US keyboard: ! is Shift+1, which sends to space 1; on others it stays the shell)
    let (_d, mut app) = fixture_with(Config { keyboard_layout: "fr".into(), keys: "vim".into(), ..Config::default() });
    app.on_key(ch('!'));
    assert!(matches!(app.mode, Mode::Command));
    assert_eq!(app.cmd.input.text(), "!");
    assert!(!app.cmd_list_shown(), "a shell command: no list of commands");
}

#[cfg(unix)]
#[test]
fn the_wheel_scrolls_the_command_output() {
    let (_d, mut app) = fixture();
    app.on_key(ch(':'));
    app.cmd.input.set("!seq 1 100");
    app.on_key(key(KeyCode::Enter));
    let t = Instant::now();
    while app.cmd.running() && t.elapsed() < Duration::from_secs(10) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    app.hits.preview = Rect { x: 50, y: 2, width: 30, height: 20 };
    let wheel = |kind, x| MouseEvent { kind, column: x, row: 5, modifiers: KeyModifiers::NONE };
    app.on_mouse(wheel(MouseEventKind::ScrollUp, 60));
    assert_eq!(app.cmd.run.as_ref().unwrap().scroll, 3, "up: back into the output");
    app.on_mouse(wheel(MouseEventKind::ScrollDown, 60));
    assert_eq!(app.cmd.run.as_ref().unwrap().scroll, 0, "down: to the end again");
    assert!(matches!(app.mode, Mode::Command), "the row keeps the focus");
    app.on_mouse(wheel(MouseEventKind::Down(MouseButton::Left), 5));
    assert!(matches!(app.mode, Mode::Normal), "a click elsewhere goes back to the list");
}

/// The fixture with another config (the vim keys unless it says otherwise).
fn fixture_with(cfg: Config) -> (tempfile::TempDir, App) {
    let (d, _) = fixture();
    let app = App::new(Config { show_hidden: false, ..cfg }, root(&d), test_env(d.path()));
    (d, app)
}

#[test]
fn git_marks_and_branch_in_a_repository() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let git = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(&r).args(args).output();
    if !git(&["init", "-q", "-b", "trunk"]).is_ok_and(|o| o.status.success()) {
        return; // no git here: nothing to test
    }
    std::fs::write(r.join(".gitignore"), "beta.rs\n").unwrap();
    app.reload();
    let t0 = Instant::now();
    while app.git.is_none() && t0.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 14)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let rows: Vec<String> = term.backend().buffer().content.chunks(160).map(|r| r.iter().map(|c| c.symbol()).collect()).collect();
    assert!(rows[0].contains("⎇ trunk"), "{}", rows[0]);
    let alpha = rows.iter().find(|l| l.contains("alpha.txt")).unwrap();
    assert!(alpha.contains("+ "), "untracked: {alpha}");
    let src = rows.iter().find(|l| l.contains("src/")).unwrap();
    assert!(src.contains("+ "), "an untracked folder: {src}");
    let beta = rows.iter().find(|l| l.contains("beta.rs")).unwrap();
    assert!(!beta.contains("+ ") && beta.contains("beta.rs  (ignored)"), "ignored, not marked, labeled: {beta}");
    // outside a repository: nothing
    app.cfg.git = false;
    app.reload();
    assert!(app.git.is_none());
}

#[test]
fn size_bars_right_of_the_sizes() {
    let (d, mut app) = fixture();
    std::fs::write(root(&d).join("big.bin"), vec![0u8; 4000]).unwrap();
    std::fs::write(root(&d).join("half.bin"), vec![0u8; 2000]).unwrap();
    app.reload();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 14)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let buf = term.backend().buffer();
    let rows: Vec<String> = buf.content.chunks(160).map(|r| r.iter().map(|c| c.symbol()).collect()).collect();
    let big = rows.iter().find(|r| r.contains("big.bin")).unwrap();
    let half = rows.iter().find(|r| r.contains("half.bin")).unwrap();
    assert!(big.contains("4.0k  █████  "), "right of the size: {big}");
    assert!(half.contains("2.0k  ██▌    ") && !half.contains("███"), "{half}");
    // off in the config: none
    app.cfg.size_bars = false;
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    assert!(!term.backend().buffer().content.iter().any(|c| c.symbol() == "█"));
}

#[test]
fn into_a_folder_the_new_list_slides_in_from_the_right() {
    let (d, mut app) = fixture_with(Config { transitions: true, transition_ms: 300, ..Config::default() });
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 12)).unwrap();
    let col = |term: &ratatui::Terminal<ratatui::backend::TestBackend>, text: &str| {
        let rows: Vec<String> = term.backend().buffer().content.chunks(120).map(|r| r.iter().map(|c| c.symbol()).collect()).collect();
        rows.iter().find_map(|r| r.find(text).map(|i| r[..i].chars().count()))
    };
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let resting = col(&term, "alpha.txt").expect("listed");
    app.go_to(&root(&d).join("src"));
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let moving = col(&term, "main.rs").expect("listed, on its way");
    assert!(moving > resting, "starts to the right: {moving} vs {resting}");
    std::thread::sleep(app.turn_len() + Duration::from_millis(20));
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    assert_eq!(col(&term, "main.rs"), Some(resting), "then where it belongs");
    assert!(app.turn.is_none());
}

#[test]
fn config_opens_made_with_the_defaults_and_resets_with_undo() {
    let (d, mut app) = fixture();
    let p = d.path().join("side/config.toml");
    assert!(!p.exists());
    // :config: made, every default in it, and open in quick edit there
    app.open_config();
    assert_eq!(std::fs::read_to_string(&p).unwrap(), crate::config::DEFAULT);
    let t = Instant::now();
    while !matches!(app.mode, Mode::Edit(_)) && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    assert!(
        // (the file itself, the temporary folder's links followed: /private/var on macOS)
        matches!(&app.mode, Mode::Edit(ed) if ed.path == crate::ops::real_path(&p).unwrap()),
        "editing the config: cwd {:?}, focused {:?}, message {:?}, editing {:?}",
        app.cwd,
        app.focused().map(|e| &e.path),
        app.message.as_ref().map(|m| &m.0),
        match &app.mode {
            Mode::Edit(ed) => Some(&ed.path),
            _ => None,
        }
    );
    assert_eq!(app.cwd, d.path().join("side"));
    app.mode = Mode::Normal;
    // :config_reset: what was changed goes, the defaults come back; u undoes that
    std::fs::write(&p, "wrap = false\n").unwrap();
    app.reset_config();
    settle(&mut app);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), crate::config::DEFAULT);
    app.reset_config();
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("default already")));
    app.undo_last();
    settle(&mut app);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "wrap = false\n");
}

#[test]
fn a_snapshot_shows_a_slash_and_opens_in_the_other_list() {
    let (d, mut app) = fixture();
    let r = root(&d);
    crate::snapshot::write(&r.join("src"), &r.join("src.ncdu.json"), &mut |_| {}).unwrap();
    app.reload();
    let t = Instant::now();
    while !app.enterable.contains_key(&r.join("src.ncdu.json")) && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    assert!(app.enterable.contains_key(&r.join("src.ncdu.json")), "found to open as a folder");
    assert!(!app.enterable.contains_key(&r.join("Cargo.toml")));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 12)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let text: String = term.backend().buffer().content.iter().map(|c| c.symbol()).collect();
    assert!(text.contains("src.ncdu.json/  (snapshot)"), "drawn with a slash, said what it is");
    // Ctrl+→ on it: it's the other list
    type_text(&mut app, "ncdu");
    app.on_key(key(KeyCode::Esc));
    app.on_key(KeyEvent::new(KeyCode::Right, KeyModifiers::CONTROL));
    let p = app.panel.as_ref().expect("two panels");
    assert_eq!(p.dir, r.join("src.ncdu.json"));
    assert!(p.entries.iter().any(|e| e.name == "main.rs"), "{:?}", p.entries.iter().map(|e| &e.name).collect::<Vec<_>>());
    // Tab: the lists swap, the snapshot isn't "gone"
    app.swap_panel();
    assert!(!app.message.as_ref().is_some_and(|(_, failed, _)| *failed), "{:?}", app.message);
    assert_eq!(app.cwd, r.join("src.ncdu.json"));
}

#[test]
fn two_lazyfiles_quitting_keep_both_histories() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path().join("root");
    for n in ["a", "b", "c"] {
        std::fs::create_dir_all(r.join(n)).unwrap();
    }
    let env = || test_env(d.path());
    let mut one = App::new(Config::default(), r.clone(), env());
    let mut two = App::new(Config::default(), r.clone(), env());
    one.back = vec![r.join("a")];
    two.back = vec![r.join("b")];
    one.cmd.history = vec!["ls".into()];
    two.cmd.history = vec!["make".into()];
    one.save_session();
    two.go_to(&r.join("c"));
    two.save_session();
    let h = crate::session::Session::load(Some(&d.path().join("side/session.json"))).history;
    assert!(h.contains(&r.join("a")) && h.contains(&r.join("b")), "the first one's folders kept: {h:?}");
    assert_eq!(h.last(), Some(&two.cwd), "ends where the last one was left");
    let c = crate::session::Session::load(Some(&d.path().join("side/session.json"))).command_history;
    assert_eq!(c, ["ls", "make"], "both command lines' histories, the last one's newest");
    // the run counts: both kept, a command counted in both keeps the larger count
    one.cmd.ran("hidden", 100);
    one.cmd.ran("hidden", 200);
    two.cmd.ran("hidden", 300);
    two.cmd.ran("sort", 300);
    one.save_session();
    two.save_session();
    let runs = crate::session::Session::load(Some(&d.path().join("side/session.json"))).command_runs;
    let hidden = runs.iter().find(|u| u.name == "hidden").unwrap();
    assert_eq!((hidden.count, hidden.last), (2, 300));
    assert!(runs.iter().any(|u| u.name == "sort"));
}

#[test]
fn two_weighty_commands_in_a_blink_the_second_is_held_back() {
    let (_d, mut app) = fixture_with(Config { keyboard_guard_ms: 500, ..Config::default() });
    // undo, then redo right after: the redo doesn't run
    let guard = |app: &App| app.message.as_ref().is_some_and(|m| m.0.contains("keyboard_guard_ms"));
    app.on_key(KeyEvent::new(KeyCode::Char('U'), KeyModifiers::SHIFT));
    assert!(!guard(&app), "the first one isn't held back");
    app.on_key(KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT));
    assert!(guard(&app) && app.message.as_ref().unwrap().0.contains("redo") && app.message.as_ref().unwrap().1, "{:?}", app.message);
    // the same command again is no mashing (redo, redo)
    app.message = None;
    app.on_key(KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT));
    assert!(!guard(&app));
    // and after a moment a different one is fine
    std::thread::sleep(Duration::from_millis(550));
    app.on_key(KeyEvent::new(KeyCode::Char('U'), KeyModifiers::SHIFT));
    assert!(!guard(&app));
    // off: nothing held back
    app.cfg.keyboard_guard_ms = 0;
    app.on_key(KeyEvent::new(KeyCode::Char('U'), KeyModifiers::SHIFT));
    app.on_key(KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT));
    assert!(!app.message.as_ref().is_some_and(|m| m.0.contains("keyboard_guard_ms")));
}

#[test]
fn vim_w_wraps_and_shift_w_bookmarks() {
    let (_d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
    let was = app.wrap;
    app.on_key(ch('w'));
    assert_eq!(app.wrap, !was, "w: wrap");
    // on a folder: that folder; on a file: this one
    app.go_to_item(&app.cwd.join("src"));
    app.on_key(ch('W'));
    assert_eq!(app.bookmarks.index_of(&app.cwd.join("src")), Some(0));
    app.go_to_item(&app.cwd.join("alpha.txt"));
    app.on_key(ch('W'));
    assert_eq!(app.bookmarks.index_of(&app.cwd.clone()), Some(1));
}

#[test]
fn vim_keys_move_and_slash_filters() {
    let (d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
    // src/, alpha.txt, beta.rs, Cargo.toml
    app.on_key(ch('j'));
    app.on_key(ch('j'));
    assert_eq!(app.cursor, 2);
    app.on_key(ch('k'));
    assert_eq!(app.cursor, 1);
    app.on_key(ch('G'));
    assert_eq!(app.cursor, 3, "G: the last");
    app.on_key(ch('g'));
    app.on_key(ch('g'));
    assert_eq!(app.cursor, 0, "gg: the first");
    app.on_key(ch('l'));
    assert_eq!(app.cwd, root(&d).join("src"), "l: into the folder");
    app.on_key(ch('h'));
    assert_eq!(app.cwd, root(&d), "h: back up");
    // plain letters don't filter; / does, Enter keeps it, Esc clears it
    app.on_key(ch('b'));
    assert!(app.filter.is_empty());
    app.on_key(ch('/'));
    for c in "beta".chars() {
        app.on_key(ch(c));
    }
    assert_eq!(app.filter, "beta");
    assert!(app.filtering);
    app.on_key(key(KeyCode::Enter));
    assert!(!app.filtering && app.filter == "beta", "Enter keeps the filter");
    assert_eq!(app.focused().map(|e| e.name.as_str()), Some("beta.rs"));
    app.on_key(key(KeyCode::Esc));
    assert!(app.filter.is_empty());
    // Shift commands still work (S sorts), as do their plain letters (s)
    let before = app.sort.key;
    app.on_key(ch('S'));
    assert_ne!(app.sort.key, before);
    app.on_key(ch('s'));
    app.on_key(ch('s'));
    app.on_key(ch('s'));
    assert_eq!(app.sort.key, before, "four keys: around once");
    // J: extend the selection downwards
    app.on_key(ch('g'));
    app.on_key(ch('g'));
    app.on_key(ch('J'));
    assert_eq!(app.selection.len(), 2);
}

#[test]
fn vim_direct_keys_change_files_without_shift() {
    let (d, mut app) = fixture_with(Config { keys: "vim-direct".into(), ..Config::default() });
    app.on_key(ch('n'));
    assert!(matches!(app.mode, Mode::Input { kind: InputKind::NewFolder, .. }), "n: new folder");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('j'));
    app.on_key(ch('d'));
    settle(&mut app);
    assert!(!root(&d).join("alpha.txt").exists(), "d trashes");
}

#[test]
fn vim_keys_commands_need_no_shift_but_changes_do() {
    let (d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
    app.on_key(ch('.'));
    assert!(app.show_hidden, ". shows hidden files");
    app.on_key(ch('.'));
    // what changes files: a plain letter says it needs Shift, and does nothing
    for c in ['n', 't', 'r', 'm', 'c'] {
        app.on_key(ch(c));
        assert!(matches!(app.mode, Mode::Normal), "{c}: nothing");
        assert!(app.message.as_ref().is_some_and(|m| m.0.contains("needs Shift") && m.0.starts_with(c.to_ascii_uppercase())), "{c}: {:?}", app.message);
    }
    app.on_key(ch('N'));
    assert!(matches!(app.mode, Mode::Input { kind: InputKind::NewFolder, .. }), "N: new folder");
    app.on_key(key(KeyCode::Esc));
    // alpha.txt: d leaves it, D to the trash and u back
    app.on_key(ch('j'));
    app.on_key(ch('d'));
    settle(&mut app);
    assert!(root(&d).join("alpha.txt").exists(), "d alone does nothing");
    app.on_key(ch('D'));
    settle(&mut app);
    assert!(!root(&d).join("alpha.txt").exists());
    assert!(app.lit(Lit::Undo).is_some() && app.animating(), "the undo hint lights up");
    app.on_key(ch('u'));
    settle(&mut app);
    assert!(root(&d).join("alpha.txt").exists(), "u: undo");
    // H L: history back and forward
    app.on_key(ch('g'));
    app.on_key(ch('g'));
    app.on_key(ch('l'));
    app.jumping = true;
    app.on_key(ch('h'));
    app.on_key(ch('H'));
    assert_eq!(app.cwd, root(&d).join("src"), "H: back where we were");
}

#[test]
fn ctrl_n_and_p_go_through_the_matches() {
    let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    // vim keys, typing the quick filter: the next and previous match, the filter as typed
    let (_d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
    app.on_key(ch('/'));
    app.on_key(ch('a'));
    let first = app.cursor;
    app.on_key(ctrl('n'));
    let next = app.cursor;
    assert_ne!(next, first);
    assert_eq!(app.filter, "a", "n isn't typed into the filter");
    assert!(app.filtering, "still typing");
    app.on_key(ctrl('p'));
    assert_eq!(app.cursor, first);
    // the same as ↓ ↑
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.cursor, next);

    // commander keys: typing always filters
    let (_d, mut app) = fixture();
    app.on_key(ch('a'));
    let first = app.cursor;
    app.on_key(ctrl('n'));
    assert_ne!(app.cursor, first);
    assert_eq!(app.filter, "a");

    // the search below the folder (/ in the commander keys)
    let (_d, mut app) = fixture();
    app.on_key(ch('/'));
    type_text(&mut app, "rs");
    wait_search(&mut app);
    let at = |app: &App| match &app.mode {
        Mode::Search(s) => s.cursor,
        _ => panic!("in the search"),
    };
    assert_eq!(at(&app), 0);
    app.on_key(ctrl('n'));
    assert_eq!(at(&app), 1);
    app.on_key(ctrl('p'));
    assert_eq!(at(&app), 0);

    // the command line's list of commands
    let (_d, mut app) = fixture();
    app.on_key(ch(':'));
    app.on_key(ch('s'));
    assert!(app.cmd_list().len() > 1);
    app.on_key(ctrl('n'));
    assert_eq!(app.cmd.pick, 1);
    assert_eq!(app.cmd.input.text(), "s");
    app.on_key(ctrl('p'));
    assert_eq!(app.cmd.pick, 0);
}

#[test]
fn ctrl_n_bound_in_the_config_does_that() {
    let cfg: Config = toml::from_str("keys = \"vim\"\n[bindings]\nhidden = \"ctrl-n\"\n").unwrap();
    let (_d, mut app) = fixture_with(cfg);
    let ctrl_n = KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL);
    let before = app.show_hidden;
    app.on_key(ctrl_n);
    assert_ne!(app.show_hidden, before, "the binding wins in the list");
    assert_eq!(app.cursor, 0);
    // typing the filter, bindings don't apply: the next match
    app.on_key(ch('/'));
    app.on_key(ch('a'));
    let first = app.cursor;
    app.on_key(ctrl_n);
    assert_ne!(app.cursor, first);
}

#[test]
fn bindings_from_the_config() {
    let toml = "keys = \"vim\"\nunbind = [\"d\"]\n[bindings]\ntrash = \"x\"\ngoto = \"ctrl-o\"\nfilter = \"f\"\n";
    let cfg: Config = toml::from_str(toml).unwrap();
    assert_eq!(cfg.keys, "vim");
    let (d, mut app) = fixture_with(cfg);
    assert!(app.keymap.warnings.is_empty(), "{:?}", app.keymap.warnings);
    app.on_key(ch('j')); // alpha.txt
    app.on_key(ch('d'));
    settle(&mut app);
    assert!(root(&d).join("alpha.txt").exists(), "d is unbound");
    app.on_key(ch('x'));
    settle(&mut app);
    assert!(!root(&d).join("alpha.txt").exists(), "x trashes");
    // goto's built-in key is G, which the vim keys use for the last row: the binding
    // still goes to "go to a path"
    let mut k = key(KeyCode::Char('o'));
    k.modifiers = KeyModifiers::CONTROL;
    app.on_key(k);
    assert!(matches!(app.mode, Mode::Input { kind: InputKind::GoTo, .. }));
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('f'));
    assert!(app.filtering, "f: the filter, as /");
}

#[test]
fn enter_after_typing_a_filter_opens_the_match() {
    let (d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
    app.on_key(ch('/'));
    app.on_key(ch('s'));
    app.on_key(ch('r'));
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.cwd, root(&d).join("src"), "one Enter: into the folder");
    assert!(!app.filtering && app.filter.is_empty());
    // → while typing goes in too, and the typing ends there
    app.on_key(ch('h'));
    app.on_key(ch('/'));
    app.on_key(ch('s'));
    app.on_key(key(KeyCode::Right));
    assert_eq!(app.cwd, root(&d).join("src"));
    assert!(!app.filtering);
}

#[test]
fn default_keys_still_filter_by_typing() {
    let (_d, mut app) = fixture();
    app.on_key(ch('j'));
    assert_eq!(app.filter, "j");
}

#[test]
fn editor_external_opens_the_editor_instead_of_quick_edit() {
    let (d, mut app) = fixture_with(Config { editor: "external".into(), editor_command: "my-editor --wait".into(), keys: "commander".into(), ..Config::default() });
    assert_eq!(app.cfg.editor_cmd(), "my-editor --wait");
    app.on_key(key(KeyCode::Down)); // alpha.txt
    app.on_key(key(KeyCode::Right)); // read it
    assert!(app.reading);
    app.on_key(key(KeyCode::Right)); // edit: the editor, not quick edit
    assert_eq!(app.edit.as_deref(), Some(root(&d).join("alpha.txt").as_path()));
    assert!(!matches!(app.mode, Mode::Edit(_)));
}

#[test]
fn handing_out_the_file_being_read_keeps_reading() {
    let (_d, mut app) = fixture();
    app.on_key(key(KeyCode::Down)); // alpha.txt
    app.on_key(key(KeyCode::Right)); // read it
    assert!(app.reading);
    // drag, the clipboard, the paths: done, still reading
    app.on_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL));
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("Drag: alpha.txt")), "{:?}", app.message);
    app.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    app.on_key(ch('P'));
    assert!(app.reading, "still reading");
    // another key: back to the list
    app.on_key(key(KeyCode::Left));
    assert!(!app.reading);
}

#[test]
fn folders_first_hidden_hidden() {
    let (_d, app) = fixture();
    assert_eq!(names(&app), vec!["src", "alpha.txt", "beta.rs", "Cargo.toml"]);
}

#[test]
fn typing_filters_and_jumps() {
    let (_d, mut app) = fixture();
    app.on_key(ch('c'));
    app.on_key(ch('a'));
    assert_eq!(app.filter, "ca");
    assert_eq!(app.focused().unwrap().name, "Cargo.toml");
    // rows that don't match stay in the list
    assert_eq!(app.view.len(), 4);
    assert_eq!(app.match_count(), 1);
    app.on_key(key(KeyCode::Backspace));
    assert_eq!(app.filter, "c");
    app.on_key(key(KeyCode::Esc));
    assert_eq!(app.filter, "");
}

#[test]
fn cursor_skips_non_matches() {
    let (_d, mut app) = fixture();
    app.on_key(ch('r'));
    // src, beta.rs, Cargo.toml match "r"; alpha.txt doesn't
    assert_eq!(app.focused().unwrap().name, "src");
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.focused().unwrap().name, "beta.rs");
}

#[test]
fn navigation_remembers_position() {
    let (d, mut app) = fixture();
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.cwd, root(&d).join("src"));
    assert_eq!(app.focused().unwrap().name, "main.rs");
    app.on_key(key(KeyCode::Backspace));
    assert_eq!(app.cwd, root(&d));
    assert_eq!(app.focused().unwrap().name, "src");
}

#[test]
fn selection_survives_folders() {
    let (d, mut app) = fixture();
    app.on_key(key(KeyCode::Down));
    app.on_key(ch(' '));
    assert!(app.selection.contains(&root(&d).join("alpha.txt")));
    app.on_key(key(KeyCode::Home));
    app.on_key(key(KeyCode::Enter));
    app.on_key(ch(' '));
    assert_eq!(app.selection.len(), 2);
    assert_eq!(app.selection_dirs().len(), 2);
    assert!(app.has_selection_below(&root(&d)));
    app.on_key(key(KeyCode::Esc));
    assert!(app.selection.is_empty());
}

#[test]
fn hidden_toggle() {
    let (_d, mut app) = fixture();
    app.on_key(ch('H'));
    assert!(names(&app).contains(&".hidden".to_string()));
}

fn type_text(app: &mut App, t: &str) {
    for c in t.chars() {
        app.on_key(key(KeyCode::Char(c)));
    }
}

#[test]
fn move_selection_here_and_undo() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // select alpha.txt, walk into src, Shift+M
    app.on_key(ch('a'));
    app.on_key(ch('l'));
    app.on_key(ch(' '));
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Home));
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.cwd, r.join("src"));
    app.on_key(ch('M'));
    settle(&mut app);
    assert!(r.join("src/alpha.txt").exists());
    assert!(!r.join("alpha.txt").exists());
    assert!(app.selection.is_empty());
    assert_eq!(app.focused().unwrap().name, "alpha.txt");
    assert_eq!(app.undo.len(), 1);
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(r.join("alpha.txt").exists());
    assert!(!r.join("src/alpha.txt").exists());
    assert_eq!(app.redo.len(), 1);
    app.on_key(ch('Y'));
    settle(&mut app);
    assert!(r.join("src/alpha.txt").exists());
}

#[test]
fn copy_conflict_asks() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::write(r.join("src/beta.rs"), "old").unwrap();
    type_text(&mut app, "beta");
    app.on_key(ch(' '));
    app.on_key(key(KeyCode::Esc));
    app.go_to(&r.join("src"));
    app.on_key(ch('C'));
    assert!(matches!(app.mode, Mode::Conflict { .. }));
    app.on_key(key(KeyCode::Char('k')));
    settle(&mut app);
    assert_eq!(std::fs::read_to_string(r.join("src/beta (2).rs")).unwrap(), "x");
    assert_eq!(std::fs::read_to_string(r.join("src/beta.rs")).unwrap(), "old");
}

#[test]
fn a_copy_into_a_folder_there_already_can_resume() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // an earlier copy of src stopped part way in out/
    std::fs::create_dir_all(r.join("out/src")).unwrap();
    app.go_to(&r);
    settle(&mut app);
    app.open_panel(&r.join("out"));
    type_text(&mut app, "src");
    app.on_key(ch('C'));
    assert!(matches!(app.mode, Mode::Conflict { .. }));
    app.on_key(ch('r'));
    settle(&mut app);
    let names = |p: &std::path::Path| {
        let mut v: Vec<_> = std::fs::read_dir(p).unwrap().flatten().map(|e| e.file_name()).collect();
        v.sort();
        v
    };
    assert_eq!(names(&r.join("out/src")), names(&r.join("src")));
    assert!(!r.join("out/src (2)").exists());
}

#[test]
fn rename_inline() {
    let (d, mut app) = fixture();
    type_text(&mut app, "alpha");
    app.on_key(ch('R'));
    // cursor before ".txt"
    type_text(&mut app, "-2");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(root(&d).join("alpha-2.txt").exists());
    assert_eq!(app.focused().unwrap().name, "alpha-2.txt");
}

#[test]
fn new_folder_and_undo() {
    let (d, mut app) = fixture();
    app.on_key(ch('N'));
    type_text(&mut app, "Photos");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(root(&d).join("Photos").is_dir());
    assert_eq!(app.focused().unwrap().name, "Photos");
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(!root(&d).join("Photos").exists());
}

#[test]
fn trash_one_without_question_many_with() {
    let (d, mut app) = fixture();
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Delete));
    settle(&mut app);
    assert!(!root(&d).join("alpha.txt").exists());
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('A'));
    app.on_key(ch('D'));
    assert!(matches!(app.mode, Mode::Confirm { .. }));
    app.on_key(key(KeyCode::Char('n')));
    assert!(root(&d).join("beta.rs").exists());
    app.on_key(ch('D'));
    app.on_key(key(KeyCode::Char('y')));
    settle(&mut app);
    assert!(!root(&d).join("beta.rs").exists());
    // undo brings them back
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(root(&d).join("beta.rs").exists());
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(root(&d).join("alpha.txt").exists());
}

#[test]
fn a_folder_goes_to_the_trash_only_after_a_question_unless_told_not_to_ask() {
    let (d, mut app) = fixture();
    type_text(&mut app, "src");
    app.on_key(key(KeyCode::Delete));
    assert!(matches!(app.mode, Mode::Confirm { dont_ask: true, .. }), "a folder asks");
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("Move the folder src to the trash?") && screen.contains("don't ask again"));
    // another key: nothing happens
    app.on_key(ch('n'));
    assert!(root(&d).join("src").is_dir());
    // a: yes, and not again (written in the config, nothing else there changes)
    let config = d.path().join("side/config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, "# mine\nkeys = \"commander\"\n\n[bindings]\ntrash = \"x\"\n").unwrap();
    app.on_key(key(KeyCode::Delete));
    app.on_key(ch('a'));
    settle(&mut app);
    assert!(!root(&d).join("src").exists());
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "confirm_trash = \"multiple\"\n# mine\nkeys = \"commander\"\n\n[bindings]\ntrash = \"x\"\n");
    std::fs::create_dir(root(&d).join("docs")).unwrap();
    app.reload();
    app.on_key(key(KeyCode::Esc));
    type_text(&mut app, "docs");
    app.on_key(key(KeyCode::Delete));
    settle(&mut app);
    assert!(matches!(app.mode, Mode::Normal) && !root(&d).join("docs").exists(), "no question now");
    // several still ask, without the offer
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('A'));
    app.on_key(ch('D'));
    assert!(matches!(app.mode, Mode::Confirm { dont_ask: false, .. }));
}

#[test]
fn duplicate_makes_a_copy_under_a_new_name() {
    let (d, mut app) = fixture();
    let r = root(&d);
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch(':'));
    app.cmd.input.set("duplicate");
    app.on_key(key(KeyCode::Enter));
    // starts from its own name, the cursor before the extension
    assert!(matches!(&app.mode, Mode::Input { kind: InputKind::Duplicate, input, .. } if input.text() == "alpha.txt"));
    type_text(&mut app, "-draft");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert_eq!(std::fs::read_to_string(r.join("alpha-draft.txt")).unwrap(), "x");
    assert!(r.join("alpha.txt").is_file(), "the original stays");
    // a name that's taken: refused, nothing overwritten
    app.on_key(ch(':'));
    app.cmd.input.set("duplicate");
    app.on_key(key(KeyCode::Enter));
    if let Mode::Input { input, .. } = &mut app.mode {
        input.set("beta.rs");
    }
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert_eq!(std::fs::read_to_string(r.join("beta.rs")).unwrap(), "x");
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("exists")), "{:?}", app.message.as_ref().map(|m| &m.0));
    // undo takes the copy away again
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(!r.join("alpha-draft.txt").exists() && r.join("alpha.txt").is_file());
}

#[test]
fn toggles_history_and_two_panels_survive_a_restart() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    assert!(!app.show_hidden);
    app.on_key(ch('H'));
    app.on_key(ch('S'));
    let sort = app.sort;
    // visit src, come back; two panels, the other list on out with a filter
    app.go_to(&r.join("src"));
    app.arrived = Instant::now() - Duration::from_secs(5);
    app.go_to(&r);
    app.open_panel(&out);
    app.panel.as_mut().unwrap().filter = "x".into();
    app.active_left = false;
    app.compare_show = Show::All;
    app.save_session();
    // a new start, in another folder
    let cfg = Config { show_hidden: false, keys: "commander".into(), ..Config::default() };
    let again = App::new(cfg, r.join("src"), test_env(d.path()));
    assert!(again.show_hidden, "the toggle as left wins over the config");
    assert_eq!(again.sort, sort);
    assert!(again.back.contains(&r), "where it was left is a step back");
    assert!(!again.back.contains(&r.join("src")), "not the folder it starts in");
    let p = again.panel.as_ref().expect("two panels again");
    assert_eq!((p.dir.clone(), p.filter.as_str()), (out.clone(), "x"));
    assert!(!again.active_left, "on the side they were");
    assert_eq!(again.compare_show, Show::All, "the compare view lists as it did");
    assert!(p.entries.is_empty() || p.entries.iter().all(|e| e.path.starts_with(&out)), "listed");
    // the other list's folder gone: one panel
    std::fs::remove_dir(&out).unwrap();
    let cfg = Config { show_hidden: false, keys: "commander".into(), ..Config::default() };
    assert!(App::new(cfg, r.clone(), test_env(d.path())).panel.is_none());
}

#[test]
fn an_archive_is_entered_like_a_folder_and_nothing_changes_inside() {
    use std::io::Write;
    let (d, mut app) = fixture();
    let r = root(&d);
    let zp = r.join("pack.zip");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, body) in [("docs/a.txt", "hello"), ("docs/deep/b.txt", "bb"), ("readme.md", "hi")] {
        z.start_file(name, opts).unwrap();
        z.write_all(body.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    app.reload();
    // Enter goes in
    type_text(&mut app, "pack");
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.cwd, zp);
    assert_eq!(app.archive.as_deref(), Some(zp.as_path()));
    let names: Vec<&str> = app.view.iter().map(|&i| app.entries[i].name.as_str()).collect();
    assert_eq!(names, ["docs", "readme.md"]);
    let docs = app.entries.iter().find(|e| e.name == "docs").unwrap();
    assert!(docs.is_dir && docs.size == 7, "a folder's size from the index");
    // into a folder inside, and back up and out
    app.on_key(key(KeyCode::Right));
    assert_eq!(app.cwd, zp.join("docs"));
    let names: Vec<&str> = app.view.iter().map(|&i| app.entries[i].name.as_str()).collect();
    assert_eq!(names, ["deep", "a.txt"]);
    // nothing changes inside (yet): said, the archive untouched
    let before = std::fs::read(&zp).unwrap();
    app.on_key(key(KeyCode::End));
    app.on_key(key(KeyCode::Delete));
    settle(&mut app);
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("Inside an archive")), "{:?}", app.message);
    assert_eq!(std::fs::read(&zp).unwrap(), before);
    app.on_key(key(KeyCode::Left));
    assert_eq!(app.cwd, zp);
    assert_eq!(app.focused().unwrap().name, "docs", "back on the folder it came from");
    app.on_key(key(KeyCode::Left));
    assert_eq!(app.cwd, r);
    assert!(app.archive.is_none());
    assert_eq!(app.focused().unwrap().name, "pack.zip");
    // the history steps back into it
    app.go_to(&zp.join("docs/deep"));
    assert_eq!(app.cwd, zp.join("docs/deep"));
}

/// `name` in `dir`: a zip of these files (stored).
fn make_zip(dir: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    use std::io::Write;
    let zp = dir.join(name);
    let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (n, body) in files {
        z.start_file(*n, opts).unwrap();
        z.write_all(body.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    zp
}

#[test]
fn items_are_copied_out_of_an_archive_and_undone() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let zp = make_zip(&r, "pack.zip", &[("docs/a.txt", "hello"), ("docs/deep/b.txt", "bb"), ("readme.md", "hi")]);
    let before = std::fs::read(&zp).unwrap();
    app.reload();
    // inside: select a folder and a file, then copy them into src
    app.go_to(&zp);
    for name in ["docs", "readme"] {
        type_text(&mut app, name);
        app.on_key(ch(' '));
        app.on_key(key(KeyCode::Esc));
    }
    assert_eq!(app.selection.len(), 2);
    app.go_to(&r.join("src"));
    app.on_key(ch('C'));
    settle(&mut app);
    assert!(app.message.as_ref().is_some_and(|m| !m.1), "{:?}", app.message);
    assert_eq!(std::fs::read_to_string(r.join("src/docs/a.txt")).unwrap(), "hello");
    assert_eq!(std::fs::read_to_string(r.join("src/docs/deep/b.txt")).unwrap(), "bb");
    assert_eq!(std::fs::read_to_string(r.join("src/readme.md")).unwrap(), "hi");
    assert_eq!(std::fs::read(&zp).unwrap(), before, "the archive untouched");
    // undo: the copies go (to the trash: their original isn't a real file)
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(!r.join("src/docs").exists() && !r.join("src/readme.md").exists());
    app.on_key(ch('Y'));
    settle(&mut app);
    assert!(r.join("src/docs/deep/b.txt").exists() && r.join("src/readme.md").exists());
    // a name taken there asks; keep both
    app.go_to(&zp);
    type_text(&mut app, "readme");
    app.on_key(ch(' '));
    app.on_key(key(KeyCode::Esc));
    app.go_to(&r.join("src"));
    app.on_key(ch('C'));
    assert!(matches!(app.mode, Mode::Conflict { .. }));
    app.on_key(key(KeyCode::Char('k')));
    settle(&mut app);
    assert_eq!(std::fs::read_to_string(r.join("src/readme (2).md")).unwrap(), "hi");
}

#[test]
fn nothing_moves_out_of_or_into_an_archive_yet() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let zp = make_zip(&r, "pack.zip", &[("readme.md", "hi")]);
    let before = std::fs::read(&zp).unwrap();
    app.reload();
    app.go_to(&zp);
    type_text(&mut app, "readme");
    app.on_key(ch(' '));
    app.on_key(key(KeyCode::Esc));
    app.go_to(&r.join("src"));
    app.on_key(ch('M'));
    settle(&mut app);
    assert!(app.message.as_ref().is_some_and(|m| m.1 && m.0.contains("copy it out")), "{:?}", app.message);
    assert!(!r.join("src/readme.md").exists());
    // into an archive: refused too
    app.selection.clear();
    app.selection.insert(r.join("alpha.txt"));
    app.go_to(&zp);
    app.on_key(ch('C'));
    settle(&mut app);
    assert!(app.message.as_ref().is_some_and(|m| m.1 && m.0.contains("read-only")), "{:?}", app.message);
    assert_eq!(std::fs::read(&zp).unwrap(), before);
}

/// Focus `name`, then run the command `cmd` on it.
/// `cmd` on the item `name`; asked to keep or trash it: `answer` (Enter keeps, `t` trashes).
fn unpack(app: &mut App, name: &str, cmd: &str, answer: KeyCode) {
    type_text(app, name);
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch(':'));
    app.cmd.input.set(cmd);
    app.on_key(key(KeyCode::Enter));
    if matches!(app.mode, Mode::KeepOrTrash { .. }) {
        app.on_key(key(answer));
    }
    settle(app);
}

#[test]
fn extract_unpacks_beside_the_archive_and_keeps_it() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let zp = make_zip(&r, "mixed.zip", &[("one.txt", "1"), ("two/t.txt", "2")]);
    let before = std::fs::read(&zp).unwrap();
    app.reload();
    unpack(&mut app, "mixed.zip", "extract", KeyCode::Enter);
    assert!(app.message.as_ref().is_some_and(|m| !m.1 && m.0.starts_with("Extract mixed.zip")), "{:?}", app.message);
    assert_eq!(std::fs::read_to_string(r.join("mixed/two/t.txt")).unwrap(), "2");
    assert_eq!(std::fs::read(&zp).unwrap(), before, "the archive stays as it is");
    // undo: what came out goes, the archive still there
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(!r.join("mixed").exists() && zp.exists());
    // the other name for it
    unpack(&mut app, "mixed.zip", "unpack", KeyCode::Enter);
    assert!(r.join("mixed/one.txt").exists() && zp.exists());
}

#[test]
fn extract_with_t_trashes_the_archive_and_undo_brings_it_back() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // one folder at the top (as :zip makes them): out as it is
    make_zip(&r, "photos.zip", &[("photos/a.jpg", "jpg"), ("photos/b/c.jpg", "c")]);
    // several items: into a folder named after the archive
    make_zip(&r, "mixed.zip", &[("one.txt", "1"), ("two/t.txt", "2")]);
    app.reload();
    let unzip = |app: &mut App, name: &str| unpack(app, name, "extract", KeyCode::Char('t'));
    unzip(&mut app, "photos.zip");
    assert_eq!(std::fs::read_to_string(r.join("photos/b/c.jpg")).unwrap(), "c");
    assert!(!r.join("photos.zip").exists(), "the archive to the trash");
    unzip(&mut app, "mixed.zip");
    assert_eq!(std::fs::read_to_string(r.join("mixed/one.txt")).unwrap(), "1");
    assert_eq!(std::fs::read_to_string(r.join("mixed/two/t.txt")).unwrap(), "2");
    // undo: the archive back, what came out of it to the trash
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(r.join("mixed.zip").exists() && !r.join("mixed").exists());
    // a name taken beside it: refused, the archive stays
    std::fs::create_dir(r.join("mixed")).unwrap();
    app.reload();
    unzip(&mut app, "mixed.zip");
    assert!(app.message.as_ref().is_some_and(|m| m.1 && m.0.contains("exists")), "{:?}", app.message);
    assert!(r.join("mixed.zip").exists());
    // not an archive: said
    unzip(&mut app, "alpha.txt");
    assert!(app.message.as_ref().is_some_and(|m| m.1 && m.0.contains("isn't an archive")), "{:?}", app.message);
}

#[test]
fn undo_survives_restart() {
    let (d, mut app) = fixture();
    app.on_key(ch('N'));
    type_text(&mut app, "keep");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    let app2 = App::new(Config::default(), root(&d), test_env(d.path()));
    assert_eq!(app2.undo.len(), 1);
}

#[test]
fn path_completion() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir(d.path().join("Pictures")).unwrap();
    std::fs::create_dir(d.path().join("Public")).unwrap();
    let base = format!("{}/", d.path().display());
    assert_eq!(complete_path(&format!("{base}Pi")), Some(format!("{base}Pictures/")));
    assert_eq!(complete_path(&format!("{base}p")), Some(format!("{base}P")));
}

#[test]
fn wheel_scrolls_without_moving_the_cursor() {
    let (d, mut app) = fixture();
    for i in 0..50 {
        std::fs::write(root(&d).join(format!("f{i:02}")), "x").unwrap();
    }
    app.reload();
    app.hits.list = Rect::new(0, 0, 40, 10);
    let wheel = |kind| MouseEvent { kind, column: 5, row: 5, modifiers: KeyModifiers::NONE };
    app.on_mouse(wheel(MouseEventKind::ScrollDown));
    app.on_mouse(wheel(MouseEventKind::ScrollDown));
    assert_eq!(app.cursor, 0);
    assert_eq!(app.offset, 6);
    assert!(!app.follow);
    // a key brings the cursor back into view
    app.on_key(key(KeyCode::Down));
    assert!(app.follow);
    assert_eq!(app.cursor, 1);
}

#[test]
fn wheel_over_the_preview_scrolls_the_text() {
    let (d, mut app) = fixture();
    let text: String = (0..300).map(|i| format!("line {i}\n")).collect();
    std::fs::write(root(&d).join("long.txt"), text).unwrap();
    app.reload();
    type_text(&mut app, "long");
    app.on_key(key(KeyCode::Esc));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
    for _ in 0..200 {
        app.ask_preview();
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        if app.hits.preview.height > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let r = app.hits.preview;
    assert!(r.height > 0, "text preview drawn");
    let wheel = |kind| MouseEvent { kind, column: r.x + 2, row: r.y + 2, modifiers: KeyModifiers::NONE };
    let cursor = app.cursor;
    app.on_mouse(wheel(MouseEventKind::ScrollDown));
    app.on_mouse(wheel(MouseEventKind::ScrollDown));
    let path = root(&d).join("long.txt");
    assert_eq!(app.preview_offset(&path), 6);
    assert_eq!(app.cursor, cursor, "the list didn't move");
    assert_eq!(app.offset, 0);
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(text.contains("line 6 ") && !text.contains("line 5 "), "drawn from line 6");
    app.on_mouse(wheel(MouseEventKind::ScrollUp));
    assert_eq!(app.preview_offset(&path), 3);
}

#[test]
fn right_on_a_file_reads_it() {
    let (d, mut app) = fixture();
    let text: String = (0..300).map(|i| format!("line {i}\n")).collect();
    std::fs::write(root(&d).join("long.txt"), text).unwrap();
    app.reload();
    type_text(&mut app, "long");
    app.on_key(key(KeyCode::Esc));
    let cursor = app.cursor;
    app.on_key(key(KeyCode::Right));
    assert!(app.reading);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
    for _ in 0..200 {
        app.ask_preview();
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        if app.hits.preview.height > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let path = root(&d).join("long.txt");
    app.on_key(key(KeyCode::Down));
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.preview_offset(&path), 2);
    assert_eq!(app.cursor, cursor, "↑↓ scroll, the list stays");
    let mut up = key(KeyCode::Up);
    up.modifiers = KeyModifiers::SHIFT;
    app.on_key(up);
    assert_eq!(app.cursor, cursor - 1, "Shift+↑ goes to the previous file");
    assert!(app.reading && app.selection.is_empty());
    app.on_key(key(KeyCode::Left));
    assert!(!app.reading);
    // a letter ends reading and goes into the filter
    app.on_key(key(KeyCode::Right));
    app.on_key(ch('a'));
    assert!(!app.reading);
    assert_eq!(app.filter, "a");
}

#[test]
fn no_flash_on_first_look() {
    let (d, mut app) = fixture();
    assert!(app.flash.is_empty(), "starting doesn't flash");
    std::fs::write(root(&d).join("new.txt"), "x").unwrap();
    app.reload();
    assert!(app.flash.contains_key(&root(&d).join("new.txt")));
    assert_eq!(app.flash.len(), 1);
    app.go_to(&root(&d).join("src"));
    assert!(!app.flash.contains_key(&root(&d).join("src/main.rs")), "entering a folder doesn't flash");
}

#[test]
fn sidebar_filters_narrow_the_search() {
    let (d, mut app) = fixture();
    app.on_key(ch('/'));
    wait_search(&mut app);
    let Mode::Search(s) = &mut app.mode else { panic!() };
    let all = s.hits.len();
    s.toggle_ext("rs");
    assert!(s.hits.iter().all(|&i| s.paths[i].0.ends_with(".rs")));
    assert!(s.hits.len() < all);
    // Backspace with nothing typed drops the filter
    app.on_key(key(KeyCode::Backspace));
    let Mode::Search(s) = &app.mode else { panic!() };
    assert_eq!(s.hits.len(), all);
    // a click on a size row in the drawn sidebar filters by it
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let (r, facet) = app.hits.facets.iter().find(|(_, f)| matches!(f, Facet::Size(_))).cloned().expect("size rows drawn");
    app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 1, row: r.y, modifiers: KeyModifiers::NONE });
    let Mode::Search(s) = &app.mode else { panic!() };
    let Facet::Size(b) = facet else { unreachable!() };
    assert_eq!(s.size_filter, Some(b));

    // Backspace: first the filter, then out of the search, staying put
    app.on_key(key(KeyCode::Backspace));
    assert!(matches!(app.mode, Mode::Search(_)));
    app.on_key(key(KeyCode::Backspace));
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, root(&d));
}

#[test]
fn wheel_over_the_sidebar_scrolls_the_extensions() {
    let (d, mut app) = fixture();
    // more extensions than the sidebar has rows
    for e in 'a'..='z' {
        std::fs::write(root(&d).join(format!("file.{e}{e}")), "x").unwrap();
    }
    app.on_key(ch('/'));
    wait_search(&mut app);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    // "show more", then the wheel over the sidebar scrolls the extensions, not the list
    let (r, _) = app.hits.facets.iter().find(|(_, f)| *f == Facet::MoreExts).cloned().expect("show more drawn");
    app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 1, row: r.y, modifiers: KeyModifiers::NONE });
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let sum = app.hits.summary;
    let offset_before = if let Mode::Search(s) = &app.mode { s.offset } else { 0 };
    app.on_mouse(MouseEvent { kind: MouseEventKind::ScrollDown, column: sum.x + 1, row: sum.y + 1, modifiers: KeyModifiers::NONE });
    let Mode::Search(s) = &app.mode else { panic!() };
    assert!(s.all_exts);
    assert_eq!(s.offset, offset_before, "the list didn't scroll");
    let Mode::Search(s) = &app.mode else { panic!() };
    assert!(s.ext_offset > 0, "the extensions scrolled");
}

#[test]
fn capitals_in_search_are_commands() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.on_key(ch('/'));
    type_text(&mut app, "beta");
    wait_search(&mut app);
    app.on_key(ch('D'));
    settle(&mut app);
    assert!(matches!(app.mode, Mode::Search(_)), "the search stays");
    assert!(!r.join("beta.rs").exists(), "D trashed the hit");
    assert!(app.search().unwrap().hits.is_empty(), "its row went");
    // U: back, its row too; the search stays
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(matches!(app.mode, Mode::Search(_)));
    assert!(r.join("beta.rs").exists());
    assert_eq!(app.search().unwrap().hits.len(), 1);
    // W: bookmarks the hit's folder; the search stays
    app.on_key(ch('W'));
    assert!(matches!(app.mode, Mode::Search(_)));
    assert!(app.bookmarks.list.iter().any(|b| b.root == r));
    // M: picks where in the jump list, the search behind it; Esc: back to the search
    app.on_key(ch('M'));
    assert!(matches!(app.mode, Mode::History(_)), "picks where");
    app.on_key(key(KeyCode::Esc));
    while !matches!(app.mode, Mode::Search(_) | Mode::Normal) {
        app.on_key(key(KeyCode::Esc));
    }
    assert!(matches!(app.mode, Mode::Search(_)), "back in the search");
    // N T: nothing (a search has no folder of its own)
    app.on_key(ch('N'));
    app.on_key(ch('T'));
    assert!(matches!(&app.mode, Mode::Search(s) if s.input.text() == "beta"));
    app.on_key(ch('Q'));
    assert!(app.quit);
}

#[test]
fn rename_from_the_search_comes_back_to_it() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.on_key(ch('/'));
    type_text(&mut app, "main");
    wait_search(&mut app);
    app.on_key(ch('R'));
    assert!(matches!(app.mode, Mode::Input { kind: InputKind::Rename, .. }));
    assert!(app.search().is_some(), "the search waits");
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    type_text(&mut app, "mainx");
    app.on_key(key(KeyCode::Enter));
    let Mode::Search(s) = &app.mode else { panic!("back in the search") };
    assert_eq!(s.focused(), Some(r.join("src/mainx.rs")), "shows the new name");
    settle(&mut app);
    assert!(r.join("src/mainx.rs").exists());
}

#[test]
fn select_in_the_search_and_rename_them() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.on_key(ch('/'));
    type_text(&mut app, "rs");
    wait_search(&mut app);
    // Shift+A selects every hit (two .rs files in different folders), the search
    // stays; Shift+R opens the dialog
    app.on_key(ch('A'));
    assert!(matches!(app.mode, Mode::Search(_)));
    assert_eq!(app.selection.len(), 2);
    app.on_key(ch('R'));
    assert!(matches!(app.mode, Mode::MultiRename(_)));
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    type_text(&mut app, "$&-x");
    app.on_key(key(KeyCode::Enter));
    assert!(matches!(app.mode, Mode::Search(_)), "back in the search");
    settle(&mut app);
    assert!(r.join("beta-x.rs").exists());
    assert!(r.join("src/main-x.rs").exists());
}

#[test]
fn tab_in_the_search_looks_inside_files() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.on_key(ch('/'));
    wait_search(&mut app);
    app.on_key(key(KeyCode::Tab));
    type_text(&mut app, "n main");
    let Mode::Search(s) = &app.mode else { panic!() };
    assert_eq!(s.grep.text(), "n main", "spaces are text here");
    // the scan runs in the background
    let t = Instant::now();
    loop {
        app.tick();
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        if let Mode::Search(s) = &app.mode
            && s.grep_done
            && s.grepping()
            && !s.hits.is_empty()
        {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(5), "content search timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
    let Mode::Search(s) = &app.mode else { panic!() };
    // only src/main.rs contains "main" ("fn main() {}")
    assert_eq!(s.hits.len(), 1);
    assert_eq!(s.focused(), Some(r.join("src/main.rs")));
    assert_eq!(app.grep_line(&r.join("src/main.rs")), Some(1));
    // Backspace in the empty field: back to names
    for _ in 0..6 {
        app.on_key(key(KeyCode::Backspace));
    }
    app.on_key(key(KeyCode::Backspace));
    let Mode::Search(s) = &app.mode else { panic!() };
    assert!(!s.in_grep && !s.grepping());
}

#[test]
fn a_slow_folder_is_read_in_the_background() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // no waiting: as if the drive were slow
    app.list_wait = Duration::ZERO;
    app.go_to(&r.join("src"));
    assert_eq!(app.cwd, r.join("src"));
    if app.loading.is_some() {
        assert!(app.view.is_empty(), "not the old folder's items under the new name");
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("reading…"));
    }
    let t = Instant::now();
    while app.loading.is_some() && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    assert!(app.loading.is_none());
    assert_eq!(names(&app), vec!["main.rs".to_string()], "the listing arrived");
    // going on before it arrives: the late listing is dropped
    app.go_to(&r);
    app.go_to(&r.join("src"));
    app.go_to(&r);
    let t = Instant::now();
    while app.loading.is_some() && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    assert_eq!(app.cwd, r);
    assert!(names(&app).contains(&"alpha.txt".to_string()), "the folder shown is the one listed");
    // the cursor goes back to where we came from, as with a quick listing
    assert_eq!(app.focused().map(|e| e.name.as_str()), Some("src"));
}

#[test]
fn empty_folders_are_marked_after_the_list_shows() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::create_dir(r.join("hollow")).unwrap();
    app.reload();
    let hollow = |app: &App| app.entries.iter().find(|e| e.name == "hollow").unwrap().empty;
    let t = Instant::now();
    while !hollow(&app) && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    assert!(hollow(&app), "marked by the worker");
    assert!(!app.entries.iter().find(|e| e.name == "src").unwrap().empty);
    // reading the folder again keeps the mark until the check confirms it
    app.reload();
    assert!(hollow(&app), "no flicker");
    // leaving an empty folder: it stays marked (it was listed, with nothing in it)
    app.go_to(&r.join("hollow"));
    app.go_to(&r);
    let t = Instant::now();
    while !hollow(&app) && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    assert!(hollow(&app), "still empty after a visit");
}

#[test]
fn folders_without_files_say_so() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::create_dir_all(r.join("shell/inner")).unwrap();
    app.reload();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
    let t = Instant::now();
    loop {
        app.tick();
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        if text.contains("shell/  (no files)") {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(5), "no hint: {text}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn preview_comes_back_after_the_list_was_empty() {
    let (d, mut app) = fixture();
    let r = root(&d);
    type_text(&mut app, "alpha");
    app.ask_preview();
    let asked = app.preview_asked.clone();
    assert!(asked.is_some());
    // the list goes empty for a moment (a filter matching nothing), then back
    app.set_filter("zzz".into());
    app.cursor = usize::MAX;
    app.ask_preview();
    assert!(app.preview.is_none());
    app.set_filter("alpha".into());
    app.ask_preview();
    assert_eq!(app.preview_asked.as_ref().map(|k| k.0.clone()), Some(r.join("alpha.txt")), "asked again");
}

#[test]
fn click_an_extension_in_a_folder_preview_searches_it() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::write(r.join("src/lib.rs"), "x").unwrap();
    std::fs::write(r.join("src/notes.txt"), "x").unwrap();
    type_text(&mut app, "src");
    app.on_key(key(KeyCode::Esc));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    let t = Instant::now();
    while app.hits.preview_facets.is_empty() {
        app.tick();
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        assert!(t.elapsed() < Duration::from_secs(5), "no stats in the folder preview");
        std::thread::sleep(Duration::from_millis(10));
    }
    let (rect, _) = app.hits.preview_facets.iter().find(|(r, f)| *f == Facet::Ext("rs".into()) && r.width > 10).cloned().expect("an .rs row");
    app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: rect.x + 2, row: rect.y, modifiers: KeyModifiers::NONE });
    assert_eq!(app.cwd, r.join("src"));
    let Mode::Search(s) = &app.mode else { panic!("searching") };
    assert_eq!(s.ext_filter.as_deref(), Some("rs"));
}

#[test]
fn click_focuses_rename_fields() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.selection.insert(r.join("alpha.txt"));
    app.selection.insert(r.join("beta.rs"));
    app.on_key(ch('R'));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let click = |app: &mut App, n: usize| {
        let (rect, _) = *app.hits.rename_fields.iter().find(|(_, k)| *k == n).expect("drawn");
        app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: rect.x + 3, row: rect.y + 1.min(rect.height - 1), modifiers: KeyModifiers::NONE });
    };
    click(&mut app, 0);
    click(&mut app, 11);
    let Mode::MultiRename(dlg) = &app.mode else { panic!() };
    assert_eq!(dlg.field, 0, "Match focused");
    assert!(dlg.regex, "regex switched on");
}

#[test]
fn the_picture_before_stays_while_the_next_is_made() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let path = r.join("alpha.txt");
    // as if the worker had answered with a picture for the file before
    let img = image::DynamicImage::new_rgb8(4, 4);
    app.preview = Some(std::sync::Arc::new(crate::preview::Preview {
        path: path.clone(),
        png: None,
        modified: None,
        facts: vec![("Size".into(), "4 × 4 px".into()), ("Preview".into(), "via test".into())],
        body: crate::preview::Body::Image(img.clone()),
        stats: None,
        page: 0,
        pages: None,
        line_map: None,
        hex: None,
    }));
    let picker = ratatui_image::picker::Picker::halfblocks();
    app.images.push((path.clone(), picker.new_resize_protocol(img)));
    app.preview_waiting = true;
    app.preview_waiting_since = std::time::Instant::now();
    // without images (image_protocol = "none", tests): nothing kept
    assert_eq!(app.picture_before(), None);
    app.image_mode = ImageMode::Protocol;
    assert_eq!(app.picture_before(), Some((path.clone(), 2)), "the picture and its two fact rows");
    // the next one there: nothing to keep
    app.preview_waiting = false;
    assert_eq!(app.picture_before(), None);
    // taking long: it shows that it's coming instead
    app.preview_waiting = true;
    app.preview_waiting_since = std::time::Instant::now() - std::time::Duration::from_secs(1);
    assert_eq!(app.picture_before(), None);
}

#[test]
fn scrolling_a_pdf_turns_pages() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::write(r.join("doc.pdf"), "%PDF-1.4").unwrap();
    app.reload();
    type_text(&mut app, "doc");
    app.on_key(key(KeyCode::Esc));
    let path = r.join("doc.pdf");
    // as if the worker had answered: a PDF of 3 pages
    app.preview = Some(std::sync::Arc::new(crate::preview::Preview {
        path: path.clone(),
        png: None,
        modified: None,
        facts: Vec::new(),
        body: crate::preview::Body::None,
        stats: None,
        page: 0,
        pages: Some(3),
        hex: None,
        line_map: None,
    }));
    app.on_key(key(KeyCode::Right));
    assert!(app.reading);
    app.on_key(key(KeyCode::PageDown));
    assert_eq!(app.preview_offset(&path), 1, "one page per step");
    app.on_key(key(KeyCode::Down));
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.preview_offset(&path), 2, "stops at the last page");
    app.ask_preview();
    assert_eq!(app.preview_asked.as_ref().map(|k| k.3), Some(2), "asks for page 3");
}

#[test]
fn drives_in_the_jump_list() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // a "drive" that is just a folder of the fixture; low on space
    app.drives = vec![crate::drives::Drive { root: r.join("src"), label: "STICK".into(), fs: "vfat".into(), dev: String::new(), free: 1_000_000, total: 100_000_000, read_only: false, internal: false }];
    backtick(&mut app);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let buf = term.backend().buffer();
    let text: String = buf.content().iter().map(|c| c.symbol()).collect();
    assert!(text.contains("drives") && text.contains("STICK"), "section shown");
    let row = (0..30).find(|&y| (0..120).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>().contains("1.0M free")).expect("free space shown");
    let line: String = (0..120).map(|x| buf[(x, row)].symbol().to_string()).collect();
    let x = line.find("1.0M").map(|b| line[..b].chars().count()).unwrap() as u16;
    assert_eq!(buf[(x, row)].fg, crate::theme::RED, "critical free space is red");
    // Enter goes there
    jump_down_to(&mut app, JumpKind::Drive);
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.cwd, r.join("src"));
}

#[test]
fn a_plugged_in_drive_is_said() {
    let (d, mut app) = fixture();
    let disk = |name: &str, internal| crate::drives::Drive { root: d.path().join(name), label: name.into(), fs: "vfat".into(), dev: String::new(), free: 1, total: 2, read_only: false, internal };
    // the drives there at the start are not news
    app.on_msg(Msg::Drives(vec![disk("C", true), disk("OLD", false)]));
    assert!(app.message.is_none());
    app.on_msg(Msg::Drives(vec![disk("C", true), disk("OLD", false), disk("STICK", false)]));
    assert!(app.message.as_ref().is_some_and(|m| m.0.starts_with("STICK plugged in")), "{:?}", app.message);
}


#[test]
fn eject_waits_for_running_copies() {
    let (d, mut app) = fixture();
    let stick = d.path().join("stick");
    std::fs::create_dir(&stick).unwrap();
    app.on_msg(Msg::Drives(vec![crate::drives::Drive { root: stick.clone(), label: "STICK".into(), fs: "vfat".into(), dev: String::new(), free: 1, total: 2, read_only: false, internal: false }]));
    // a copy still running: ejecting only notes it (no unmount command runs here)
    app.pending = 1;
    // Delete on the drive does nothing (the key of deleting); the footer names Ctrl+E
    backtick(&mut app);
    jump_down_to(&mut app, JumpKind::Drive);
    app.on_key(key(KeyCode::Delete));
    assert!(app.eject_after.is_none() && matches!(app.mode, Mode::History(_)));
    let screen = screen_text(&mut app);
    assert!(screen.contains("ctrl-e eject") && !screen.contains("remove"), "{screen}");
    // Ctrl+E ejects it; the list stays open, the list behind it off the drive
    assert_eq!(app.cwd, stick, "shown while on its row");
    app.on_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL));
    assert_eq!(app.eject_after.as_deref(), Some(stick.as_path()));
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("when the copying is done")));
    assert!(matches!(app.mode, Mode::History(_)));
    assert!(!app.cwd.starts_with(&stick));
    // ejected: gone from the list at once, the cursor on a row still there
    app.on_msg(Msg::Ejected("STICK".into(), stick.clone(), Ok(true)));
    assert!(app.drives.is_empty());
    let Mode::History(h) = &app.mode else { panic!() };
    assert!(h.cursor < app.jump_rows().len());
}


#[test]
fn trash_folders_are_not_trashed() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::create_dir_all(r.join(".Trash-1000/files")).unwrap();
    assert!(is_trash_folder(&r.join(".Trash-1000")) && is_trash_folder(&r.join(".Trash-1000/files")));
    assert!(!is_trash_folder(&r.join(".Trash-x")) && !is_trash_folder(&r.join("src")));
    app.selection.insert(r.join(".Trash-1000"));
    app.selection.insert(r.join("alpha.txt"));
    app.on_key(ch('D'));
    assert!(matches!(app.mode, Mode::Normal), "refused before asking");
    assert!(app.message.as_ref().is_some_and(|m| m.1 && m.0.contains("trash folder")));
    assert!(r.join("alpha.txt").exists(), "nothing trashed");
}

#[test]
fn a_paste_typed_in_as_keys_keeps_its_indentation() {
    use ratatui::crossterm::event::{Event, KeyEventKind};
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::write(r.join("alpha.txt"), "").unwrap();
    app.reload();
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Right));
    assert!(matches!(app.mode, Mode::Edit(_)));
    // as Windows Terminal sends a paste: a key (press and release) for each character
    let text = "a({\n    b\n    c\n})";
    let mut burst = Vec::new();
    for c in text.chars() {
        let code = if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) };
        let mods = if c == '{' || c == '}' { KeyModifiers::CONTROL | KeyModifiers::ALT } else { KeyModifiers::NONE };
        burst.push(Event::Key(KeyEvent::new(code, mods)));
        let mut up = KeyEvent::new(code, mods);
        up.kind = KeyEventKind::Release;
        burst.push(Event::Key(up));
    }
    let events = paste_runs(burst);
    assert!(matches!(events.as_slice(), [Event::Paste(t)] if t == text), "{events:?}");
    for e in events {
        if let Event::Paste(t) = e {
            app.on_paste(&t);
        }
    }
    let Mode::Edit(ed) = &app.mode else { panic!("editing") };
    assert_eq!(ed.lines, ["a({", "    b", "    c", "})"], "no staircase");
    // a few keys typed fast, or one line and Enter: still keys
    let keys = |s: &str| s.chars().map(|c| Event::Key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE))).collect::<Vec<_>>();
    assert!(paste_runs(keys("jjk")).iter().all(|e| matches!(e, Event::Key(_))));
    assert!(paste_runs(keys("abc\n")).iter().all(|e| matches!(e, Event::Key(_))));
    assert!(matches!(paste_runs(keys("ab\ncd")).as_slice(), [Event::Paste(_)]));
}

#[test]
fn quick_edit_saves_and_undoes() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::write(r.join("alpha.txt"), "one\ntwo\n").unwrap();
    app.reload();
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    // → reads, → again edits
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Right));
    assert!(matches!(app.mode, Mode::Edit(_)));
    app.on_key(key(KeyCode::End));
    type_text(&mut app, "!");
    app.on_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    settle(&mut app);
    assert_eq!(std::fs::read_to_string(r.join("alpha.txt")).unwrap(), "one!\ntwo\n");
    let Mode::Edit(ed) = &app.mode else { panic!("still editing") };
    assert!(!ed.dirty() && !ed.saving);
    // nothing changed since: Esc leaves at once, back to reading
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal) && app.reading);
    // U brings the old content back
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('U'));
    settle(&mut app);
    assert_eq!(std::fs::read_to_string(r.join("alpha.txt")).unwrap(), "one\ntwo\n");
}

#[test]
#[cfg(unix)]
fn quick_edit_through_a_link_edits_the_file() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::write(r.join("real.txt"), "one\n").unwrap();
    std::os::unix::fs::symlink(r.join("real.txt"), r.join("zlink.txt")).unwrap();
    app.reload();
    type_text(&mut app, "zlink");
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Right));
    assert!(matches!(app.mode, Mode::Edit(_)));
    // the file changes on disk meanwhile: saving refuses
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(r.join("real.txt"), "changed elsewhere\n").unwrap();
    type_text(&mut app, "x");
    app.on_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    settle(&mut app);
    assert_eq!(std::fs::read_to_string(r.join("real.txt")).unwrap(), "changed elsewhere\n", "not saved over");
    // opened again and saved: the file has it, the link is still a link
    app.mode = Mode::Normal;
    app.reading = false;
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Right));
    type_text(&mut app, "y");
    app.on_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    settle(&mut app);
    assert_eq!(std::fs::read_to_string(r.join("real.txt")).unwrap(), "ychanged elsewhere\n");
    assert!(std::fs::symlink_metadata(r.join("zlink.txt")).unwrap().file_type().is_symlink());
}

#[test]
fn history_back_forward_and_list() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let a = d.path().join("archive");
    std::fs::create_dir_all(a.join("2024")).unwrap();
    let alt = |c| KeyEvent::new(c, KeyModifiers::ALT);
    app.go_to(&a);
    app.go_to(&a.join("2024"));
    // Alt+←: back the way we came, Alt+→ forward again
    app.on_key(alt(KeyCode::Left));
    assert_eq!(app.cwd, a);
    app.on_key(alt(KeyCode::Left));
    assert_eq!(app.cwd, r);
    app.on_key(alt(KeyCode::Right));
    assert_eq!(app.cwd, a);
    // `: where you are first, then the history, newest first
    backtick(&mut app);
    assert_eq!(app.history_shown(), [a.clone(), r.clone(), a.join("2024")]);
    // ↓ shows that folder in the list right away (not a visit)
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.cwd, r);
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.cwd, a.join("2024"));
    // typing filters, and the list follows
    type_text(&mut app, "roo");
    assert_eq!(app.history_shown(), std::slice::from_ref(&r));
    assert_eq!(app.cwd, r);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains(" Go to ") && screen.contains(" roo ") && screen.contains("root/"), "the title, the search row");
    // the matched letters are underlined in orange
    let buf = term.backend().buffer();
    // in the jump column (left of the file list)
    let end = app.hits.list.x.saturating_sub(1);
    assert!(end > 20, "the jump list is left of the list");
    let row = (2..30).find(|&y| (0..end).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>().contains("root/")).unwrap();
    let col = 0;
    let line: String = (col..end).map(|x| buf[(x, row)].symbol().to_string()).collect();
    let x = col + line.find("root/").map(|b| line[..b].chars().count()).unwrap() as u16;
    assert_eq!(buf[(x, row)].fg, crate::theme::PEACH);
    assert_ne!(buf[(x + 3, row)].fg, crate::theme::PEACH, "t isn't part of the match");
    // Esc (twice: the filter, then the list): back where it was opened
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, a);
    // Enter stays where the list shows, and that is a visit
    backtick(&mut app);
    app.on_key(key(KeyCode::Down));
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.cwd, r);
    assert_eq!(app.back.last(), Some(&a));
}

#[test]
fn history_filter_finds_home_by_name() {
    // only the path's text: nothing is read
    let home = dirs::home_dir().unwrap();
    let name = home.file_name().unwrap().to_string_lossy().to_lowercase();
    assert!(history_match(&home, &name[..1]), "home shows as ~ but its name matches");
    assert!(history_match(&home.join("project"), "proj"));
    assert!(!history_match(&home.join("project"), "home"), "not by the folders it is in");
}

#[test]
fn passing_through_folders_quickly_is_not_history() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // → into src and ← out again at once: not visits
    app.go_right();
    assert_eq!(app.cwd, r.join("src"));
    app.go_up();
    assert!(app.back.is_empty(), "{:?}", app.back);
    // a jump always records where it came from
    app.go_to(d.path());
    assert_eq!(app.back, [r]);
}


#[test]
fn copies_show_up_in_the_target_panel_one_by_one() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    app.open_panel(&out);
    app.on_key(ch('A'));
    assert!(app.selection.len() >= 4);
    app.on_key(ch('C'));
    // the messages one at a time: something lands in the panel before it's all done
    let mut before_done = 0;
    let t = Instant::now();
    while app.pending > 0 && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(50)) {
            let done = matches!(m, Msg::Ops(ops::Event::Done { .. }));
            app.on_msg(m);
            if !done && app.pending > 0 {
                before_done = before_done.max(app.panel.as_ref().unwrap().entries.len());
            }
        }
    }
    assert!(before_done > 0, "items arrived in the panel while copying");
    assert!(app.flash.keys().any(|p| p.starts_with(&out)), "they glow as they land");
    assert_eq!(app.panel.as_ref().unwrap().entries.len(), 4, "all there at the end");
    let _ = r;
}

#[cfg(unix)]
#[test]
fn a_rename_that_fails_says_so() {
    use std::os::unix::fs::PermissionsExt;
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::set_permissions(&r, std::fs::Permissions::from_mode(0o555)).unwrap();
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('R'));
    if let Mode::Input { input, .. } = &mut app.mode {
        input.set("renamed.txt");
    }
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    std::fs::set_permissions(&r, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(r.join("alpha.txt").exists());
    let msg = app.message.clone();
    assert!(matches!(&msg, Some((_, true, _))), "an error is shown: {msg:?}");
}

#[test]
fn nothing_is_tried_on_a_read_only_drive() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.on_msg(Msg::Drives(vec![crate::drives::Drive { root: r.clone(), label: "OLD".into(), fs: "hfsplus".into(), dev: String::new(), free: 1, total: 2, read_only: true, internal: false }]));
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('D'));
    assert_eq!(app.pending, 0, "not sent");
    let (text, err, _) = app.message.clone().unwrap();
    assert!(err && text.contains("OLD is read-only"), "{text}");
    assert!(r.join("alpha.txt").exists());
    // copying from it elsewhere is fine
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    app.transfer_paths(vec![r.join("alpha.txt")], out.clone(), false);
    settle(&mut app);
    assert!(out.join("alpha.txt").exists());
}

#[test]
fn alt_t_renames_by_date_and_shows_the_date_row() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.on_key(ch('A'));
    let n = app.selection.len();
    app.on_key(ch('R'));
    assert!(matches!(app.mode, Mode::MultiRename(_)));
    app.on_key(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT));
    let t = Instant::now();
    while matches!(&app.mode, Mode::MultiRename(dl) if dl.reading_dates()) && t.elapsed() < Duration::from_secs(5) {
        app.tick();
    }
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("Date  YYYY MM DD hh mm ss") && screen.contains("file date"), "the date row and the fallback are shown");
    // just the year: all the same, so numbered
    if let Mode::MultiRename(dl) = &mut app.mode {
        dl.date.set("YYYY");
    }
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    let year = chrono::Local::now().format("%Y").to_string();
    let names: Vec<String> = std::fs::read_dir(&r).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names.iter().filter(|n| n.starts_with(&year)).count(), n, "{names:?}");
}

#[test]
fn a_new_folder_does_not_wait_behind_a_copy() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // many files keep the copy busy for a while
    std::fs::create_dir_all(r.join("big")).unwrap();
    for j in 0..3000 {
        std::fs::write(r.join("big").join(format!("f{j}.bin")), "data").unwrap();
    }
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    app.transfer_paths(vec![r.join("big")], out.clone(), false);
    app.send(Request::Create { path: r.join("fresh"), dir: true });
    assert_eq!(app.pending, 2);
    let mut order = Vec::new();
    let t = Instant::now();
    while app.pending > 0 && t.elapsed() < Duration::from_secs(10) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(50)) {
            if let Msg::Ops(ops::Event::Done { batch, .. }) | Msg::QuickOps(ops::Event::Done { batch, .. }) = &m {
                order.push(batch.label.clone());
            }
            app.on_msg(m);
        }
    }
    assert!(order.first().is_some_and(|l| l.contains("fresh")), "the folder came first: {order:?}");
    assert!(r.join("fresh").is_dir() && out.join("big").join("f2999.bin").exists());
}

#[test]
fn the_footer_shows_progress_and_how_to_stop_and_the_panel_closes_with_a_click() {
    assert_eq!(crate::ui::braille_bar(0.0, 4), "⣀⣀⣀⣀");
    assert_eq!(crate::ui::braille_bar(0.375, 4), "⣿⡇⣀⣀");
    assert_eq!(crate::ui::braille_bar(1.0, 4), "⣿⣿⣿⣿");
    let (d, mut app) = fixture();
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    app.open_panel(&out);
    // as if a copy were running
    app.pending = 1;
    app.progress = Some(ops::Progress { label: "Copy 3 items".into(), done: 50, total: 100, current: "photos".into(), ..Default::default() });
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("Copy 3 items ⣿⣿⣿⣿⣿⣀⣀⣀⣀⣀ 50% · photos  ctrl-c stop"), "progress with a bar and the way to stop");
    // running a while: the time left instead of the item (half done in 10 min: 10 more)
    app.progress_clock = Some((("Copy 3 items".into(), 100), Instant::now() - Duration::from_secs(600)));
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("50% · ~10 min left  ctrl-c stop"), "the time left");
    app.progress_clock = None;
    let at = |r: ratatui::layout::Rect| MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 1, row: r.y, modifiers: KeyModifiers::NONE };
    let stop = app.hits.stop;
    app.on_mouse(at(stop));
    assert!(app.worker.cancel.load(std::sync::atomic::Ordering::Relaxed), "a click on stop cancels");
    app.worker.cancel.store(false, std::sync::atomic::Ordering::Relaxed);
    // Esc leaves two panels; the copy goes on
    app.on_key(key(KeyCode::Esc));
    assert!(app.panel.is_none() && !app.worker.cancel.load(std::sync::atomic::Ordering::Relaxed));
    app.pending = 0;
}

#[test]
fn renames_and_moves_on_one_drive_pass_a_copy_unless_they_touch_it() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::create_dir_all(r.join("big")).unwrap();
    for j in 0..3000 {
        std::fs::write(r.join("big").join(format!("f{j}.bin")), "data").unwrap();
    }
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    app.transfer_paths(vec![r.join("big")], out.clone(), false);
    // free of the copy: these go ahead
    app.send(Request::Rename { pairs: vec![(r.join("alpha.txt"), r.join("first.txt"))] });
    app.send(Request::Move { sources: vec![r.join("beta.rs")], dest: r.join("src"), conflict: ops::Conflict::Skip, names: ops::Names::Refuse, under: None });
    // the copy's own source, and the name it is about to make: these wait for it
    app.send(Request::Rename { pairs: vec![(r.join("Cargo.toml"), out.join("big"))] });
    app.send(Request::Move { sources: vec![r.join("big").join("f0.bin")], dest: r.clone(), conflict: ops::Conflict::Skip, names: ops::Names::Refuse, under: None });
    let mut order = Vec::new();
    let t = Instant::now();
    while app.pending > 0 && t.elapsed() < Duration::from_secs(10) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(50)) {
            if let Msg::Ops(ops::Event::Done { batch, error, .. }) | Msg::QuickOps(ops::Event::Done { batch, error, .. }) = &m {
                order.push((batch.label.clone(), error.is_some()));
            }
            app.on_msg(m);
        }
    }
    let labels: Vec<&str> = order.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(labels, ["Rename 1 item", "Move 1 item", "Copy 1 item", "Rename 1 item", "Move 1 item"], "{order:?}");
    assert!(r.join("first.txt").exists() && r.join("src").join("beta.rs").exists());
    // the waiting rename found the copy's folder there: refused, nothing overwritten
    assert!(order[3].1, "renaming onto the copied folder fails: {order:?}");
    assert!(out.join("big").join("f2999.bin").exists() && r.join("Cargo.toml").exists());
    assert!(r.join("f0.bin").exists(), "the file moved out after it was copied");
    assert!(app.lane_main.is_empty() && app.lane_quick.is_empty());
}

#[test]
fn quitting_while_copying_asks_first() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    // as if a copy were running (nothing is sent: the answers are what's tested)
    app.pending = 1;
    app.progress = Some(ops::Progress { label: "Copy 462 items".into(), done: 39, total: 100, current: "Rock".into(), ..Default::default() });
    app.on_key(ch('Q'));
    assert!(!app.quit && matches!(app.mode, Mode::QuitBusy), "a popup, no quitting yet");
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("Quit while working?") && screen.contains("Copy 462 items") && screen.contains("wait until it's done"));
    // Esc: keep working
    app.on_key(key(KeyCode::Esc));
    assert!(!app.quit && matches!(app.mode, Mode::Normal) && !app.quit_when_idle);
    // w: wait; nothing is cancelled, and it quits when the work is done
    app.on_key(ch('Q'));
    app.on_key(ch('w'));
    assert!(!app.worker.cancel.load(std::sync::atomic::Ordering::Relaxed));
    app.op_done(ops::Batch::new("Copy 462 items"), None, DoneKind::Do);
    assert!(app.quit, "quits once done");
    // s: stop, then quit
    app.quit = false;
    app.quit_when_idle = false;
    app.pending = 1;
    app.on_key(ch('Q'));
    app.on_key(ch('s'));
    assert!(app.worker.cancel.load(std::sync::atomic::Ordering::Relaxed) && !app.quit);
    app.on_key(ch('Q'));
    assert!(app.quit, "asked again while stopping: quits now");
    app.worker.cancel.store(false, std::sync::atomic::Ordering::Relaxed);
    let _ = r;
}

#[test]
fn a_new_folder_leads_the_history_in_the_jump_list() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.send(Request::Create { path: r.join("sorted"), dir: true });
    settle(&mut app);
    // visited since; the history in the jump list leads with it all the same
    app.go_to(&r.join("src"));
    assert_eq!(app.history_items().first(), Some(&r.join("sorted")), "the folder just made comes first");
    // undone: gone from the list
    app.undo_last();
    settle(&mut app);
    assert!(!app.history_items().contains(&r.join("sorted")));
}

#[test]
fn words_after_the_bar_hide_hits_and_a_click_brings_them_back() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::create_dir_all(r.join("build")).unwrap();
    std::fs::write(r.join("build").join("gen.rs"), "").unwrap();
    app.on_key(ch('/'));
    type_text(&mut app, "*.rs | build/");
    wait_search(&mut app);
    let Mode::Search(s) = &app.mode else { panic!() };
    let hits: Vec<String> = s.hits.iter().map(|&i| s.paths[i].0.clone()).collect();
    assert!(!hits.is_empty() && hits.iter().all(|h| h.ends_with(".rs") && !h.starts_with("build/")), "{hits:?}");
    assert_eq!(s.hidden, vec![("build/".to_string(), 1, false)]);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(!screen.contains("hidden (") && app.hits.hidden_chips.is_empty(), "no list of them until asked");
    let screen = open_hidden_list(&mut app);
    assert!(screen.contains("hidden (1)") && screen.contains("build/") && screen.contains("1 hits"), "the list under the hits");
    let chip = app.hits.hidden_chips[0].0;
    app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: chip.x + 1, row: chip.y, modifiers: KeyModifiers::NONE });
    let Mode::Search(s) = &app.mode else { panic!() };
    assert_eq!(s.input.text(), "*.rs", "the word and the bar are gone");
    assert!(s.hidden.is_empty() && s.hits.iter().any(|&i| s.paths[i].0 == "build/gen.rs"), "shown again");
}

#[test]
fn a_new_order_lights_up_in_the_bottom_border() {
    let (_d, mut app) = fixture();
    app.on_key(ch('/'));
    wait_search(&mut app);
    assert!(app.lit(Lit::Sort).is_none());
    app.on_key(ch('S'));
    assert!(app.lit(Lit::Sort).is_some() && app.animating(), "lit, and drawn again while it fades");
    // in the list too (S and I), not only in the search
    let (_d, mut app) = fixture();
    app.on_key(ch('S'));
    assert!(app.lit(Lit::Sort).is_some() && app.animating());
    app.lit.clear();
    app.on_key(ch('I'));
    assert!(app.lit(Lit::Sort).is_some());
    // hidden files: the same light, on "hidden shown" and the count
    app.on_key(ch('H'));
    assert!(app.lit(Lit::Hidden).is_some());
    assert_eq!(crate::ui::lit_color(&app, Lit::Hidden, crate::theme::OVERLAY0), crate::theme::PEACH, "just changed: orange");
    app.lit.clear();
    assert_eq!(crate::ui::lit_color(&app, Lit::Hidden, crate::theme::OVERLAY0), crate::theme::OVERLAY0);
}

/// Click "n hidden" in the search's bottom border; the screen after.
fn open_hidden_list(app: &mut App) -> String {
    let draw = |app: &mut App| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        term.backend().buffer().clone()
    };
    let b = draw(app);
    let r = app.hits.hidden_count.expect("a count to click");
    let under: String = (r.x..r.x + r.width).map(|x| b[(x, r.y)].symbol().to_string()).collect();
    assert!(under.contains("hidden") || under.contains("ignoring"), "the click lands on the count: {under:?}");
    app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 1, row: r.y, modifiers: KeyModifiers::NONE });
    draw(app).content().iter().map(|c| c.symbol()).collect()
}

#[test]
fn skipped_folders_are_never_read_and_the_search_says_so() {
    let (d, mut app) = fixture();
    let r = root(&d);
    for f in ["node_modules/lib/a.js", "target/debug/b.js", "src/c.js"] {
        std::fs::create_dir_all(r.join(f).parent().unwrap()).unwrap();
        std::fs::write(r.join(f), "").unwrap();
    }
    let hits = |app: &mut App| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        let Mode::Search(s) = &app.mode else { panic!() };
        let mut hits: Vec<String> = s.hits.iter().map(|&i| s.paths[i].0.clone()).collect();
        hits.sort();
        (hits, screen)
    };
    // the default: node_modules
    app.on_key(ch('/'));
    type_text(&mut app, "*.js");
    wait_search(&mut app);
    let (found, screen) = hits(&mut app);
    assert_eq!(found, ["src/c.js", "target/debug/b.js"]);
    assert!(screen.contains("ignoring some ▴"), "said, not silent");
    assert!(open_hidden_list(&mut app).contains("ignoring node_modules (not read)"));
    app.on_key(key(KeyCode::Esc));
    app.go_to(&r);
    // a list of one's own replaces it
    app.cfg.search_skip = vec!["target/".into()];
    app.on_key(ch('/'));
    type_text(&mut app, "*.js");
    wait_search(&mut app);
    let (found, screen) = hits(&mut app);
    assert_eq!(found, ["node_modules/lib/a.js", "src/c.js"]);
    assert!(screen.contains("ignoring target (not read)") && !screen.contains("node_modules (not read)"), "the list stays open");
}

#[test]
fn folders_hidden_in_the_config_are_counted_and_can_be_shown() {
    let (d, mut app) = fixture();
    let r = root(&d);
    for f in ["junk/a.log", "junk/b.log", "deep/notes/c.log", "keep.log"] {
        std::fs::create_dir_all(r.join(f).parent().unwrap()).unwrap();
        std::fs::write(r.join(f), "").unwrap();
    }
    // a name everywhere, and a place on disk
    app.cfg.search_hide = vec!["junk/".into(), format!("{}/deep/", r.display())];
    app.on_key(ch('/'));
    type_text(&mut app, "*.log");
    wait_search(&mut app);
    let Mode::Search(s) = &app.mode else { panic!() };
    let hits: Vec<String> = s.hits.iter().map(|&i| s.paths[i].0.clone()).collect();
    assert_eq!(hits, ["keep.log"]);
    assert_eq!(s.hidden, vec![("junk/".to_string(), 2, true), (format!("{}/deep/", r.display()), 1, true)]);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("· 3 hidden ▴"), "the total at the bottom");
    let shown = open_hidden_list(&mut app);
    assert!(shown.contains("junk/"));
    // a click shows them for this search; the query and the config stay
    let chip = app.hits.hidden_chips[0].0;
    app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: chip.x + 1, row: chip.y, modifiers: KeyModifiers::NONE });
    let Mode::Search(s) = &app.mode else { panic!() };
    assert_eq!(s.input.text(), "*.log");
    assert_eq!(s.hits.len(), 3, "junk shown again");
    assert_eq!(app.cfg.search_hide.len(), 2);
    // searching inside a hidden place: on purpose, nothing hidden
    app.on_key(key(KeyCode::Esc));
    app.go_to(&r.join("deep"));
    app.on_key(ch('/'));
    type_text(&mut app, "*.log");
    wait_search(&mut app);
    let Mode::Search(s) = &app.mode else { panic!() };
    assert_eq!(s.hits.len(), 1);
}

#[cfg(windows)]
#[test]
fn a_link_windows_wont_list_shows_where_it_leads() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // like C:\Programme: a junction to a folder, listing it denied to everyone
    let (link, target) = (r.join("Programme"), r.join("src"));
    let run = |cmd: &str, args: &[&std::ffi::OsStr]| std::process::Command::new(cmd).args(args).output().unwrap().status.success();
    assert!(run("cmd", &["/C".as_ref(), "mklink".as_ref(), "/J".as_ref(), link.as_os_str(), target.as_os_str()]));
    assert!(run("icacls", &[link.as_os_str(), "/deny".as_ref(), "*S-1-1-0:(RD)".as_ref()]));
    assert!(std::fs::read_dir(&link).is_err(), "listing it is denied");
    app.go_to(&link);
    assert_eq!(crate::ops::real_path(&app.cwd).unwrap(), crate::ops::real_path(&target).unwrap());
    assert!(app.error.is_none() && app.entries.iter().any(|e| e.name == "main.rs"));
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("Programme is a link")));
    // back: where it was, not the link again
    app.on_key(key(KeyCode::Left));
    assert_ne!(app.cwd, link);
    run("icacls", &[link.as_os_str(), "/remove:d".as_ref(), "*S-1-1-0".as_ref()]);
}

#[test]
fn ctrl_g_ctrl_c_and_p_in_the_search_take_the_selected_hits_or_the_focused_one() {
    let (_d, mut app) = fixture();
    let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    let msg = |app: &App| app.message.as_ref().map(|m| m.0.clone()).unwrap_or_default();
    let stays = |app: &App| matches!(&app.mode, Mode::Search(s) if s.input.text() == "*.rs");
    app.on_key(ch('/'));
    type_text(&mut app, "*.rs");
    wait_search(&mut app);
    // nothing selected: the focused hit, and the search stays with its query
    app.on_key(ctrl('g'));
    assert_eq!(msg(&app).matches(".rs").count(), 1, "{}", msg(&app));
    assert!(stays(&app));
    app.on_key(ctrl('c'));
    assert!(msg(&app).starts_with("1 file on the clipboard"), "{}", msg(&app));
    app.on_key(ch('P'));
    assert!(msg(&app).contains("1 path"), "{}", msg(&app));
    assert!(stays(&app));
    // both selected (in different folders): both
    app.on_key(key(KeyCode::Char(' ')));
    app.on_key(key(KeyCode::Char(' ')));
    app.on_key(ctrl('g'));
    assert!(msg(&app).contains("beta.rs") && msg(&app).contains("main.rs"), "{}", msg(&app));
    app.on_key(ctrl('c'));
    assert!(msg(&app).starts_with("2 files on the clipboard"), "{}", msg(&app));
    app.on_key(ch('P'));
    assert!(msg(&app).contains("2 path"), "{}", msg(&app));
    assert!(stays(&app), "nothing typed into the query either");
}

#[test]
fn deep_hits_fold_in_the_middle_and_the_preview_names_the_folder() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let deep = "project/build/output/linux-x64/release/package/share/doc/licenses";
    std::fs::create_dir_all(r.join(deep)).unwrap();
    std::fs::write(r.join(deep).join("EULA.pdf"), "").unwrap();
    app.on_key(ch('/'));
    type_text(&mut app, "*.pdf");
    wait_search(&mut app);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("project/build/") && screen.contains("…") && screen.contains("licenses/EULA.pdf"), "start, …, end");
    assert!(screen.contains("Folder"), "the whole folder in the preview");
}

#[test]
fn tab_opens_two_panels_with_this_list_on_the_left() {
    let (d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
    let r = root(&d);
    // one list, on a file: Tab opens a second here, on the right; this one stays left, active
    let file = app.view.iter().position(|&i| !app.entries[i].is_dir).unwrap();
    app.cursor = file;
    app.on_key(key(KeyCode::Tab));
    assert_eq!(app.panel.as_ref().map(|p| p.dir.clone()), Some(r.clone()));
    assert!(app.active_left);
    assert_eq!(app.cwd, r);
    // with two: Tab switches
    app.go_to(&r.join("src"));
    app.on_key(key(KeyCode::Tab));
    assert_eq!((app.cwd.clone(), app.panel.as_ref().unwrap().dir.clone()), (r.clone(), r.join("src")));
    // back to one list (Esc); on a folder: Tab opens that folder as the other list
    app.on_key(key(KeyCode::Esc));
    assert!(app.panel.is_none());
    let src = app.view.iter().position(|&i| app.entries[i].name == "src").unwrap();
    app.cursor = src;
    app.on_key(key(KeyCode::Tab));
    assert_eq!(app.panel.as_ref().map(|p| p.dir.clone()), Some(r.join("src")));
    assert_eq!(app.cwd, r);
}

#[test]
fn ctrl_x_swaps_the_sides_of_two_panels() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // one list: says how to get two
    app.on_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    assert!(app.panel.is_none() && app.message.as_ref().is_some_and(|m| m.0.contains("tab opens")));
    app.open_panel(&r.join("src"));
    assert!(app.active_left);
    let (cwd, focus) = (app.cwd.clone(), app.focused().map(|e| e.name.clone()));
    app.on_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    // the same list, still active, now on the right; the other one on the left
    assert!(!app.active_left);
    assert_eq!((app.cwd.clone(), app.focused().map(|e| e.name.clone())), (cwd, focus));
    assert_eq!(app.panel.as_ref().unwrap().dir, r.join("src"));
    app.on_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    assert!(app.active_left);
}

#[test]
fn two_panels_tab_switches_and_each_keeps_its_own_state() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    for f in ["one.txt", "two.txt", "three.txt"] {
        std::fs::write(out.join(f), "o").unwrap();
    }
    app.open_panel(&out);
    let draw = |app: &mut App| {
        // the layout in place (not sliding)
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
    };
    draw(&mut app);
    let (list, panel) = (app.hits.list, app.hits.panel);
    assert!(list.x < panel.x && list.width > panel.width, "the active list on the left, wide");
    // the list here has a filter and a cursor on beta
    type_text(&mut app, "beta");
    assert_eq!(app.focused().unwrap().name, "beta.rs");
    // Tab: the other list is active, wide, on the right; m goes to the first one
    app.on_key(key(KeyCode::Tab));
    assert_eq!(app.cwd, out);
    assert!(app.filter.is_empty(), "the other list's own filter (none)");
    draw(&mut app);
    assert!(app.hits.list.x > app.hits.panel.x && app.hits.list.width > app.hits.panel.width, "the wide one moved");
    assert_eq!(app.target_dir(), r);
    assert_eq!(app.panel.as_ref().unwrap().filter, "beta", "kept for when it's active again");
    app.move_cursor(1);
    let here = app.focused().unwrap().name.clone();
    app.on_key(ch('M'));
    settle(&mut app);
    assert!(r.join(&here).is_file(), "moved to the other list's folder");
    // Tab back: folder, filter and cursor as they were; no visit in the history
    app.on_key(key(KeyCode::Tab));
    assert_eq!(app.cwd, r);
    assert_eq!(app.filter, "beta");
    assert_eq!(app.focused().unwrap().name, "beta.rs");
    assert!(!app.back.contains(&out), "each list keeps its own history");
    // Esc: the filter, then the panels
    app.on_key(key(KeyCode::Esc));
    assert!(app.filter.is_empty() && app.panel.is_some());
    app.on_key(key(KeyCode::Esc));
    assert!(app.panel.is_none());
}

#[test]
fn the_divider_slides_into_place() {
    let (d, mut app) = fixture();
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    // transitions on, on a clock the test moves
    app.cfg.transitions = true;
    let t0 = Instant::now();
    app.anim.clock = Some(t0);
    let cols = |app: &mut App| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        (app.hits.list, app.hits.panel)
    };
    let one = cols(&mut app).0;
    // opening: at first as with one panel, the other list not there yet
    app.open_panel(&out);
    let (list, panel) = cols(&mut app);
    assert!(app.animating());
    assert!(list.x <= one.x + 1 && panel.width <= 2, "starts from one panel: {list:?} {panel:?}");
    app.anim.clock = Some(t0 + Duration::from_secs(1));
    let (list, panel) = cols(&mut app);
    assert!(list.width > panel.width && panel.width > 20, "in place");
    let (wide, narrow) = (list.width, panel.width);
    // Tab: the divider starts where it was (the wide column on the left) and moves
    app.on_key(key(KeyCode::Tab));
    let (list, panel) = cols(&mut app);
    assert!(panel.x < list.x && panel.width > list.width, "still where it was: {list:?} {panel:?}");
    app.anim.clock = Some(t0 + Duration::from_secs(2));
    let (list, panel) = cols(&mut app);
    assert!(panel.x < list.x && list.width.abs_diff(wide) <= 1 && panel.width.abs_diff(narrow) <= 1, "moved across");
    assert!(!app.anim.busy());
}

#[test]
fn sizes_and_dates_fade_across_when_panels_switch() {
    let (d, mut app) = fixture();
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(out.join("one.txt"), "o").unwrap();
    app.cfg.transitions = true;
    let t0 = Instant::now();
    app.anim.clock = Some(t0);
    // the dates ("now") in each column, and how bright the wide one's are
    let look = |app: &mut App| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        let b = term.backend().buffer().clone();
        let text = |r: Rect| (r.y..r.y + r.height).map(|y| (r.x..r.x + r.width).map(|x| b[(x, y)].symbol().to_string()).collect::<String>()).collect::<String>();
        let (list, panel) = (app.hits.list, app.hits.panel);
        let at = (list.y..list.y + list.height).flat_map(|y| (list.x..list.x + list.width).map(move |x| (x, y))).find(|&(x, y)| b[(x, y)].symbol() == "n" && b[(x + 1, y)].symbol() == "o" && b[(x + 2, y)].symbol() == "w");
        let bright = at.map(|p| b[p].fg);
        (text(panel).contains("now"), bright)
    };
    app.open_panel(&out);
    look(&mut app);
    app.anim.clock = Some(t0 + Duration::from_secs(1));
    look(&mut app);
    app.on_key(key(KeyCode::Tab));
    // the start: the narrow one still has its dates, the wide one's are faded out
    let (narrow_dates, start) = look(&mut app);
    assert!(narrow_dates, "the dates leaving with the narrowing list");
    app.anim.clock = Some(t0 + Duration::from_secs(2));
    let (narrow_dates, end) = look(&mut app);
    assert!(!narrow_dates, "gone once in place");
    let lum = |c: Option<ratatui::style::Color>| match c {
        Some(ratatui::style::Color::Rgb(r, g, b)) => r as u32 + g as u32 + b as u32,
        _ => 0,
    };
    assert!(lum(start) < lum(end), "the wide one's dates come in: {start:?} → {end:?}");
}


#[test]
fn target_panel_takes_moves_and_swaps() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(out.join("old.txt"), "o").unwrap();
    let ctrl = |c| KeyEvent::new(c, KeyModifiers::CONTROL);
    // Ctrl+← on a folder without a panel: opens it there (nothing moves)
    assert!(app.focused().unwrap().is_dir);
    app.on_key(ctrl(KeyCode::Left));
    assert_eq!(app.panel.as_ref().unwrap().dir, r.join("src"));
    assert!(r.join("src").exists());
    app.close_panel();
    // on a file without a panel: two panels, where they were last
    type_text(&mut app, "cargo");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ctrl(KeyCode::Left));
    assert_eq!(app.panel.as_ref().map(|p| p.dir.clone()), Some(r.join("src")));
    app.close_panel();
    // (Ctrl+← left the other list on the left; a fresh pair keeps that: here on the right)
    app.active_left = true;
    app.open_panel(&out);
    assert_eq!(app.cwd, r);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("out") && screen.contains("old.txt"), "the panel shows the folder");
    assert!(screen.contains("move → out"), "the footer says where M goes");
    assert!(app.hits.panel.width > 0);
    // M moves the focused file into the panel's folder
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('M'));
    settle(&mut app);
    assert!(out.join("alpha.txt").exists() && !r.join("alpha.txt").exists());
    let p = app.panel.as_ref().unwrap();
    assert!(p.entries.iter().any(|e| e.name == "alpha.txt"), "the panel shows it");
    assert!(app.flash.contains_key(&out.join("alpha.txt")), "and it glows");
    // Tab switches: the list shows the other folder, the other list the old one
    app.selection.insert(r.join("beta.rs"));
    app.on_key(key(KeyCode::Tab));
    assert_eq!(app.cwd, out);
    assert_eq!(app.panel.as_ref().unwrap().dir, r);
    assert_eq!(app.selection.len(), 1, "the selection stays");
    // a click on the panel swaps back
    let h = app.hits.panel;
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let h = if h.width > 0 { app.hits.panel } else { h };
    app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: h.x + 1, row: h.y + 1, modifiers: KeyModifiers::NONE });
    assert_eq!(app.cwd, r);
    // Esc: first the selection, then the panel
    app.on_key(key(KeyCode::Esc));
    assert!(app.selection.is_empty() && app.panel.is_some());
    app.on_key(key(KeyCode::Esc));
    assert!(app.panel.is_none());
    // without the panel, M is "here" again
    assert_eq!(app.target_dir(), r);
    // with it on the right: Ctrl+→ on a file sends this folder there (nothing moves);
    // the active list stays active
    app.open_panel(&out);
    assert!(app.active_left);
    type_text(&mut app, "beta");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ctrl(KeyCode::Right));
    settle(&mut app);
    assert!(r.join("beta.rs").exists() && app.panel.as_ref().unwrap().dir == r && app.active_left && app.cwd == r);
    app.open_panel(&out);
    app.on_key(KeyEvent::new(KeyCode::Char('M'), KeyModifiers::SHIFT));
    settle(&mut app);
    assert!(out.join("beta.rs").exists() && !r.join("beta.rs").exists());
    // Ctrl+← (toward this list): the other's folder here; the other list keeps it, the
    // sides stay
    app.on_key(ctrl(KeyCode::Left));
    settle(&mut app);
    assert!(app.cwd == out && app.panel.as_ref().unwrap().dir == out && app.active_left);
    // on a folder, Ctrl+→: that folder goes there (nothing moves)
    app.go_to(&r);
    settle(&mut app);
    app.on_key(key(KeyCode::Home));
    assert!(app.focused().unwrap().is_dir);
    app.on_key(ctrl(KeyCode::Right));
    assert_eq!(app.panel.as_ref().unwrap().dir, r.join("src"));
    assert!(r.join("src").is_dir());
}

#[test]
fn trashing_the_last_item_keeps_the_cursor_at_the_end() {
    let (_d, mut app) = fixture();
    // src/, alpha.txt, beta.rs, Cargo.toml: on the last one
    app.on_key(key(KeyCode::End));
    let n = app.view.len();
    app.on_key(ch('D'));
    settle(&mut app);
    assert_eq!(app.view.len(), n - 1);
    assert_eq!(app.cursor, n - 2, "the one before takes its place, not the first");
    // in the middle: the next one takes its place
    app.on_key(key(KeyCode::Home));
    app.on_key(key(KeyCode::Down));
    let next = app.entries[app.view[2]].name.clone();
    app.on_key(ch('D'));
    settle(&mut app);
    assert_eq!(app.focused().unwrap().name, next);
}

#[test]
fn shift_h_in_the_search_lists_hidden_files_too() {
    let (_d, mut app) = fixture();
    app.on_key(ch('/'));
    wait_search(&mut app);
    type_text(&mut app, "hid");
    app.on_key(ch('H'));
    assert!(app.show_hidden && matches!(app.mode, Mode::Search(_)), "still searching");
    wait_search(&mut app);
    let Mode::Search(s) = &mut app.mode else { panic!() };
    s.refresh();
    assert_eq!(s.input.text(), "hid", "the query stays");
    assert!(s.hits.iter().any(|&i| s.paths[i].0 == ".hidden"));
}

#[test]
fn shift_s_sorts_search_hits() {
    let (_d, mut app) = fixture();
    app.on_key(ch('/'));
    wait_search(&mut app);
    app.on_key(ch('S'));
    let Mode::Search(s) = &app.mode else { panic!("still searching") };
    assert_eq!(s.sort_label(), "name");
    let names: Vec<String> = s.hits.iter().map(|&i| s.paths[i].0.rsplit('/').next().unwrap().to_lowercase()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    for _ in 0..4 {
        app.on_key(ch('S'));
    }
    let Mode::Search(s) = &app.mode else { panic!("still searching") };
    assert_eq!(s.sort_label(), "best match", "round again");
}


#[test]
fn quick_edit_find_bar_is_drawn() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::write(r.join("alpha.txt"), "one\ntwo one\n").unwrap();
    app.reload();
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Right));
    app.on_key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL));
    type_text(&mut app, "one");
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("Find one  1/2"), "the bar shows the text and the count");
    // Esc closes the bar, still editing (the place stays selected)
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Edit(_)));
}

#[test]
fn quick_edit_leaving_with_changes() {
    let (d, mut app) = fixture();
    let r = root(&d);
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Right));
    type_text(&mut app, "y");
    // Esc asks; y saves and leaves
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('y'));
    settle(&mut app);
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(std::fs::read_to_string(r.join("alpha.txt")).unwrap(), "yx");
    // a binary file isn't opened
    std::fs::write(r.join("beta.rs"), [0u8, 1, 2]).unwrap();
    app.reload();
    type_text(&mut app, "beta");
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Right));
    assert!(matches!(app.mode, Mode::Normal));
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("not a text file")));
}

#[test]
fn quick_edit_save_refused_when_changed_on_disk() {
    let (d, mut app) = fixture();
    let r = root(&d);
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Right));
    type_text(&mut app, "mine ");
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(r.join("alpha.txt"), "theirs").unwrap();
    app.on_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    settle(&mut app);
    assert_eq!(std::fs::read_to_string(r.join("alpha.txt")).unwrap(), "theirs", "not overwritten");
    let Mode::Edit(ed) = &app.mode else { panic!("still editing") };
    assert!(ed.dirty() && !ed.saving, "the edit is kept");
    assert!(app.message.as_ref().is_some_and(|m| m.1 && m.0.contains("changed on disk")));
}

#[test]
fn editing_a_content_search_hit_starts_at_the_match() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let text: String = (1..=30).map(|i| if i == 20 { "the needle is here\n".to_string() } else { format!("line {i}\n") }).collect();
    std::fs::write(r.join("notes.txt"), text).unwrap();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
    app.on_key(ch('/'));
    wait_search(&mut app);
    type_text(&mut app, "notes");
    app.on_key(key(KeyCode::Tab));
    type_text(&mut app, "NEEDLE");
    let t = Instant::now();
    while !matches!(&app.mode, Mode::Search(s) if s.grep_done && s.grepping() && s.hits.len() == 1 && !s.grep_hits.is_empty()) {
        app.tick();
        if let Mode::Search(s) = &mut app.mode {
            s.refresh();
        }
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        if t.elapsed() > Duration::from_secs(5) {
            let Mode::Search(s) = &app.mode else { panic!("left the search") };
            panic!("timed out: hits {:?} done {} grep {:?} query {:?}", s.hits.iter().map(|&i| s.paths[i].0.clone()).collect::<Vec<_>>(), s.grep_done, s.grep.text(), s.input.text());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    // → reads (at the match), → edits
    app.on_key(key(KeyCode::Right));
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    app.on_key(key(KeyCode::Right));
    let Mode::Edit(ed) = &app.mode else { panic!("editing") };
    assert_eq!((ed.row, ed.col), (19, 4), "on the word");
    assert_eq!(ed.top, 16, "the view the preview had (4 lines above the match)");
    assert_eq!(ed.find.as_deref(), Some("NEEDLE"));
    // the word is marked in the editor
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let buf = term.backend().buffer();
    let marked = buf.content().iter().filter(|c| c.bg == crate::theme::blend(crate::theme::PEACH, crate::theme::BASE, 0.35)).count();
    assert_eq!(marked, 6);
    // Esc: back to reading in the search
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Search(_)) && app.reading);
}

#[test]
fn done_messages_say_how_to_undo() {
    let (_d, mut app) = fixture();
    type_text(&mut app, "alpha");
    app.on_key(ch('D'));
    settle(&mut app);
    assert!(app.message.as_ref().is_some_and(|m| m.0.ends_with("· U to undo")), "{:?}", app.message);
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(app.message.as_ref().is_some_and(|m| m.0.starts_with("Undone") && m.0.ends_with("· Y to redo")), "{:?}", app.message);
}

#[test]
fn markdown_preview_maps_back_to_the_source() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let mut text = String::from("# Title\n\n");
    for i in 0..20 {
        text.push_str(&format!("Paragraph {i} starts\nand goes on\n\n"));
    }
    text.push_str("Last one with\nthe NEEDLE here\n");
    std::fs::write(r.join("doc.md"), text).unwrap();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
    app.on_key(ch('/'));
    wait_search(&mut app);
    type_text(&mut app, "doc");
    app.on_key(key(KeyCode::Tab));
    type_text(&mut app, "needle");
    let t = Instant::now();
    while !matches!(&app.mode, Mode::Search(s) if s.grep_done && !s.grep_hits.is_empty()) {
        app.tick();
        if let Mode::Search(s) = &mut app.mode {
            s.refresh();
        }
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        assert!(t.elapsed() < Duration::from_secs(5), "content search timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
    // the preview (rendered: paragraphs joined) arrives
    for _ in 0..200 {
        app.ask_preview();
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        if app.preview.as_ref().is_some_and(|p| p.line_map.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let p = r.join("doc.md");
    let shown = app.preview.as_ref().unwrap().shown_line(63);
    assert!(shown < 63, "fewer lines shown than in the source");
    app.on_key(key(KeyCode::Right));
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    app.on_key(key(KeyCode::Right));
    let Mode::Edit(ed) = &app.mode else { panic!("editing") };
    assert_eq!((ed.row, ed.col), (63, 4), "on the word, in the source");
    // back: the preview shows that part again
    app.on_key(key(KeyCode::Esc));
    assert!(app.preview_offset(&p) <= shown);
}

#[test]
fn moving_to_another_disk_copies_then_trashes_the_source() {
    // two temporary folders on different file systems, when the machine has them
    let shm = std::path::Path::new("/dev/shm");
    let (d, mut app) = fixture();
    let r = root(&d);
    let Ok(other) = tempfile::tempdir_in(shm) else { return };
    if crate::drives::same_fs(&r, other.path()) {
        return;
    }
    let stick = other.path().to_path_buf();
    app.bookmarks.add(&stick);
    app.bookmarks.set_key(0, Some(3));
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    // M 3: moved onto the other disk (copied, then the original goes to the trash)
    app.on_key(ch('M'));
    app.on_key(ch('3'));
    settle(&mut app);
    assert!(stick.join("alpha.txt").exists() && !r.join("alpha.txt").exists(), "moved across");
    // undone like every move
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(r.join("alpha.txt").exists() && !stick.join("alpha.txt").exists(), "back");
}

#[test]
fn right_reads_in_the_search_too() {
    let (_d, mut app) = fixture();
    app.on_key(ch('/'));
    type_text(&mut app, "rs");
    wait_search(&mut app);
    let first = if let Mode::Search(s) = &app.mode { s.focused() } else { None };
    assert!(first.as_ref().is_some_and(|p| p.is_file()));
    app.on_key(key(KeyCode::Right));
    assert!(app.reading);
    let mut down = key(KeyCode::Down);
    down.modifiers = KeyModifiers::SHIFT;
    app.on_key(down);
    let Mode::Search(s) = &app.mode else { panic!("still searching") };
    assert_eq!(s.cursor, 1, "Shift+↓: the next hit");
    assert!(app.reading);
    app.on_key(key(KeyCode::Left));
    assert!(!app.reading);
    assert!(matches!(app.mode, Mode::Search(_)));
}



#[test]
fn multi_rename_numbers() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.on_key(ch('A'));
    // only files: unselect src
    app.selection.remove(&r.join("src"));
    app.on_key(ch('R'));
    assert!(matches!(app.mode, Mode::MultiRename(_)));
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    type_text(&mut app, "file-$n");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    // list order: alpha.txt, beta.rs, Cargo.toml
    assert!(r.join("file-1.txt").exists());
    assert!(r.join("file-2.rs").exists());
    assert!(r.join("file-3.toml").exists());
    assert_eq!(app.selection.len(), 3);
    assert!(app.selection.contains(&r.join("file-2.rs")));
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(r.join("beta.rs").exists());
}

#[test]
fn search_and_jump() {
    let (d, mut app) = fixture();
    app.on_key(ch('/'));
    assert!(matches!(app.mode, Mode::Search(_)));
    type_text(&mut app, "main");
    wait_search(&mut app);
    // Enter opens the file with its app; the search stays
    app.on_key(key(KeyCode::Enter));
    assert!(matches!(app.mode, Mode::Search(_)));
    assert!(app.message.as_ref().is_some_and(|(t, _, _)| t.starts_with("Opened")));
    app.on_key(ch(' '));
    assert!(app.selection.contains(&root(&d).join("src/main.rs")));
    // Esc closes it at the hit's folder
    if let Mode::Search(s) = &mut app.mode {
        s.cursor = 0;
    }
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, root(&d).join("src"));
    assert_eq!(app.focused().unwrap().name, "main.rs");
}

#[test]
fn items_in_a_running_copy_are_marked_until_done() {
    let (_d, mut app) = fixture();
    let files: Vec<PathBuf> = app.entries.iter().filter(|e| !e.is_dir).take(2).map(|e| e.path.clone()).collect();
    let [a, b] = &files[..] else { panic!("two files in the fixture") };
    let name = |p: &PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
    // as if a copy of both were queued and working on the first
    app.pending = 1;
    app.lane_main.push_back(Some(files.clone()));
    app.busy_changed();
    let prog = |current: &str| ops::Progress { label: "Copy 2 items".into(), done: 1, total: 10, current: current.into(), ..Default::default() };
    app.on_msg(Msg::Ops(ops::Event::Progress(prog(&name(a)))));
    assert_eq!((app.busy(a), app.busy(b)), (Some(true), Some(false)), "the first worked on, the second waits");
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let row = screen_row(&term, &name(b));
    assert!(row.trim_start().starts_with('·') && !row.contains(&format!("{} ·", name(b))), "a dot before the waiting one's icon: {row}");
    // the next one: the first is done
    app.on_msg(Msg::Ops(ops::Event::Progress(prog(&name(b)))));
    assert_eq!((app.busy(a), app.busy(b)), (None, Some(true)));
    // all done: no marks
    app.on_msg(Msg::Ops(ops::Event::Done { batch: ops::Batch::new("Copy 2 items"), error: None, kind: DoneKind::Do, names: None }));
    assert_eq!((app.busy(a), app.busy(b)), (None, None));
}

#[test]
fn rename_setups_come_back_with_up_and_presets_after_them() {
    // (Ctrl+↑↓; plain ↑↓ go from field to field: checked at the end)
    let (d, mut app) = fixture();
    let r = root(&d);
    let dir = r.join("pics");
    std::fs::create_dir(&dir).unwrap();
    for n in ["a b.txt", "c d.txt"] {
        std::fs::write(dir.join(n), n).unwrap();
    }
    let items = vec![dir.join("a b.txt"), dir.join("c d.txt")];
    // a rename that ran: remembered
    app.rename_paths(items.clone());
    let Mode::MultiRename(dlg) = &mut app.mode else { panic!("the dialog") };
    dlg.to.set("x $n");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert_eq!(app.rename_history.last().map(|s| s.to.as_str()), Some("x $n"));
    // next time: ↑ brings it back, then the presets; ↓ back to what was typed
    let items = vec![dir.join("x 1.txt"), dir.join("x 2.txt")];
    app.rename_paths(items);
    let to = |app: &App| match &app.mode {
        Mode::MultiRename(d) => d.to.text(),
        _ => panic!("the dialog"),
    };
    assert_eq!(to(&app), "$&", "opens as always");
    app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL));
    assert_eq!(to(&app), "x $n");
    app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL));
    assert_eq!(to(&app), "$T", "then the presets");
    for _ in 0..4 {
        app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL));
    }
    assert_eq!(to(&app), "_", "the last preset: spaces to underscores");
    let Mode::MultiRename(dlg) = &app.mode else { panic!() };
    assert_eq!(dlg.setup().find, " ");
    app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL));
    assert_eq!(to(&app), "_", "stays at the end");
    for _ in 0..6 {
        app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::CONTROL));
    }
    assert_eq!(to(&app), "$&", "back to what was typed");
    // plain ↑↓: the next field and back, the text as it was
    let Mode::MultiRename(dlg) = &app.mode else { panic!() };
    assert_eq!(dlg.field, 1);
    app.on_key(key(KeyCode::Down));
    let Mode::MultiRename(dlg) = &app.mode else { panic!() };
    assert_ne!(dlg.field, 1);
    app.on_key(key(KeyCode::Up));
    let Mode::MultiRename(dlg) = &app.mode else { panic!() };
    assert_eq!(dlg.field, 1);
    assert_eq!(to(&app), "$&");
    app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT));
    assert_ne!(to(&app), "$&", "Shift+↑ recalls too");
    app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT));
    assert_eq!(to(&app), "$&");
    // from another field too
    app.on_key(key(KeyCode::Down));
    app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL));
    assert_ne!(to(&app), "$&", "Ctrl+↑ in any field");
    app.on_key(key(KeyCode::Esc));
    // kept across sessions
    app.save_session();
    let again = App::new(Config::default(), r.clone(), test_env(d.path()));
    assert_eq!(again.rename_history.last().map(|s| s.to.as_str()), Some("x $n"));
}

#[test]
fn moving_away_items_above_and_at_the_cursor_lands_on_the_next_one_left() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let dir = r.join("many");
    std::fs::create_dir(&dir).unwrap();
    for i in 1..=10 {
        std::fs::write(dir.join(format!("f{i:02}.txt")), "x").unwrap();
    }
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    app.go_to_item(&dir.join("f06.txt"));
    let t = Instant::now();
    while app.focused().map(|e| e.name.as_str()) != Some("f06.txt") && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    assert_eq!(app.focused().map(|e| e.name.as_str()), Some("f06.txt"));
    // two above it and the focused one go
    let gone: Vec<PathBuf> = ["f02.txt", "f03.txt", "f06.txt"].iter().map(|n| dir.join(n)).collect();
    app.send(Request::Move { sources: gone, dest: out, conflict: ops::Conflict::Skip, names: ops::Names::Refuse, under: None });
    settle(&mut app);
    app.reload();
    let t = Instant::now();
    while app.entries.iter().any(|e| e.name == "f02.txt") && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    assert_eq!(app.focused().map(|e| e.name.as_str()), Some("f07.txt"), "the next one, not three rows further");
}

#[test]
fn vim_keys_half_page() {
    let (_d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
    // src/, alpha.txt, beta.rs, Cargo.toml in a list of 4 rows: half a page is 2
    app.hits.list = Rect::new(0, 0, 40, 4);
    let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    app.on_key(ctrl('d'));
    assert_eq!(app.cursor, 2);
    app.on_key(ctrl('d'));
    assert_eq!(app.cursor, 3, "stops at the last row");
    app.on_key(ctrl('u'));
    assert_eq!(app.cursor, 1);
    // while typing the filter, ctrl-u clears it
    app.on_key(ch('/'));
    app.on_key(ch('b'));
    app.on_key(ctrl('u'));
    assert!(app.filter.is_empty());
}

#[cfg(unix)]
#[test]
fn the_list_says_what_is_unusual_about_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let screen = |app: &mut App| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        term.backend().buffer().content().iter().map(|c| c.symbol()).collect::<String>()
    };
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::write(r.join("deploy.sh"), "#!/bin/sh").unwrap();
    std::fs::set_permissions(r.join("deploy.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::create_dir(r.join("empty")).unwrap();
    std::fs::set_permissions(r.join("empty"), std::fs::Permissions::from_mode(0o555)).unwrap();
    app.go_to_item(&r.join("deploy.sh"));
    settle(&mut app);
    let s = screen(&mut app);
    assert!(s.contains("deploy.sh  (executable)"), "{s}");
    assert!(s.contains("Mode      rwxr-xr-x (755)"), "the preview has the whole mode");
    assert!(!s.contains("alpha.txt  ("), "a normal file: nothing");
    // after "empty" or "no files", whichever was found first (not as root)
    let root_user = unsafe { libc::geteuid() } == 0;
    let row: String = s.split("empty/").nth(1).unwrap_or("").chars().take(30).collect();
    assert!(row.contains("read-only)") || root_user, "{s}");
    // permission_marks = false: none
    app.cfg.permission_marks = false;
    let s = screen(&mut app);
    assert!(!s.contains("(executable)") && !s.contains("read-only"));
    std::fs::set_permissions(r.join("empty"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn chmod_from_the_command_line_asks_when_it_should_and_undoes() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &std::path::Path| std::fs::symlink_metadata(p).unwrap().permissions().mode() & 0o777;
    let (d, mut app) = fixture();
    let r = root(&d);
    let run = |app: &mut App, line: &str| {
        app.on_key(ch(':'));
        app.cmd.input.set(line);
        app.on_key(key(KeyCode::Enter));
    };
    std::fs::set_permissions(r.join("alpha.txt"), std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::set_permissions(r.join("beta.rs"), std::fs::Permissions::from_mode(0o644)).unwrap();
    // the selection, at once (nothing to ask)
    app.selection.insert(r.join("alpha.txt"));
    app.selection.insert(r.join("beta.rs"));
    run(&mut app, "chmod u+x");
    settle(&mut app);
    assert_eq!((mode(&r.join("alpha.txt")), mode(&r.join("beta.rs"))), (0o744, 0o744));
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("U to undo")), "{:?}", app.message);
    app.undo_last();
    settle(&mut app);
    assert_eq!(mode(&r.join("alpha.txt")), 0o644);
    // a mistake stays on the line to fix
    run(&mut app, "chmod u+q");
    assert!(matches!(app.mode, Mode::Command));
    app.on_key(key(KeyCode::Esc));
    // -R asks first; n: nothing
    app.selection.clear();
    app.go_to_item(&r.join("src"));
    run(&mut app, "chmod -R go-r");
    assert!(matches!(&app.mode, Mode::Confirm { question, .. } if question.contains("everything inside")), "asks");
    app.on_key(ch('n'));
    settle(&mut app);
    assert_eq!(mode(&r.join("src")) & 0o044, 0o044, "unchanged");
    // taking your own read permission: asks, says why
    app.go_to_item(&r.join("alpha.txt"));
    run(&mut app, "chmod u-r");
    assert!(matches!(&app.mode, Mode::Confirm { question, .. } if question.contains("your own access")));
    app.on_key(ch('y'));
    settle(&mut app);
    assert_eq!(mode(&r.join("alpha.txt")), 0o244);
    std::fs::set_permissions(r.join("alpha.txt"), std::fs::Permissions::from_mode(0o644)).unwrap();
    // from a key: the command line, waiting for the mode
    app.do_target(crate::keymap::Target::Named("chmod"));
    assert!(matches!(app.mode, Mode::Command) && app.cmd.input.text() == "chmod ");
}

#[test]
fn with_two_panels_a_selection_made_elsewhere_comes_into_the_active_list() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let out = r.join("out");
    std::fs::create_dir(&out).unwrap();
    app.open_panel(&out);
    // select alpha.txt here, then switch to the other list (out/)
    app.go_to_item(&r.join("alpha.txt"));
    app.on_key(ch(' '));
    app.on_key(key(KeyCode::Tab));
    assert_eq!(app.cwd, out);
    assert_eq!(app.target_dir(), out, "the selection is elsewhere: it comes here");
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("copy here"), "the footer says so");
    app.on_key(KeyEvent::new(KeyCode::Char('C'), KeyModifiers::SHIFT));
    settle(&mut app);
    assert!(out.join("alpha.txt").exists() && r.join("alpha.txt").exists(), "copied into the active list");
    // a selection here still goes to the other list
    app.selection.clear();
    app.go_to_item(&out.join("alpha.txt"));
    app.on_key(ch(' '));
    assert_eq!(app.target_dir(), r);
}

#[test]
fn reading_an_image_up_and_down_go_through_the_files() {
    let (d, mut app) = fixture();
    let r = root(&d);
    for f in ["photo-001.jpg", "photo-002.jpg"] {
        std::fs::write(r.join(f), "").unwrap();
    }
    app.reload();
    app.go_to_item(&r.join("photo-001.jpg"));
    app.on_key(key(KeyCode::Right));
    assert!(app.reading);
    app.on_key(key(KeyCode::Down));
    assert!(app.reading, "still reading");
    assert_eq!(app.focused().unwrap().name, "photo-002.jpg");
    app.on_key(key(KeyCode::Up));
    assert_eq!(app.focused().unwrap().name, "photo-001.jpg");
}

#[test]
fn slash_while_reading_finds_in_the_text() {
    let (d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
    let r = root(&d);
    let text: String = (0..200).map(|i| if i == 50 || i == 150 { format!("line {i} with a Needle\n") } else { format!("line {i}\n") }).collect();
    std::fs::write(r.join("long.txt"), text).unwrap();
    app.reload();
    app.go_to_item(&r.join("long.txt"));
    app.on_key(key(KeyCode::Right));
    assert!(app.reading);
    // the preview read and drawn
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    let t0 = Instant::now();
    while app.hits.preview_lines < 200 && t0.elapsed() < Duration::from_secs(5) {
        app.ask_preview();
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
    let path = r.join("long.txt");
    app.on_key(ch('/'));
    type_text(&mut app, "needle");
    let current = |app: &App| app.read_find.as_ref().and_then(|f| f.current.as_ref().map(|c| c.1));
    assert_eq!(current(&app), Some(50), "the first match as you type");
    assert!(app.preview_offset(&path) <= 50 && app.preview_offset(&path) + 5 > 40, "scrolled there");
    app.on_key(key(KeyCode::Enter));
    // n and N step (round at the ends), still reading
    app.on_key(ch('n'));
    assert_eq!(current(&app), Some(150));
    app.on_key(ch('n'));
    assert_eq!(current(&app), Some(50));
    app.on_key(ch('N'));
    assert_eq!(current(&app), Some(150));
    assert!(app.reading && matches!(app.mode, Mode::Normal));
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("2/2") && screen.contains("━"), "the bar counts, the scrollbar has ticks");
    // Esc closes the find, the next leaves reading
    app.on_key(key(KeyCode::Esc));
    assert!(app.read_find.is_none() && app.reading);
    app.on_key(key(KeyCode::Esc));
    assert!(!app.reading);
}

#[test]
fn compare_links_what_moved() {
    use crate::compare::Dir;
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(b.join("docs")).unwrap();
    let text = "a report, long enough to be told apart\n".repeat(8);
    std::fs::write(a.join("report.txt"), &text).unwrap();
    std::fs::write(b.join("docs/report.txt"), &text).unwrap();
    std::fs::write(a.join("new.txt"), "n").unwrap();
    app.go_to(&a);
    app.open_panel(&b);
    app.start_compare();
    let t0 = Instant::now();
    while !matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()) && t0.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    // moved: counted as moved, not new, and nothing proposed for it
    let t = c.tally();
    assert_eq!((t.moved, t.only_left, t.only_right), (1, 1, 0));
    assert_eq!(c.plan(true), [(1, 1, 0), (0, 0, 0)], "only the new file would be copied");
    let rep = c.outcome.as_ref().unwrap().rows.iter().find(|r| r.rel == "report.txt").unwrap().clone();
    assert_eq!(c.dir(&rep), Dir::Skip);
    // f: moved rows only (changed, then moved)
    c.show = crate::app::Show::Changed;
    c.refilter();
    app.on_key(ch('f'));
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    let listed: Vec<String> = c.view.iter().map(|&i| c.outcome.as_ref().unwrap().rows[i].rel.clone()).collect();
    assert_eq!(listed, vec!["docs".to_string(), "report.txt".to_string()]);
    // drawn, focus elsewhere (all rows, on the new file): arrows towards the other half
    c.show = crate::app::Show::All;
    c.refilter();
    c.cursor = c.view.iter().position(|&i| c.outcome.as_ref().unwrap().rows[i].rel == "new.txt").unwrap();
    let draw = |app: &mut App| -> String {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        term.backend().buffer().content.iter().map(|c| c.symbol()).collect()
    };
    let screen = draw(&mut app);
    assert!(screen.contains('↗') && screen.contains('↙') && screen.contains("1 moved"), "{screen}");
    // on the moved file: the facts say where
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    c.show = crate::app::Show::Moved;
    c.refilter();
    c.cursor = 1;
    let screen = draw(&mut app);
    assert!(screen.contains("moved: on the right as") && screen.contains("docs/report.txt") && screen.contains("the same contents"), "{screen}");
    // the focus link: a line from this half (left, below) up to the other (right, above),
    // ending in ⇥: it went inside docs/ (→ when it became that row)
    assert!(screen.contains("─╯") && screen.contains("╭─⇥") && screen.contains("tab: the other half, 1 row up"), "{screen}");
    // the same bytes: no differences to show; the file's preview instead
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert_eq!(c.diff_paths(c.focused().unwrap()), None);
    // tab: to the other half and back
    app.on_key(key(KeyCode::Tab));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.cursor == 0));
    app.on_key(key(KeyCode::Tab));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.cursor == 1));
    // a probable move (quick: not read) shows the differences of its two paths
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    let mut rep = c.focused().unwrap().clone();
    rep.moved.as_mut().unwrap().sure = false;
    assert_eq!(c.diff_paths(&rep), Some((a.join("report.txt"), b.join("docs").join("report.txt"))));
}

#[test]
fn a_sync_moves_what_moved() {
    use crate::compare::Dir;
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(b.join("docs")).unwrap();
    let text = "a report, long enough to be told apart\n".repeat(8);
    std::fs::write(a.join("report.txt"), &text).unwrap();
    std::fs::write(b.join("docs/report.txt"), &text).unwrap();
    app.go_to(&a);
    app.open_panel(&b);
    app.start_compare();
    let pump = |app: &mut App, until: &dyn Fn(&App) -> bool| {
        let t0 = Instant::now();
        while !until(app) && t0.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
    };
    pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()));
    // on the left file: < puts it where the right has it (moved on the left, the folder made)
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    c.cursor = c.view.iter().position(|&i| c.outcome.as_ref().unwrap().rows[i].rel == "report.txt").unwrap();
    let row = c.focused().unwrap().clone();
    assert_eq!((row.move_for(Dir::ToLeft), row.move_for(Dir::ToRight)), (Some(("report.txt", "docs/report.txt")), Some(("docs/report.txt", "report.txt"))));
    app.on_key(ch('<'));
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert_eq!(c.plan(false), [(0, 0, 0), (0, 0, 0)], "nothing copied");
    assert_eq!(c.moves(false).len(), 1, "the other half isn't moved twice");
    // the other half chosen too: still one move
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    c.chosen.insert("docs".into());
    c.dirs.insert("docs".into(), Dir::ToLeft);
    assert_eq!(c.moves(false).len(), 1);
    app.on_key(ch('c'));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.asking.as_ref().is_some_and(|q| q.contains("1 moved on the left") && !q.contains("trash"))), "{:?}", match &app.mode { Mode::Compare(c) => c.asking.clone(), _ => None });
    app.on_key(ch('y'));
    pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if !c.syncing && c.outcome.is_some()) && app.pending == 0);
    assert_eq!(std::fs::read_to_string(a.join("docs/report.txt")).unwrap(), text);
    assert!(!a.join("report.txt").exists(), "moved, not copied");
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert!(c.view.is_empty(), "the same now");
    // one undo: back, and the folder made for it gone
    app.on_key(ch('u'));
    pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if !c.syncing && c.outcome.is_some()) && app.pending == 0);
    assert!(a.join("report.txt").exists() && !a.join("docs").exists());
}

#[test]
fn a_rename_is_one_row_and_syncs_as_a_rename() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let bytes = "a program, long enough to be told apart\n".repeat(8);
    std::fs::write(a.join("tool.exe"), &bytes).unwrap();
    std::fs::write(b.join("tool-renamed.exe"), &bytes).unwrap();
    app.go_to(&a);
    app.open_panel(&b);
    app.start_compare();
    let pump = |app: &mut App, until: &dyn Fn(&App) -> bool| {
        let t0 = Instant::now();
        while !until(app) && t0.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
    };
    pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()));
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert_eq!(c.view.len(), 1, "one row for the rename");
    assert_eq!((c.tally().moved, c.other_half()), (1, None));
    // drawn: both names on one line, ≈ between them
    let draw = |app: &mut App| -> Vec<String> {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 12)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        let buf = term.backend().buffer();
        (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect()).collect()
    };
    let lines = draw(&mut app);
    assert!(lines.iter().any(|l| l.contains("tool.exe") && l.contains('≈') && l.contains("tool-renamed.exe")), "{lines:#?}");
    // Ctrl+X: the sides swap, and so do the names
    app.on_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert_eq!(c.focused().unwrap().rels(), ("tool-renamed.exe", "tool.exe"));
    app.on_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    // >: the right one takes the left one's name
    app.on_key(ch('>'));
    app.on_key(ch('c'));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.asking.as_ref().is_some_and(|q| q.contains("1 moved on the right"))));
    app.on_key(ch('y'));
    pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if !c.syncing && c.outcome.is_some()) && app.pending == 0);
    assert!(b.join("tool.exe").exists() && !b.join("tool-renamed.exe").exists());
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert!(c.view.is_empty(), "the same now");
}

#[test]
fn the_compare_list_grows_while_comparing() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    for i in 0..3 {
        std::fs::write(a.join(format!("only-left-{i}.txt")), "l").unwrap();
    }
    app.go_to(&a);
    app.open_panel(&b);
    app.start_compare();
    let t0 = Instant::now();
    while !matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()) && t0.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    // played again by hand: the rows as found, then the outcome
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    let o = c.outcome.take().unwrap();
    let g = c.generation;
    c.refilter();
    assert!(c.view.is_empty());
    app.on_msg(Msg::CompareFound(g, o.rows[..2].to_vec()));
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    assert_eq!(c.view.len(), 2, "listed as found");
    c.cursor = 1;
    // drawn: the rows, and how far the comparison got
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 12)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content.iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("only-left-1.txt") && screen.contains("comparing…"), "{screen}");
    // not chosen or synced before it's done
    app.on_key(ch('>'));
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("Still comparing")));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.chosen.is_empty()));
    // another run's rows: dropped
    app.on_msg(Msg::CompareFound(g + 1, o.rows.clone()));
    assert!(matches!(&app.mode, Mode::Compare(c) if c.view.len() == 2));
    // done: all of them, the cursor still on its row
    app.on_msg(Msg::Compared(g, o));
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert_eq!((c.view.len(), c.found.is_none()), (3, true));
    assert_eq!(c.focused().map(|r| r.rel.as_str()), Some("only-left-1.txt"));
    // reading the differences: Backspace steps back; again: back to the two panels
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Backspace));
    assert!(matches!(&app.mode, Mode::Compare(c) if !c.reading));
    app.on_key(key(KeyCode::Backspace));
    assert!(matches!(app.mode, Mode::Normal), "back, as in the list");
}

#[test]
fn spaces_become_bookmarks_and_history_once() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path().join("root");
    for f in ["kept", "recent"] {
        std::fs::create_dir_all(r.join(f)).unwrap();
    }
    let side = d.path().join("side");
    std::fs::create_dir_all(&side).unwrap();
    let spaces = serde_json::json!({ "slots": [null, { "root": r.join("kept"), "pinned": true, "used": 2 }, { "root": r.join("recent"), "pinned": false, "used": 3 }] });
    std::fs::write(side.join("spaces.json"), spaces.to_string()).unwrap();
    let app = App::new(Config::default(), r.clone(), test_env(d.path()));
    assert_eq!(app.bookmarks.by_key(2), Some(0), "the pinned space, with its number");
    assert_eq!(app.bookmarks.get(0).unwrap().root, r.join("kept"));
    assert!(app.back.contains(&r.join("recent")), "the unpinned space is in the history");
    assert!(!app.back.contains(&r.join("kept")));
    assert!(side.join("bookmarks.json").is_file());
}

/// The screen as one string (160 × 20).
fn screen_text(app: &mut App) -> String {
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, app)).unwrap();
    term.backend().buffer().content().iter().map(|c| c.symbol()).collect()
}

#[test]
fn jump_list_bookmarks_numbers_and_digits() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let photos = d.path().join("photos");
    std::fs::create_dir_all(photos.join("2024")).unwrap();
    app.go_to(&photos);
    app.go_to(&r);
    // ` opens it on where you are; the history below
    backtick(&mut app);
    assert!(matches!(app.mode, Mode::History(_)));
    let rows = app.jump_rows();
    assert_eq!((rows[0].kind, &rows[0].path), (JumpKind::Here, &r));
    assert_eq!((rows[1].kind, &rows[1].path), (JumpKind::Recent, &photos));
    // ↓ shows it; Insert bookmarks it, the cursor goes along to its row
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.cwd, photos);
    app.on_key(key(KeyCode::Insert));
    assert_eq!(app.bookmarks.index_of(&photos), Some(0));
    assert_eq!(app.jump_focused().unwrap().kind, JumpKind::Bookmark(0));
    assert!(!app.jump_rows().iter().any(|r| r.kind == JumpKind::Recent && r.path == photos), "not twice");
    // Shift+3 (the US layout's #) gives it number 3
    app.on_key(ch('#'));
    assert_eq!(app.bookmarks.by_key(3), Some(0));
    let s = screen_text(&mut app);
    assert!(s.contains("bookmarks ─") && s.contains("│ ▌3 ") && s.contains("photos/"), "a heading, the mark and the number: {s}");
    // ` again: closed, back where it was opened
    backtick(&mut app);
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, r);
    // inside, then away: 3 in the jump list picks the bookmark itself
    app.go_to(&photos.join("2024"));
    app.go_to(&r);
    backtick(&mut app);
    app.on_key(ch('3'));
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, photos);
    assert_eq!(app.back.last(), Some(&r), "a visit: back goes where you were");
    // Shift+3 in the list: its own folder too (a starting point, not where you were)
    app.go_to(&photos.join("2024"));
    app.go_to(&r);
    app.on_key(ch('#'));
    assert_eq!(app.cwd, photos);
    // a number no bookmark has: says so, and the list closes (the next ` opens it again)
    backtick(&mut app);
    app.on_key(ch('7'));
    assert!(matches!(app.mode, Mode::Normal));
    backtick(&mut app);
    assert!(matches!(app.mode, Mode::History(_)));
}

#[test]
fn jump_list_filtered_lists_a_bookmarked_here_once() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let a = d.path().join("alpha");
    std::fs::create_dir_all(&a).unwrap();
    app.bookmarks.add(&a);
    app.go_to(&a);
    backtick(&mut app);
    type_text(&mut app, "alp");
    let rows = app.jump_rows();
    assert_eq!(rows.iter().filter(|row| row.path == a).count(), 1, "once: {rows:?}");
    assert_eq!(rows[0].kind, JumpKind::Bookmark(0));
    assert!(screen_text(&mut app).contains("alpha/ here"), "its row says here");
    // Enter on it: stays
    app.on_key(key(KeyCode::Enter));
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, a);
    // not bookmarked: the here row stays
    app.go_to(&r);
    backtick(&mut app);
    type_text(&mut app, &r.file_name().unwrap().to_string_lossy());
    assert_eq!(app.jump_rows()[0].kind, JumpKind::Here);
}

#[test]
fn jump_list_reorder_remove_and_name() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (d.path().join("alpha"), d.path().join("beta"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    app.bookmarks.add(&a);
    app.bookmarks.add(&b);
    app.bookmarks.set_key(0, Some(1));
    backtick(&mut app);
    // on the second bookmark: Shift+↑ moves it first, the number stays with alpha
    app.on_key(key(KeyCode::Down));
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.jump_focused().unwrap().path, b);
    app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT));
    assert_eq!(app.bookmarks.list[0].root, b);
    assert_eq!(app.jump_focused().unwrap().path, b, "the cursor went along");
    assert_eq!(app.bookmarks.by_key(1), Some(1));
    // Shift+1 on beta takes the number from alpha
    app.on_key(ch('!'));
    assert_eq!(app.bookmarks.by_key(1), Some(0));
    assert_eq!(app.bookmarks.list[1].key, None);
    // F2: a name of its own; the list opens again on it
    app.on_key(key(KeyCode::F(2)));
    assert!(matches!(app.mode, Mode::Input { kind: InputKind::BookmarkName, .. }));
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    type_text(&mut app, "Second");
    app.on_key(key(KeyCode::Enter));
    assert!(matches!(app.mode, Mode::History(_)));
    assert_eq!(app.bookmarks.list[0].name(), "Second");
    assert_eq!(app.jump_focused().unwrap().label, "Second");
    // the filter finds it by that name
    type_text(&mut app, "seco");
    assert_eq!(app.jump_rows().len(), 1);
    app.on_key(key(KeyCode::Esc));
    // Delete removes it, Ctrl+Z brings it back with its number
    let i = app.jump_rows().iter().position(|r| r.path == b).unwrap();
    if let Mode::History(h) = &mut app.mode {
        h.cursor = i;
    }
    app.on_key(key(KeyCode::Delete));
    assert_eq!(app.bookmarks.index_of(&b), None);
    app.on_key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL));
    assert_eq!(app.bookmarks.index_of(&b), Some(0));
    assert_eq!(app.bookmarks.by_key(1), Some(0));
    // Ctrl+→: opens it as the other list, this one back where it was
    app.on_key(KeyEvent::new(KeyCode::Right, KeyModifiers::CONTROL));
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, r);
    assert_eq!(app.panel.as_ref().map(|p| p.dir.clone()), Some(b));
}

#[test]
fn jump_list_typed_path_goes_there() {
    let (d, mut app) = fixture();
    let r = root(&d);
    backtick(&mut app);
    type_text(&mut app, "./s");
    app.on_key(key(KeyCode::Tab));
    assert!(matches!(&app.mode, Mode::History(h) if h.filter == "./src/"));
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.cwd, r.join("src"));
    // digits are part of a path; a folder that isn't there: said, stays open
    backtick(&mut app);
    type_text(&mut app, "../2024");
    assert!(matches!(&app.mode, Mode::History(h) if h.filter == "../2024"));
    assert!(screen_text(&mut app).contains("2024 not found") || screen_text(&mut app).contains("2024/ not found"));
    app.on_key(key(KeyCode::Enter));
    assert!(matches!(app.mode, Mode::History(_)), "stays open to fix the path");
}

#[test]
fn m_with_one_panel_picks_where_in_the_jump_list() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let dest = r.join("archive/2024/newsletters");
    std::fs::create_dir_all(&dest).unwrap();
    app.folder_index.folders.insert(dest.clone(), 0);
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    // M on the focused file: the jump list, saying what Enter does
    app.on_key(ch('M'));
    assert!(matches!(&app.mode, Mode::History(h) if h.send.as_ref().is_some_and(|s| s.moving && s.sources == [r.join("alpha.txt")])));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("Move alpha.txt to") && screen.contains("enter move here"), "{screen}");
    // a few letters find the folder; Enter moves it there and the list is back here
    type_text(&mut app, "newsl");
    let at = app.jump_rows().iter().position(|row| row.path == dest).unwrap();
    if let Mode::History(h) = &mut app.mode {
        h.cursor = at;
    }
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, r);
    assert!(dest.join("alpha.txt").exists() && !r.join("alpha.txt").exists());
    // undone like every move
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(r.join("alpha.txt").exists());
}

#[test]
fn c_sends_to_a_bookmark_by_its_digit_and_esc_cancels() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let shelf = r.join("shelf");
    std::fs::create_dir(&shelf).unwrap();
    app.bookmarks.add(&shelf);
    app.bookmarks.set_key(0, Some(3));
    type_text(&mut app, "beta");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch(' '));
    // Esc: nothing copied
    app.on_key(ch('C'));
    assert!(matches!(&app.mode, Mode::History(h) if h.send.as_ref().is_some_and(|s| !s.moving)));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.pending, 0);
    // C 3: copied into bookmark 3 at once, here stays
    app.on_key(ch('C'));
    app.on_key(ch('3'));
    settle(&mut app);
    assert_eq!(app.cwd, r);
    assert!(shelf.join("beta.rs").exists() && r.join("beta.rs").exists());
}

/// `` ` `` as a hand presses it: never right after the last one (that would be a dead
/// key's echo).
fn backtick(app: &mut App) {
    app.backtick_at = None;
    app.on_key(ch('`'));
}

#[test]
fn a_doubled_backtick_is_one_press() {
    let (_d, mut app) = fixture();
    // US-International: pressed twice, the dead key sends two at once
    backtick(&mut app);
    app.on_key(ch('`'));
    assert!(matches!(app.mode, Mode::History(_)), "opened, not closed again");
    backtick(&mut app);
    app.on_key(ch('`'));
    assert!(matches!(app.mode, Mode::Normal), "closed, not opened again");
}


#[test]
fn bookmarks_remember_the_place_inside() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // W bookmarks src (at the end, no number); going deeper is remembered
    app.go_to(&r.join("src"));
    app.on_key(ch('W'));
    assert_eq!(app.bookmarks.index_of(&r.join("src")), Some(0));
    assert!(app.message.as_ref().is_some_and(|m| m.0.starts_with("Bookmarked src")), "{:?}", app.message);
    app.on_key(ch('W'));
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("already")), "{:?}", app.message);
    assert_eq!(app.bookmarks.list.len(), 1);
    std::fs::create_dir(r.join("src/deep")).unwrap();
    app.go_to(&r.join("src/deep"));
    app.go_to(&r);
    // the jump list: passing over it (which shows src) leaves the place it remembers
    backtick(&mut app);
    type_text(&mut app, "sr");
    assert!(app.filter.is_empty(), "the jump list's text stays in the jump list");
    assert_eq!(app.jump_focused().unwrap().kind, JumpKind::Bookmark(0));
    app.history_follow();
    assert_eq!(app.cwd, r.join("src"), "the bookmark itself is shown");
    app.on_key(key(KeyCode::Esc));
    // (the first Esc clears the text)
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, r);
    // Enter on it: the bookmark itself, not the place inside
    backtick(&mut app);
    jump_down_to(&mut app, JumpKind::Bookmark(0));
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.cwd, r.join("src"));
    assert!(matches!(app.mode, Mode::Normal));
    assert!(app.filter.is_empty());
}

#[test]
fn shift_digit_goes_to_a_bookmark_and_never_moves_anything() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let deep = r.join("src/deep");
    std::fs::create_dir(&deep).unwrap();
    let i = app.bookmarks.add(&r.join("src"));
    app.bookmarks.set_key(i, Some(1));
    app.go_to(&deep);
    app.go_to(&r);
    // something selected: Shift+1 (the US layout's !) goes, nothing moves
    type_text(&mut app, "alpha");
    app.on_key(ch(' '));
    app.on_key(ch('!'));
    assert_eq!(app.cwd, r.join("src"), "a starting point: its own folder, not where you were in it");
    // Ctrl+Shift+1 sends nothing any more
    app.go_to(&r);
    app.on_key(KeyEvent::new(KeyCode::Char('!'), KeyModifiers::CONTROL | KeyModifiers::SHIFT));
    settle(&mut app);
    assert!(r.join("alpha.txt").exists() && !r.join("src/alpha.txt").exists());
    // the digit with Shift reported (kitty keyboard protocol) goes too
    app.on_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::SHIFT));
    assert_eq!(app.cwd, r.join("src"), "where you were last inside it: its own folder");
    // a number without a bookmark: said, nothing happens
    app.on_key(ch('@'));
    assert_eq!(app.cwd, r.join("src"), "nothing happens");
}

#[test]
fn vim_shift_digit_goes_plain_digit_does_nothing_and_minus_goes_back() {
    let (d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
    let r = root(&d);
    let src = r.join("src");
    let i = app.bookmarks.add(&src);
    app.bookmarks.set_key(i, Some(2));
    // a plain digit: nothing (it says where the bookmarks are)
    app.on_key(ch('2'));
    assert_eq!(app.cwd, r);
    // Shift+2 (the US layout's @): there, nothing moved
    app.on_key(ch('j'));
    app.on_key(ch(' '));
    app.on_key(ch('@'));
    settle(&mut app);
    assert_eq!(app.cwd, src);
    assert_eq!(std::fs::read_dir(&src).unwrap().count(), 1, "only main.rs");
    // -: the folder before, and again back
    app.on_key(ch('-'));
    assert_eq!(app.cwd, r);
    app.on_key(ch('-'));
    assert_eq!(app.cwd, src);
    app.on_key(ch('-'));
    assert_eq!(app.cwd, r);
}

#[test]
fn the_jump_key_is_the_key_above_tab_of_the_layout() {
    let (_d, mut app) = fixture_with(Config { keyboard_layout: "de".into(), ..Config::default() });
    assert_eq!(app.jump_key, '^');
    app.on_key(ch('`'));
    assert!(matches!(app.mode, Mode::Normal), "a backtick isn't it on a German layout");
    app.on_key(ch('^'));
    assert!(matches!(app.mode, Mode::History(_)));
    // a dead key pressed twice: ^^ is one press
    app.on_key(ch('^'));
    assert!(matches!(app.mode, Mode::History(_)));
}

/// In the jump list: ↓ until the focused row is `kind` (looking at each on the way).
fn jump_down_to(app: &mut App, kind: JumpKind) {
    for _ in 0..20 {
        if app.jump_focused().is_some_and(|r| r.kind == kind) {
            return;
        }
        app.on_key(key(KeyCode::Down));
    }
    panic!("no {kind:?} row");
}

#[test]
fn the_selection_box_shows_what_is_out_of_sight() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let draw = |app: &mut App| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        term.backend().buffer().content().iter().map(|c| c.symbol()).collect::<String>()
    };
    // selected here: the list is the selection, no box
    app.selection.insert(r.join("alpha.txt"));
    app.selection.insert(r.join("beta.rs"));
    assert!(!draw(&mut app).contains("Selection"));
    // elsewhere: the box, one row per item
    app.go_to(&r.join("src"));
    let s = draw(&mut app);
    assert!(s.contains("Selection") && s.contains("2 items") && s.contains("alpha.txt") && s.contains("beta.rs"), "{s}");
    // two panels with the other list on that folder: in sight again
    app.open_panel(&r);
    assert!(!draw(&mut app).contains("Selection"));
    app.close_panel();
    // more than fit: one row per folder, with counts
    for i in 0..10 {
        let p = r.join(format!("src/f{i}.txt"));
        std::fs::write(&p, "x").unwrap();
        app.selection.insert(p);
    }
    app.go_to(&r);
    let s = draw(&mut app);
    assert!(s.contains("12 items") && s.contains("src/") && !s.contains("f3.txt"), "{s}");
    // a click on an item row: its folder, on it
    app.selection.retain(|p| !p.starts_with(r.join("src")));
    app.go_to(&r.join("src"));
    draw(&mut app);
    let (row, _) = app.hits.folders.iter().find(|(_, p)| p.ends_with("beta.rs")).cloned().unwrap();
    app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: row.x + 2, row: row.y, modifiers: KeyModifiers::NONE });
    settle(&mut app);
    assert_eq!(app.cwd, r);
    assert_eq!(app.focused().unwrap().name, "beta.rs");
}

#[test]
fn the_jump_list_opens_on_the_left_and_keeps_both_lists() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.open_panel(&r.join("src"));
    assert!(app.active_left);
    backtick(&mut app);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 24)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    // both lists still there, the jump list left of them
    let (list, panel) = (app.hits.list, app.hits.panel);
    assert!(panel.width > 0, "the other list stays");
    assert!(list.x < panel.x, "left active, right the other list");
    let row: String = (0..160).map(|x| term.backend().buffer()[(x, 0)].symbol().to_string()).collect();
    let jump = row.find("Go to").map(|b| row[..b].chars().count()).expect("jump list drawn") as u16;
    assert!(jump < list.x && jump < panel.x, "left of both lists: {text}");
}

#[test]
fn tab_opens_two_panels_on_the_side_they_were_closed() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.on_key(key(KeyCode::Tab));
    assert!(app.panel.is_some() && app.active_left, "at first: the other list on the right");
    // Tab: the other list is now on the left; Esc closes; Tab opens it on the left again
    app.on_key(key(KeyCode::Tab));
    assert!(!app.active_left);
    app.on_key(key(KeyCode::Esc));
    assert!(app.panel.is_none());
    app.on_key(key(KeyCode::Tab));
    assert!(app.panel.is_some() && !app.active_left, "on the left, as closed");
    // and so after a restart
    app.on_key(key(KeyCode::Esc));
    app.save_session();
    let again = App::new(Config::default(), r.clone(), test_env(d.path()));
    assert!(!again.active_left);
}

#[test]
fn tab_plays_no_folder_transition() {
    // switching lists isn't going into another folder: the old rows don't fade out in the
    // other column (the layout eases the change instead)
    let (d, mut app) = fixture();
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(out.join("one.txt"), "o").unwrap();
    app.cfg.transitions = true;
    app.open_panel(&out);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    assert!(!app.list_shot.is_empty());
    app.on_key(key(KeyCode::Tab));
    assert!(app.turn_from.is_none() && app.turn.is_none(), "no folder transition");
    // going into a folder still has one
    app.on_key(key(KeyCode::Tab));
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    app.go_to(&d.path().join("root").join("src"));
    assert!(app.turn_from.is_some() || app.turn.is_some(), "into a folder: the transition");
}

#[test]
fn every_panel_draws_at_any_size_and_mid_transition() {
    // each state of the layout, drawn at many window sizes, at the start, the middle and
    // the end of the transition into it: nothing panics, nothing is drawn outside
    let (d, mut app) = fixture();
    let r = root(&d);
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(out.join("one.txt"), "o").unwrap();
    std::fs::create_dir(r.join("empty-dir")).unwrap();
    app.reload();
    settle(&mut app);
    app.cfg.transitions = true;
    let t0 = Instant::now();
    let mut t = 0u64;
    let sizes = [(1u16, 1u16), (3, 2), (10, 4), (25, 6), (40, 8), (79, 12), (80, 12), (99, 20), (100, 20), (130, 24), (200, 40)];
    let mut draw_all = |app: &mut App, what: &str| {
        for (w, h) in sizes {
            for ms in [0u64, 40, 400] {
                app.anim.clock = Some(t0 + Duration::from_millis(t + ms));
                let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    term.draw(|f| crate::ui::draw(f, app)).unwrap();
                }));
                assert!(res.is_ok(), "{what} at {w}x{h}, +{ms} ms");
            }
            t += 1000;
        }
    };
    draw_all(&mut app, "one list");
    app.on_key(key(KeyCode::Down));
    app.on_key(ch(' '));
    app.on_key(key(KeyCode::Tab));
    settle(&mut app);
    draw_all(&mut app, "two lists");
    app.on_key(key(KeyCode::Tab));
    draw_all(&mut app, "two lists, right active");
    app.open_jump();
    draw_all(&mut app, "jump list with two");
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Esc));
    draw_all(&mut app, "one list again");
    app.open_jump();
    draw_all(&mut app, "jump list with one");
    app.on_key(key(KeyCode::Esc));
    app.go_to(&out);
    settle(&mut app);
    draw_all(&mut app, "a selection out of sight");
    app.on_key(key(KeyCode::Right));
    settle(&mut app);
    draw_all(&mut app, "reading a file");
    app.on_key(key(KeyCode::Left));
    app.on_key(key(KeyCode::Esc));
    app.start_search();
    draw_all(&mut app, "searching");
}

#[test]
fn columns_fade_in_as_the_list_gets_room() {
    // the size bar: where it first fits it is faint, with more room at full strength (no
    // popping in at full strength, as a transition or a resize widens the list)
    let (_d, mut app) = fixture();
    settle(&mut app);
    // (the folder sizes counted in the background change the bars: in before measuring)
    for _ in 0..30 {
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let bar_color = |app: &mut App, w: u16| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, 8)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        let b = term.backend().buffer().clone();
        (0..8).flat_map(|y| (0..w).map(move |x| (x, y))).find(|&p| b[p].symbol() == "▍").map(|p| b[p].fg)
    };
    let first = (40..120).find(|&w| bar_color(&mut app, w).is_some()).expect("the bar shows somewhere");
    let lum = |c: Option<ratatui::style::Color>| match c {
        Some(ratatui::style::Color::Rgb(r, g, b)) => r as u32 + g as u32 + b as u32,
        _ => 0,
    };
    let (faint, full) = (bar_color(&mut app, first), bar_color(&mut app, first + 20));
    assert!(lum(faint) < lum(full), "first {faint:?}, then {full:?}");
}

#[test]
fn frames_fade_between_active_and_quiet_on_tab() {
    use crate::theme::{LAVENDER, SURFACE1};
    let (d, mut app) = fixture();
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    app.cfg.transitions = true;
    let t0 = Instant::now();
    app.anim.clock = Some(t0);
    // the top-left corner of the active list's frame and of the other list's
    let corners = |app: &mut App| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        let b = term.backend().buffer().clone();
        let (list, panel) = (app.hits.list, app.hits.panel);
        (b[(list.x - 1, list.y - 1)].fg, b[(panel.x, panel.y)].fg)
    };
    app.open_panel(&out);
    corners(&mut app);
    app.anim.clock = Some(t0 + Duration::from_secs(1));
    assert_eq!(corners(&mut app), (LAVENDER, SURFACE1), "in place: the active frame lavender, the other quiet");
    app.on_key(key(KeyCode::Tab));
    assert_eq!(corners(&mut app), (SURFACE1, LAVENDER), "at first each as it was");
    app.anim.clock = Some(t0 + Duration::from_millis(1040));
    let (active, other) = corners(&mut app);
    assert!(active != SURFACE1 && active != LAVENDER && other != SURFACE1 && other != LAVENDER, "on the way: {active:?} {other:?}");
    app.anim.clock = Some(t0 + Duration::from_secs(2));
    assert_eq!(corners(&mut app), (LAVENDER, SURFACE1), "then the other way round");
}

#[test]
fn question_mark_and_f1_open_the_command_panel_and_the_footer_points_there() {
    let (_d, mut app) = fixture();
    let screen = |app: &mut App| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        let buf = term.backend().buffer().clone();
        (0..30).map(|y| (0..140).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect::<String>()
    };
    // the list's footer: a few hints and where the rest is
    let s = screen(&mut app);
    let footer = s.lines().last().unwrap();
    assert!(footer.contains(": commands") && footer.contains("filter"), "{footer}");
    assert!(!footer.contains("rename") && !footer.contains("new folder"), "the rest is in the panel: {footer}");
    for k in [ch('?'), key(KeyCode::F(1))] {
        app.mode = Mode::Normal;
        // even with a shell command's output on the line, the panel shows, choosing
        app.cmd.run = None;
        app.on_key(k);
        assert!(matches!(app.mode, Mode::Command) && app.cmd_list_shown() && app.cmd.listing);
        let s = screen(&mut app);
        assert!(s.contains("Commands") && s.contains("moving"), "{s}");
    }
    // vim-direct: what changes files without Shift there too
    let (_d, mut app) = fixture_with(Config { keys: "vim-direct".into(), ..Config::default() });
    app.on_key(ch('?'));
    app.cmd.input.set("move");
    let s = screen(&mut app);
    assert!(s.lines().any(|l| l.contains("move") && l.contains(" m F6")), "{s}");
}

#[test]
fn help_topics_open_in_the_command_panel_and_go_back() {
    use crate::app::CmdRow;
    let (_d, mut app) = fixture();
    let screen = |app: &mut App, h: u16| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, h)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        let buf = term.backend().buffer().clone();
        (0..h).map(|y| (0..140).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect::<String>()
    };
    // browsing: a "help" section with every topic
    app.on_key(ch(':'));
    let rows = app.cmd_rows();
    assert_eq!(rows.iter().filter(|r| matches!(r, CmdRow::Topic(_))).count(), crate::help::TOPICS.len());
    // typing finds one; → opens it, the page shows; ↓ scrolls; ← back to the list
    for c in "archiv".chars() {
        app.on_key(ch(c));
    }
    let at = app.cmd_choices().iter().position(|r| matches!(r, CmdRow::Topic(t) if t.name == "archives")).expect("found");
    app.cmd.pick = at;
    app.on_key(key(KeyCode::Right));
    assert_eq!(app.cmd.topic, Some("archives"));
    let s = screen(&mut app, 12);
    assert!(s.contains("Help · Archives") && s.contains("Copying out"), "{s}");
    app.on_key(key(KeyCode::Down));
    screen(&mut app, 12);
    assert_eq!(app.cmd.topic_scroll, 1);
    app.on_key(key(KeyCode::Left));
    assert_eq!(app.cmd.topic, None);
    assert!(matches!(app.mode, Mode::Command) && app.cmd.input.text() == "archiv", "back where it was");
    // a click on a topic's row opens it too
    app.cmd.input.set("");
    let s = screen(&mut app, 40);
    let &(r, name) = app.hits.topics.first().unwrap_or_else(|| panic!("a topic row shows\n{s}"));
    app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 2, row: r.y, modifiers: KeyModifiers::NONE });
    assert_eq!(app.cmd.topic, Some(name));
    // Esc: back to the list first, then out
    app.on_key(key(KeyCode::Esc));
    assert!(app.cmd.topic.is_none() && matches!(app.mode, Mode::Command));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn the_folder_index_is_read_at_start_and_kept_without_walking_when_fresh() {
    let (d, mut app) = fixture();
    // a fresh index in the state folder: read, not walked again (nothing outside the
    // temporary folder is read)
    let file = d.path().join("side/folders.txt");
    let mut ix = crate::folders::FolderIndex { walked: crate::command::now_secs(), ..Default::default() };
    ix.folders.insert(d.path().join("somewhere/new-things"), 1);
    ix.save(&file).unwrap();
    app.folders_path = Some(file.clone());
    app.start_folder_index();
    let t = Instant::now();
    while app.folder_index.folders.is_empty() && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    assert_eq!(app.folder_index.folders.len(), 1);
    // checked again soon after: still fresh, nothing started
    app.start_folder_index();
    assert!(app.folder_index.walked > 0);
    // off in the config: nothing
    let (_d2, mut off) = fixture_with(Config { folder_index: false, ..Config::default() });
    off.folders_path = Some(file);
    off.start_folder_index();
    std::thread::sleep(Duration::from_millis(50));
    while let Ok(m) = off.rx.try_recv() {
        off.on_msg(m);
    }
    assert!(off.folder_index.folders.is_empty() && off.folders_walk.is_none());
}

#[test]
fn the_jump_list_finds_folders_never_visited_in_the_folder_index() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let far = r.join("archive/2024/newsletters");
    std::fs::create_dir_all(&far).unwrap();
    // known to the index only (and one that is gone from the disk: not offered)
    app.folder_index.folders.insert(far.clone(), 0);
    app.folder_index.folders.insert(r.join("gone/news"), 0);
    backtick(&mut app);
    type_text(&mut app, "news");
    let rows = app.jump_rows();
    let found: Vec<&PathBuf> = rows.iter().filter(|r| r.kind == JumpKind::Found).map(|r| &r.path).collect();
    assert_eq!(found, [&far]);
    // drawn under "found"
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("found ") && screen.contains("newsletters/"), "{screen}");
    // Enter goes there
    let at = app.history_shown().iter().position(|p| *p == far).unwrap();
    if let Mode::History(h) = &mut app.mode {
        h.cursor = at;
    }
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.cwd, far);
}

#[test]
fn the_jump_list_goes_into_folders_and_back_out() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let photos = r.join("photos");
    std::fs::create_dir_all(photos.join("2024/summer")).unwrap();
    std::fs::create_dir_all(photos.join("2025")).unwrap();
    std::fs::create_dir_all(photos.join(".thumbs")).unwrap();
    app.show_hidden = false;
    app.bookmarks.add(&photos);
    backtick(&mut app);
    type_text(&mut app, "phot");
    let at = app.jump_rows().iter().position(|row| row.path == photos).unwrap();
    if let Mode::History(h) = &mut app.mode {
        h.cursor = at;
    }
    // →: the folder, then its subfolders (no hidden ones); the filter starts again
    app.on_key(key(KeyCode::Right));
    let rows = |app: &App| app.jump_rows().iter().map(|r| (r.kind, r.path.strip_prefix(&photos).unwrap_or(&r.path).to_string_lossy().replace('\\', "/"))).collect::<Vec<_>>();
    assert_eq!(rows(&app), [(JumpKind::Drilled, "".into()), (JumpKind::Sub, "2024".into()), (JumpKind::Sub, "2025".into())]);
    // deeper, typing filters the subfolders
    type_text(&mut app, "2024");
    assert_eq!(rows(&app).len(), 2);
    // (the cursor starts on the first folder inside: the folder gone into is the heading)
    assert_eq!(app.jump_focused().map(|r| r.kind), Some(JumpKind::Sub));
    app.on_key(key(KeyCode::Right));
    assert_eq!(rows(&app)[1], (JumpKind::Sub, "2024/summer".into()));
    assert_eq!(app.cwd, photos.join("2024/summer"), "the list shows the folder under the cursor");
    // ↑ reaches the folder itself
    app.on_key(key(KeyCode::Up));
    assert_eq!(app.jump_focused().map(|r| r.kind), Some(JumpKind::Drilled));
    assert_eq!(app.cwd, photos.join("2024"));
    // ←: back out, the cursor on the folder left and the filter as it was
    app.on_key(key(KeyCode::Left));
    assert!(matches!(&app.mode, Mode::History(h) if h.filter == "2024" && h.drill.len() == 1));
    assert_eq!(app.jump_focused().map(|r| r.path), Some(photos.join("2024")));
    app.on_key(key(KeyCode::Left));
    assert!(matches!(&app.mode, Mode::History(h) if h.filter == "phot" && h.drill.is_empty()));
    // Esc: back where it was opened
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, r);
}

#[test]
fn a_new_folder_from_the_jump_list_and_the_file_moved_into_it() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let shelf = r.join("shelf");
    std::fs::create_dir(&shelf).unwrap();
    app.bookmarks.add(&shelf);
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('M'));
    let at = app.jump_rows().iter().position(|row| row.path == shelf).unwrap();
    if let Mode::History(h) = &mut app.mode {
        h.cursor = at;
    }
    // F7: a name; Esc gives the list back unchanged
    app.on_key(key(KeyCode::F(7)));
    assert!(matches!(app.mode, Mode::Input { kind: InputKind::JumpFolder, .. }));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(&app.mode, Mode::History(h) if h.send.is_some()));
    // again, typed: made, and the list is inside it, Enter moves the file there
    app.on_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL));
    type_text(&mut app, "letters");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(shelf.join("letters").is_dir());
    assert_eq!(app.jump_focused().map(|r| (r.kind, r.path)), Some((JumpKind::Drilled, shelf.join("letters"))));
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(shelf.join("letters/alpha.txt").exists());
    assert_eq!(app.cwd, r);
}

#[test]
fn rename_edits_the_name_in_its_row() {
    let (_d, mut app) = fixture();
    type_text(&mut app, "beta");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('R'));
    assert!(matches!(app.mode, Mode::Input { kind: InputKind::Rename, .. }));
    app.on_key(key(KeyCode::Home));
    type_text(&mut app, "new-");
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 12)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let buf = term.backend().buffer();
    let line = |y: u16| (0..100).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>();
    let y = app.hits.list.y + (app.cursor - app.hits.list_offset) as u16;
    // the row holds the name being typed, where the name was; no box around it
    assert!(line(y).contains("new-beta.rs"), "{}", line(y));
    assert!(!line(y - 1).contains("Rename") && !line(y + 1).contains('╰'), "no box: {}", line(y - 1));
    // the rows around it stay
    let screen: String = (0..12).map(line).collect();
    assert!(screen.contains("alpha.txt") && screen.contains("Cargo.toml"));
    assert!(screen.contains("enter rename"));
}

#[test]
fn names_taken_docks_at_the_lists_bottom() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let out = r.join("out");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(out.join("alpha.txt"), "old").unwrap();
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch(' '));
    app.go_to(&out);
    settle(&mut app);
    app.on_key(ch('C'));
    assert!(matches!(app.mode, Mode::Conflict { .. }));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let buf = term.backend().buffer();
    let line = |y: u16| (0..140).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>();
    let list = app.hits.list;
    // its bottom frame line is the list's own bottom line; the top of the list stays
    let title = (0..30).find(|&y| line(y).contains("names taken")).expect("drawn");
    let bottom = (title..30).find(|&y| line(y).contains('╰')).unwrap();
    // (the bottom of the list's column: the selection box below the list included)
    assert_eq!(bottom, 28, "docked at the bottom, above the footer");
    assert!(title > list.y + 2, "the list's first rows stay");
    assert_eq!(buf[(list.x - 1, title)].symbol(), "╭", "as wide as the list");
}

#[test]
fn input_prompts_dock_on_the_lists_side_away_from_the_cursor() {
    let (_d, mut app) = fixture();
    app.on_key(ch('N'));
    let draw = |app: &mut App| {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        let buf = term.backend().buffer().clone();
        (0..20).find(|&y| (0..120).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>().contains("New folder")).unwrap()
    };
    // the cursor at the top: the prompt at the bottom, the focused row in view
    let y = draw(&mut app);
    assert!(y > app.hits.list.y + app.hits.list.height / 2, "at the bottom: {y}");
    assert!(app.hits.list.x > 0 && y > app.hits.list.y + 1);
}

#[test]
fn f1_in_a_mode_shows_its_keys_and_page_first_and_esc_goes_back() {
    let (_d, mut app) = fixture();
    backtick(&mut app);
    type_text(&mut app, "ro");
    app.on_key(key(KeyCode::F(1)));
    assert!(matches!(app.mode, Mode::Command));
    let rows = app.cmd_rows();
    assert!(matches!(rows[0], CmdRow::Head("jump list")));
    assert!(rows.iter().take_while(|r| !matches!(r, CmdRow::Topic(_))).any(|r| matches!(r, CmdRow::Key("enter", "stay"))));
    // its page is the first choice
    assert!(matches!(app.cmd_chosen(), Some(CmdRow::Topic(t)) if t.name == "jump-list"));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("jump list") && screen.contains("into / out"), "{screen}");
    // Esc: the jump list again, as it was
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(&app.mode, Mode::History(h) if h.filter == "ro"));
    assert!(app.mode_help.is_none() && app.mode_parked.is_none());
    // `:` later opens the panel as usual, nothing parked comes back
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Esc));
    app.open_command();
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn f1_while_renaming_offers_the_renaming_page() {
    let (_d, mut app) = fixture();
    type_text(&mut app, "beta");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('R'));
    type_text(&mut app, "x");
    app.on_key(key(KeyCode::F(1)));
    assert!(matches!(app.cmd_rows()[0], CmdRow::Head("rename")));
    assert!(matches!(app.cmd_chosen(), Some(CmdRow::Topic(t)) if t.name == "renaming"));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(&app.mode, Mode::Input { kind: InputKind::Rename, input, .. } if input.text().contains('x')));
}

#[test]
fn a_previewed_file_says_where_its_copies_are() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::create_dir_all(r.join("inbox")).unwrap();
    std::fs::create_dir_all(r.join("sorted/2024")).unwrap();
    std::fs::write(r.join("inbox/photo-001.jpg"), "same bytes").unwrap();
    std::fs::write(r.join("sorted/2024/photo-001.jpg"), "same bytes").unwrap();
    std::fs::write(r.join("inbox/photo-002.jpg"), "other byte").unwrap();
    let wait_copies = |app: &mut App, path: &Path| {
        let t = Instant::now();
        while app.copies.as_ref().is_none_or(|(p, _)| p != path) && t.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
    };
    // seen once (previewed) in its sorted place
    app.go_to(&r.join("sorted/2024"));
    settle(&mut app);
    app.ask_preview();
    wait_copies(&mut app, &r.join("sorted/2024/photo-001.jpg"));
    // the one in the inbox: also in sorted/2024
    app.go_to(&r.join("inbox"));
    settle(&mut app);
    type_text(&mut app, "001");
    app.ask_preview();
    let me = r.join("inbox/photo-001.jpg");
    wait_copies(&mut app, &me);
    assert_eq!(app.copies, Some((me.clone(), vec![r.join("sorted/2024/photo-001.jpg")])));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("Also in ─") && screen.contains("sorted/2024/") && screen.contains("  photo-001.jpg"), "{screen}");
    assert!(screen.contains("photo-001.jpg ≡"), "the row is marked");
    // :collect_copies: the collection is the file and its copy
    let ctx = app.context();
    assert!(ctx.has_copies);
    app.collect_copies();
    let c = crate::collection::the(&d.path().join("side/collections"));
    assert_eq!(crate::collection::read(&c).unwrap(), [me.clone(), r.join("sorted/2024/photo-001.jpg")]);
    // the other one (same size, other bytes): nothing
    app.on_key(key(KeyCode::Esc));
    type_text(&mut app, "002");
    app.ask_preview();
    let other = r.join("inbox/photo-002.jpg");
    wait_copies(&mut app, &other);
    assert_eq!(app.copies, Some((other, vec![])));
}

#[test]
fn find_duplicates_lists_the_groups_of_a_folder() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let pics = r.join("pics");
    for (n, b) in [("inbox/photo-001.jpg", "aaaa"), ("2024/photo-001.jpg", "aaaa"), ("2024/copy.jpg", "aaaa"), ("inbox/photo-002.jpg", "bbbb"), ("2024/other.jpg", "cccc"), (".git/objects/x", "aaaa")] {
        let p = pics.join(n);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b).unwrap();
    }
    app.go_to(&pics);
    app.go_to(&r);
    settle(&mut app);
    type_text(&mut app, "pics");
    assert_eq!(app.focused().map(|e| e.path.clone()), Some(pics.clone()));
    app.find_duplicates();
    let t = Instant::now();
    while app.cmd.run.is_none() && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    let lines = app.cmd.run.as_ref().map(|r| r.lines.clone()).expect("shown");
    assert!(lines[0].starts_with("1 groups of copies among 5 files"), "{lines:?}");
    let paths: Vec<&String> = lines.iter().filter(|l| l.starts_with("  ")).collect();
    assert_eq!(paths.len(), 3, "the three copies, not the one in .git: {lines:?}");
    assert!(app.cmd_output_shown(), "the command output shows them");
    assert!(app.has_copies.contains(&pics.join("inbox/photo-001.jpg")));
}

#[test]
fn a_collection_of_the_selection_acts_on_the_real_files() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // select across two folders
    type_text(&mut app, "alpha");
    app.on_key(ch(' '));
    app.on_key(key(KeyCode::Esc));
    app.go_to(&r.join("src"));
    settle(&mut app);
    type_text(&mut app, "main");
    app.on_key(ch(' '));
    app.on_key(key(KeyCode::Esc));
    app.collect();
    app.open_collection();
    let c = app.collection.clone().expect("opened");
    assert!(c.starts_with(d.path().join("side/collections")), "kept in the state folder");
    assert_eq!(app.cwd, c);
    assert!(app.selection.is_empty());
    let shown: Vec<PathBuf> = app.view.iter().map(|&i| app.entries[i].path.clone()).collect();
    assert_eq!(shown.len(), 2);
    assert!(shown.contains(&r.join("alpha.txt")) && shown.contains(&r.join("src/main.rs")), "the real paths");
    // each row says where it is
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 12)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("/root/src/main.rs"), "{screen}");
    // moved to a folder with the picker: the row leaves with the file
    let dest = r.join("sorted");
    std::fs::create_dir(&dest).unwrap();
    app.bookmarks.add(&dest);
    app.bookmarks.set_key(0, Some(4));
    type_text(&mut app, "alpha");
    app.on_key(ch('M'));
    app.on_key(ch('4'));
    settle(&mut app);
    assert!(dest.join("alpha.txt").exists());
    assert_eq!(app.cwd, c, "still in the collection");
    assert_eq!(crate::collection::read(&c).unwrap(), [r.join("src/main.rs")]);
    // trashed: the row stays, gone, until taken out (which leaves files alone)
    app.on_key(key(KeyCode::Esc));
    type_text(&mut app, "main");
    app.on_key(ch('D'));
    if matches!(app.mode, Mode::Confirm { .. }) {
        app.on_key(ch('y'));
    }
    settle(&mut app);
    assert!(!r.join("src/main.rs").exists());
    assert!(app.entries.iter().any(|e| e.path == r.join("src/main.rs") && e.broken), "shown as gone");
    app.uncollect();
    assert!(crate::collection::read(&c).unwrap().is_empty());
    // no new folder in a collection
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('N'));
    type_text(&mut app, "x");
    app.on_key(key(KeyCode::Enter));
    assert!(app.error.is_some() || app.message.is_some());
    assert!(!d.path().join("side/collections/x").exists());
}

#[test]
fn collections_are_in_the_jump_list_and_take_what_is_sent_to_them() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let dir = d.path().join("side/collections");
    let c = crate::collection::the(&dir);
    crate::collection::write(&c, &[r.join("beta.rs")]).unwrap();
    // M on a file, Enter on the collection's row: added, the file stays
    type_text(&mut app, "alpha");
    app.on_key(key(KeyCode::Esc));
    app.on_key(ch('M'));
    let rows = app.jump_rows();
    let at = rows.iter().position(|row| row.kind == JumpKind::Collection && row.path == c).expect("listed");
    assert_eq!(rows[at].label, "collection · 1 path");
    if let Mode::History(h) = &mut app.mode {
        h.cursor = at;
    }
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(r.join("alpha.txt").exists());
    assert_eq!(crate::collection::read(&c).unwrap(), [r.join("beta.rs"), r.join("alpha.txt")]);
    // ` and Enter on it: opened
    backtick(&mut app);
    let at = app.jump_rows().iter().position(|row| row.path == c).unwrap();
    if let Mode::History(h) = &mut app.mode {
        h.cursor = at;
    }
    app.history_follow();
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.collection.as_ref(), Some(&c));
    // ← goes back to the folder it was opened from
    app.go_up();
    assert_eq!(app.cwd, r);
    assert!(app.collection.is_none());
}

#[test]
fn the_collection_is_added_to_and_lasts_until_dropped() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // a command's paths: added (only those that exist); where you are stays
    app.cmd.show_text("find_duplicates", &r, vec!["1 groups".into(), String::new(), "4 × 2".into(), format!("  {}", r.join("alpha.txt").display()), "  ./beta.rs".into(), "  nothing-here.txt".into()]);
    app.collect();
    assert_eq!(app.cwd, r, "not opened");
    let c = crate::collection::the(&d.path().join("side/collections"));
    assert_eq!(crate::collection::name(&c), crate::collection::THE);
    assert_eq!(crate::collection::read(&c).unwrap(), [r.join("alpha.txt"), r.join("beta.rs")], "only paths that exist");
    // collected again: added to it, what it had stays (once)
    app.cmd.run = None;
    app.selection.insert(r.join("beta.rs"));
    app.selection.insert(r.join("src/main.rs"));
    app.collect();
    assert_eq!(crate::collection::read(&c).unwrap(), [r.join("alpha.txt"), r.join("beta.rs"), r.join("src/main.rs")]);
    assert!(app.selection.is_empty());
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("Added 1") && m.0.contains("1 were in it")), "{:?}", app.message);
    // in the jump list: one row, first, with how many it holds
    backtick(&mut app);
    let rows = app.jump_rows();
    assert_eq!(rows.iter().filter(|r| r.kind == JumpKind::Collection).count(), 1);
    assert!(rows.iter().find(|r| r.kind != JumpKind::Here).is_some_and(|row| row.kind == JumpKind::Collection && row.label.contains("3 paths")));
    assert!(!screen_text(&mut app).contains(".collection"), "no storage path on its row");
    app.on_key(key(KeyCode::Esc));
    // :collection opens it: each row its folder, then its name, as the search shows them
    app.open_collection();
    settle(&mut app);
    assert_eq!(app.cwd, c);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 12)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("root/src/main.rs"), "{screen}");
    assert!(!screen.contains("(in "), "{screen}");
    // its title: a flat tab, not where its file is kept
    assert!(screen.contains("≡ Collection") && !screen.contains("collection.collection"), "{screen}");
    // the command panel suggests its commands here
    let ctx = app.context();
    let here: Vec<&str> = crate::keymap::ACTIONS.iter().filter(|a| a.fits(&ctx)).map(|a| a.name).collect();
    assert!(here.contains(&"uncollect") && here.contains(&"drop_collection"), "{here:?}");
    assert!(screen_text(&mut app).contains("X uncollect"), "the footer says so");
    // X takes the focused row out (the file stays)
    let first = app.focused().unwrap().path.clone();
    app.on_key(ch('X'));
    assert_eq!(crate::collection::count(&c), 2);
    assert!(first.exists());
    crate::collection::add(&c, std::slice::from_ref(&first)).unwrap();
    app.reload();
    settle(&mut app);
    // ← back: it stays
    app.go_up();
    settle(&mut app);
    assert_eq!(app.cwd, r);
    assert_eq!(crate::collection::count(&c), 3);
    // dropped, from inside it: asks, the file to the trash, back out; U brings it back
    app.open_collection();
    settle(&mut app);
    app.drop_collection();
    assert!(matches!(&app.mode, Mode::Confirm { question, .. } if question.contains("3 paths")));
    app.on_key(ch('y'));
    settle(&mut app);
    assert!(!c.exists());
    assert_eq!(app.cwd, r, "back where it was opened");
    assert!(r.join("alpha.txt").exists(), "the files stay");
    app.on_key(ch('U'));
    settle(&mut app);
    assert_eq!(crate::collection::count(&c), 3);
}

#[test]
fn the_command_panel_scrolls_early_and_with_the_wheel() {
    let (_d, mut app) = fixture();
    app.open_help();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    let draw = |term: &mut ratatui::Terminal<ratatui::backend::TestBackend>, app: &mut App| {
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        term.backend().buffer().content.chunks(140).map(|r| r.iter().map(|c| c.symbol()).collect::<String>()).collect::<Vec<String>>()
    };
    let screen = draw(&mut term, &mut app);
    if std::env::var("SHOW").is_ok() {
        eprintln!("{}", screen.join("\n"));
    }
    assert!(screen.iter().any(|l| l.contains("┃")), "a scrollbar");
    // ↓ to near the bottom: scrolled while the chosen row is still 3 rows above the edge
    let list = app.hits.preview;
    for _ in 0..40 {
        app.on_key(key(KeyCode::Down));
        draw(&mut term, &mut app);
        let at = screen_row_of_chosen(&draw(&mut term, &mut app));
        assert!(at.is_none_or(|y| y + 3 < (list.y + list.height) as usize), "the chosen row keeps away from the bottom");
    }
    assert!(app.cmd.list_scroll > 0);
    // the wheel: scrolled back up, the chosen row moved along
    let (pick, scroll) = (app.cmd.pick, app.cmd.list_scroll);
    let wheel = |kind| MouseEvent { kind, column: list.x + 2, row: list.y + 2, modifiers: KeyModifiers::NONE };
    app.on_mouse(wheel(MouseEventKind::ScrollUp));
    assert_eq!(app.cmd.list_scroll, scroll - 3);
    for _ in 0..20 {
        app.on_mouse(wheel(MouseEventKind::ScrollUp));
        draw(&mut term, &mut app);
    }
    assert_eq!(app.cmd.list_scroll, 0);
    assert!(app.cmd.pick < pick);
    assert!(app.cmd.listing, "still choosing");
    // ↑ at the top stays in the list
    for _ in 0..60 {
        app.on_key(key(KeyCode::Up));
    }
    assert!(app.cmd.listing && app.cmd.pick == 0);
}

fn screen_row_of_chosen(screen: &[String]) -> Option<usize> {
    screen.iter().position(|l| l.contains("▌:") || l.contains("→ read"))
}

#[test]
fn wrapped_text_scrolls_by_the_rows_shown() {
    let (d, mut app) = fixture();
    // a long paragraph (many rows when wrapped) between short lines
    let long = (0..120).map(|i| format!("word{i}")).collect::<Vec<_>>().join(" ");
    std::fs::write(root(&d).join("notes.md"), format!("# Title\n\nfirst\n\n{long}\n\nlast\n")).unwrap();
    app.reload();
    app.wrap = true;
    type_text(&mut app, "notes");
    app.on_key(key(KeyCode::Esc));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 14)).unwrap();
    for _ in 0..200 {
        app.ask_preview();
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        if app.hits.preview_lines > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let r = app.hits.preview;
    let path = root(&d).join("notes.md");
    let mut step = |app: &mut App, by: isize| -> Vec<String> {
        app.scroll_preview_by(by);
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        (r.y..r.y + r.height).map(|y| (r.x..r.x + r.width).map(|x| term.backend().buffer()[(x, y)].symbol().to_string()).collect::<String>()).collect()
    };
    // one step at a time: every row moves up by exactly one, also inside the paragraph
    let mut before = step(&mut app, 0);
    let mut inside = false;
    for _ in 0..10 {
        let after = step(&mut app, 1);
        assert_eq!(after[..after.len() - 1], before[1..], "scrolled by one row");
        inside |= app.preview_sub(&path) > 0;
        before = after;
    }
    assert!(inside, "stopped inside the paragraph's rows");
    // to the end and past it: the last line stays at the bottom
    let mut end = Vec::new();
    for _ in 0..50 {
        end = step(&mut app, 3);
    }
    assert!(end.last().is_some_and(|l| l.contains("last")), "{end:?}");
    // and back to the top
    let mut top = Vec::new();
    for _ in 0..60 {
        top = step(&mut app, -3);
    }
    assert!(top[0].contains("Title"), "{top:?}");
}

#[test]
fn question_mark_opens_help_where_it_means_nothing_typed() {
    let (_d, mut app) = fixture();
    // the jump list's filter: help, and Esc gives the list back with the filter
    backtick(&mut app);
    type_text(&mut app, "sr");
    app.on_key(ch('?'));
    assert!(matches!(app.mode, Mode::Command) && app.mode_help.is_some_and(|m| m.title == "jump list"));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(&app.mode, Mode::History(h) if h.filter == "sr"));
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Esc));
    // a search pattern: typed (a glob's one character)
    app.start_search();
    type_text(&mut app, "a?c");
    assert!(matches!(&app.mode, Mode::Search(s) if s.input.text() == "a?c"));
    app.on_key(key(KeyCode::Esc));
    app.on_key(key(KeyCode::Esc));
    // a shell command: typed
    app.on_key(ch(':'));
    type_text(&mut app, "!echo ?");
    assert_eq!(app.cmd.input.text(), "!echo ?");
    // an empty command line: the list
    app.cmd.input.set("");
    app.on_key(ch('?'));
    assert!(app.cmd.listing && app.cmd.input.text().is_empty());
    app.on_key(key(KeyCode::Esc));
    // a new folder's name: help on Windows (no ? in names there), typed elsewhere
    app.on_key(ch('N'));
    app.on_key(ch('?'));
    assert_eq!(matches!(app.mode, Mode::Command), cfg!(windows));
}

#[test]
fn a_new_folder_path_makes_only_what_is_missing() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::create_dir(r.join("TestFolder")).unwrap();
    // "TestFolder/B": B in the folder that is there
    app.on_key(ch('N'));
    type_text(&mut app, "TestFolder/B");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(!app.message.as_ref().is_some_and(|m| m.1), "{:?}", app.message);
    assert!(r.join("TestFolder/B").is_dir());
    // "x/y/z": all three, and one undo takes them all (the folder that was there stays)
    app.on_key(ch('N'));
    type_text(&mut app, "x/y/z");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(r.join("x/y/z").is_dir());
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(!r.join("x").exists(), "one undo removes what was made");
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(!r.join("TestFolder/B").exists() && r.join("TestFolder").is_dir());
    // there already: said so, nothing made
    app.on_key(ch('N'));
    type_text(&mut app, "TestFolder");
    app.on_key(key(KeyCode::Enter));
    assert!(app.message.as_ref().is_some_and(|m| m.1 && m.0.contains("exists")), "{:?}", app.message);
}

#[test]
fn copying_from_a_collection_goes_to_the_other_list() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let dest = r.join("TestFolder");
    std::fs::create_dir(&dest).unwrap();
    let c = crate::collection::create(&d.path().join("side/collections"), "picked", &[r.join("alpha.txt"), r.join("src/main.rs")]).unwrap();
    app.go_to(&c);
    settle(&mut app);
    app.open_panel(&dest);
    app.active_left = true;
    // everything selected (from two folders) is in the collection shown: "here"
    app.select_all();
    assert_eq!(app.selection.len(), 2);
    assert!(app.selection_here() && !app.selection_elsewhere());
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(!screen.contains("Selection "), "no box repeating the rows: {screen}");
    assert!(!screen.contains("copy here"), "{screen}");
    // C: copied into the other list's folder, the collection unchanged
    app.on_key(ch('C'));
    // from two folders: asked; all into one
    assert!(matches!(app.mode, Mode::KeepFolders { .. }));
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(dest.join("alpha.txt").exists() && dest.join("main.rs").exists());
    assert_eq!(crate::collection::read(&c).unwrap().len(), 2);
}

#[test]
fn moving_out_of_a_collection_takes_the_rows_along() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let dest = r.join("sorted");
    std::fs::create_dir(&dest).unwrap();
    let side = d.path().join("side/collections");
    let c = crate::collection::create(&side, "picked", &[r.join("alpha.txt"), r.join("src/main.rs")]).unwrap();
    let other = crate::collection::create(&side, "also", &[r.join("src/main.rs")]).unwrap();
    // M from the collection to the other list: the files move, their rows leave it
    app.go_to(&c);
    settle(&mut app);
    app.open_panel(&dest);
    app.active_left = true;
    app.select_all();
    app.on_key(ch('M'));
    // from two folders: asked; all into one
    assert!(matches!(app.mode, Mode::KeepFolders { .. }));
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(dest.join("alpha.txt").exists() && !r.join("alpha.txt").exists(), "moved, not copied");
    assert!(crate::collection::read(&c).unwrap().is_empty());
    assert!(app.entries.is_empty(), "the list shows it at once");
    assert_eq!(crate::collection::read(&other).unwrap(), [dest.join("main.rs")], "another collection keeps it, at its new path");
    // undo: the files back where they were, and their rows
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(r.join("alpha.txt").exists());
    assert_eq!(crate::collection::read(&c).unwrap(), [r.join("alpha.txt"), r.join("src/main.rs")]);
    assert_eq!(crate::collection::read(&other).unwrap(), [r.join("src/main.rs")]);
    // redo: out again
    app.on_key(ch('Y'));
    settle(&mut app);
    assert!(crate::collection::read(&c).unwrap().is_empty());
    app.on_key(ch('U'));
    settle(&mut app);
    // the collection in the other list, a file of it moved from a folder list: it follows
    app.go_to(&r);
    settle(&mut app);
    app.open_panel(&c);
    app.send(Request::Move { sources: vec![r.join("alpha.txt")], dest: dest.clone(), conflict: ops::Conflict::Skip, names: ops::Names::Refuse, under: None });
    settle(&mut app);
    assert_eq!(crate::collection::read(&c).unwrap()[0], dest.join("alpha.txt"));
    assert!(app.panel.as_ref().unwrap().entries.iter().any(|e| e.path == dest.join("alpha.txt") && !e.broken), "the other list shows it where it is now");
}

#[test]
fn leaving_a_collection_goes_back_where_it_was_opened() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let side = d.path().join("side/collections");
    let c = crate::collection::create(&side, "picked", &[r.join("alpha.txt"), r.join("src/main.rs")]).unwrap();
    app.go_to(&r.join("src"));
    settle(&mut app);
    app.go_to(&c);
    settle(&mut app);
    // ← : back to the folder it was opened from, not to where collections are kept
    app.go_up();
    settle(&mut app);
    assert_eq!(app.cwd, r.join("src"));
    // on the row that was focused, when it is in that folder
    app.go_to(&c);
    settle(&mut app);
    app.go_to(&r);
    settle(&mut app);
    app.go_to(&c);
    settle(&mut app);
    app.cursor = app.entries.iter().position(|e| e.name == "alpha.txt").unwrap();
    app.go_up();
    settle(&mut app);
    assert_eq!(app.cwd, r);
    assert_eq!(app.focused().unwrap().name, "alpha.txt");
    // opened with nothing before it: the folder it is kept in
    app.collection_from = None;
    app.go_to(&c);
    settle(&mut app);
    app.collection_from = None;
    app.go_up();
    settle(&mut app);
    assert_eq!(app.cwd, side);
}

#[test]
fn zip_puts_files_and_folders_into_one_new_zip() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.selection.insert(r.join("alpha.txt"));
    app.selection.insert(r.join("src"));
    app.start_zip();
    // the name asked, from the folder they are in: the whole path, the name selected
    assert!(matches!(&app.mode, Mode::Input { kind: InputKind::Zip, input, .. } if input.text().ends_with("/root/root.zip") && input.selected.is_some()), "{:?}", app.message);
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    let zip = r.join("root.zip");
    assert!(zip.is_file(), "{:?}", app.message);
    assert!(r.join("alpha.txt").exists() && r.join("src/main.rs").exists(), "the originals stay");
    let mut z = ::zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
    let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
    assert!(names.contains(&"alpha.txt".to_string()) && names.contains(&"src/main.rs".to_string()), "{names:?}");
    assert!(app.selection.is_empty());
    // undo: the zip to the trash
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(!zip.exists());
    // with two lists: into the other one; a name typed without .zip gets it
    let dest = r.join("sorted");
    std::fs::create_dir(&dest).unwrap();
    app.open_panel(&dest);
    type_text(&mut app, "beta");
    app.start_zip();
    assert!(matches!(&app.mode, Mode::Input { input, target: Some(t), .. } if input.text().ends_with("/sorted/beta.zip") && *t == dest));
    // typing replaces the name; the folder stays
    for c in "code".chars() {
        app.on_key(ch(c));
    }
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(dest.join("code.zip").is_file(), "{:?}", app.message);
    // ctrl-t: the originals to the trash once the zip is checked; undo brings them back
    app.close_panel();
    settle(&mut app);
    app.cursor = app.view.iter().position(|&i| app.entries[i].name == "Cargo.toml").unwrap();
    let gamma = app.focused().unwrap().path.clone();
    app.start_zip();
    app.on_key(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL));
    settle(&mut app);
    assert!(r.join("Cargo.zip").is_file() && !gamma.exists(), "{:?}", app.message);
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(gamma.exists() && !r.join("Cargo.zip").exists());
}

#[test]
fn a_folder_picked_in_the_jump_list_starts_at_its_top_row() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let on = |app: &App| app.focused().map(|e| e.name.clone()).unwrap_or_default();
    // in root, on beta.rs; then away
    app.cursor = app.view.iter().position(|&i| app.entries[i].name == "beta.rs").unwrap();
    app.go_to(&r.join("src"));
    settle(&mut app);
    // back by a typed path in the jump list: the top row, not beta.rs
    backtick(&mut app);
    type_text(&mut app, "..");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert_eq!(app.cwd, r);
    assert_eq!(app.cursor, 0, "on {}", on(&app));
    // Esc in the jump list: back on the row you were on
    app.cursor = app.view.iter().position(|&i| app.entries[i].name == "beta.rs").unwrap();
    backtick(&mut app);
    app.on_key(key(KeyCode::Down));
    settle(&mut app);
    app.on_key(key(KeyCode::Esc));
    settle(&mut app);
    assert_eq!(app.cwd, r);
    assert_eq!(on(&app), "beta.rs");
    // Shift+digit: where you were, on the row you were on
    let i = app.bookmarks.add(&r);
    app.bookmarks.set_key(i, Some(1));
    app.go_to(&r.join("src"));
    settle(&mut app);
    app.on_key(ch('!'));
    settle(&mut app);
    assert_eq!(app.cwd, r);
    assert_eq!(on(&app), "beta.rs");
}

#[test]
fn colon_in_the_search_opens_the_commands_and_collect_takes_its_hits() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.start_search();
    type_text(&mut app, "*.rs");
    wait_search(&mut app);
    // : is not typed into the pattern: the command line, the search kept
    app.on_key(ch(':'));
    assert!(matches!(app.mode, Mode::Command));
    assert!(matches!(&app.mode_parked, Some((m, _)) if matches!(**m, Mode::Search(_))));
    // the search stays on screen (its hits, its filter), the commands beside it
    app.selection.insert(r.join("beta.rs"));
    let s = screen_text(&mut app);
    assert!(s.contains("Search below") && s.contains("*.rs") && s.contains("main.rs"), "{s}");
    assert!(s.contains("Commands") && !s.contains(" items "), "no selection box: {s}");
    assert!(s.contains("esc back to the search"), "{s}");
    app.selection.clear();
    // collect: the hits added, back in the search as it was
    type_text(&mut app, "collect");
    app.on_key(key(KeyCode::Enter));
    assert!(matches!(&app.mode, Mode::Search(s) if s.input.text() == "*.rs"), "back in the search");
    let c = crate::collection::the(&d.path().join("side/collections"));
    let got = crate::collection::read(&c).unwrap();
    assert!(got.contains(&r.join("beta.rs")) && got.contains(&r.join("src/main.rs")), "{got:?}");
    // Esc from the command line also comes back to the search
    app.on_key(ch(':'));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(&app.mode, Mode::Search(s) if s.input.text() == "*.rs"));
    // in the text looked for inside files, : is typed
    app.on_key(key(KeyCode::Tab));
    type_text(&mut app, "a:b");
    assert!(matches!(&app.mode, Mode::Search(s) if s.grep.text() == "a:b"));
}

#[test]
fn an_external_drive_shows_its_name_in_the_path_line() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let disk = |label: &str, internal| crate::drives::Drive { root: r.join("src"), label: label.into(), fs: "exfat".into(), dev: String::new(), free: 1, total: 2, read_only: false, internal };
    app.drives = vec![disk("D: ESD-USB", false)];
    app.go_to(&r.join("src"));
    settle(&mut app);
    let screen = screen_text(&mut app);
    assert!(screen.contains("D:ESD-USB/"), "{screen}");
    // a built-in disk: its letter alone
    app.drives = vec![disk("C: Windows", true)];
    let screen = screen_text(&mut app);
    assert!(screen.contains("C:/") && !screen.contains("C:Windows"), "{screen}");
}

#[test]
fn a_click_on_a_jump_row_goes_there() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.drives = vec![crate::drives::Drive { root: r.join("src"), label: "STICK".into(), fs: "vfat".into(), dev: String::new(), free: 1, total: 2, read_only: false, internal: false }];
    backtick(&mut app);
    screen_text(&mut app);
    let i = app.jump_rows().iter().position(|row| row.kind == JumpKind::Drive).unwrap();
    let at = app.hits.jump_rows.iter().find(|(_, k)| *k == i).expect("drawn").0;
    app.on_mouse(ratatui::crossterm::event::MouseEvent { kind: ratatui::crossterm::event::MouseEventKind::Down(ratatui::crossterm::event::MouseButton::Left), column: at.x + 2, row: at.y, modifiers: KeyModifiers::NONE });
    settle(&mut app);
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, r.join("src"));
}

#[test]
fn a_long_panel_name_is_shortened_in_the_footer() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let far = r.join("Keep_the-drive-with-holiday-videos");
    std::fs::create_dir(&far).unwrap();
    app.open_panel(&far);
    settle(&mut app);
    let screen = screen_text(&mut app);
    let footer = screen.lines().last().unwrap_or_default().to_string();
    assert!(!footer.contains("Keep_the-drive-with-holiday-videos") && footer.contains("move → Keep_th"), "{footer}");
}

#[test]
fn in_the_jump_list_capitals_dont_filter_q_quits_and_its_number_again_unsets_it() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.bookmarks.add(&r.join("src"));
    backtick(&mut app);
    // a capital: not into the filter
    app.on_key(ch('S'));
    assert!(matches!(&app.mode, Mode::History(h) if h.filter.is_empty()));
    // Shift+9 numbers the bookmark; again: the number goes, the bookmark stays
    jump_down_to(&mut app, JumpKind::Bookmark(0));
    let i = app.bookmarks.list.iter().position(|b| b.root == r.join("src")).unwrap();
    while !matches!(app.jump_focused().map(|r| r.kind), Some(JumpKind::Bookmark(j)) if j == i) {
        app.on_key(key(KeyCode::Down));
    }
    app.jump_set_key(9);
    assert_eq!(app.bookmarks.list[i].key, Some(9));
    app.jump_set_key(9);
    assert_eq!(app.bookmarks.list[i].key, None);
    assert!(app.bookmarks.list.iter().any(|b| b.root == r.join("src")));
    // Q quits
    app.on_key(ch('Q'));
    assert!(app.quit);
}

#[test]
fn an_external_drive_has_its_icon_in_the_number_column() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let i = app.bookmarks.add(&r.join("src"));
    app.bookmarks.set_key(i, Some(1));
    let disk = |label: &str, root: &str, internal| crate::drives::Drive { root: r.join(root), label: label.into(), fs: "exfat".into(), dev: String::new(), free: 1, total: 2, read_only: false, internal };
    app.drives = vec![disk("C: Windows", "src", true), disk("D: ESD-USB", "out", false)];
    std::fs::create_dir_all(r.join("out")).unwrap();
    backtick(&mut app);
    let screen = screen_text(&mut app);
    let icon = crate::theme::icons().drive;
    if !icon.is_empty() {
        assert!(screen.contains(&format!("{icon} D: ESD-USB")), "{screen}");
        assert!(!screen.contains(&format!("{icon} C: Windows")), "a built-in disk: none");
    }
}

#[test]
fn the_collection_can_be_replaced_and_u_brings_the_old_list_back() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let c = crate::collection::the(&d.path().join("side/collections"));
    // empty: replacing is adding, no question
    app.selection.insert(r.join("alpha.txt"));
    app.selection.insert(r.join("beta.rs"));
    app.replace_collection();
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(crate::collection::count(&c), 2);
    // not empty: a question, then only the selection is in it
    app.selection.insert(r.join("src/main.rs"));
    app.replace_collection();
    assert!(matches!(app.mode, Mode::Confirm { .. }));
    app.on_key(key(KeyCode::Char('y')));
    settle(&mut app);
    assert_eq!(crate::collection::read(&c).unwrap(), [r.join("src/main.rs")]);
    assert!(r.join("alpha.txt").exists(), "the files stay");
    // U: the old list again
    app.on_key(ch('U'));
    settle(&mut app);
    assert_eq!(crate::collection::read(&c).unwrap(), [r.join("alpha.txt"), r.join("beta.rs")]);
}

#[test]
fn trashing_from_the_search_keeps_it_and_drops_the_rows() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.start_search();
    type_text(&mut app, "*.rs");
    wait_search(&mut app);
    let before = app.search().unwrap().hits.len();
    app.selection.insert(r.join("beta.rs"));
    app.selection.insert(r.join("src/main.rs"));
    app.on_key(ch('D'));
    // several in other folders: a question, the search on screen behind it
    assert!(matches!(app.mode, Mode::Confirm { .. }), "asks");
    assert!(screen_text(&mut app).contains("*.rs"), "the search stays on screen");
    // cancelled: back in the search, nothing gone
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Search(_)));
    assert_eq!(app.search().unwrap().hits.len(), before);
    // yes: back in the search, without those rows
    app.on_key(ch('D'));
    app.on_key(key(KeyCode::Enter));
    assert!(matches!(app.mode, Mode::Search(_)));
    let s = app.search().unwrap();
    assert_eq!(s.hits.len(), before - 2);
    assert!(s.hits.iter().all(|&i| !s.paths[i].0.ends_with("beta.rs")));
    settle(&mut app);
    assert!(!r.join("beta.rs").exists());
}

#[test]
fn the_copies_of_the_focused_file_get_a_dot_in_both_panels() {
    let (d, mut app) = fixture();
    let r = root(&d);
    for dir in ["left", "right/practice"] {
        std::fs::create_dir_all(r.join(dir)).unwrap();
    }
    std::fs::write(r.join("left/clip-001.mp4"), "same bytes 1").unwrap();
    std::fs::write(r.join("left/clip-002.mp4"), "other bytes!").unwrap();
    std::fs::write(r.join("right/2026-06-16.mp4"), "same bytes 1").unwrap();
    std::fs::write(r.join("right/practice/take.mp4"), "same bytes 1").unwrap();
    std::fs::write(r.join("right/other.mp4"), "other bytes!").unwrap();
    // the subfolder's file known from earlier (previewed once)
    app.go_to(&r.join("right/practice"));
    settle(&mut app);
    app.ask_preview();
    app.go_to(&r.join("left"));
    settle(&mut app);
    app.open_panel(&r.join("right"));
    settle(&mut app);
    let me = r.join("left/clip-001.mp4");
    while app.focused().is_some_and(|e| e.path != me) {
        app.on_key(key(KeyCode::Down));
    }
    let t = Instant::now();
    while app.copies.as_ref().is_none_or(|(p, c)| *p != me || c.len() < 2) && t.elapsed() < Duration::from_secs(5) {
        app.tick();
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    // its copies, and the folder holding one; not the other files, nor itself
    for p in ["right/2026-06-16.mp4", "right/practice/take.mp4", "right/practice"] {
        assert!(app.twin(&r.join(p)), "{p}: {:?}", app.copies);
    }
    for p in ["left/clip-001.mp4", "left/clip-002.mp4", "right/other.mp4"] {
        assert!(!app.twin(&r.join(p)), "{p}");
    }
    let screen = screen_text(&mut app);
    assert!(screen.contains("•2026-06-16.mp4") && screen.contains(" other.mp4") && screen.contains(" clip-002.mp4"), "{screen}");
}

#[test]
fn collect_missing_then_copy_keeps_the_copies_at_hand() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::create_dir_all(r.join("phone")).unwrap();
    std::fs::create_dir_all(r.join("target/sorted")).unwrap();
    std::fs::write(r.join("phone/IMG_0001.jpg"), "new photo, nowhere else").unwrap();
    std::fs::write(r.join("phone/IMG_0002.jpg"), "already sorted").unwrap();
    std::fs::copy(r.join("phone/IMG_0002.jpg"), r.join("target/sorted/beach.jpg")).unwrap();
    std::fs::create_dir_all(r.join("target/inbox")).unwrap();
    app.go_to(&r.join("phone"));
    settle(&mut app);
    app.open_panel(&r.join("target"));
    settle(&mut app);
    app.collect_missing();
    let t = Instant::now();
    let c = crate::collection::the(&d.path().join("side/collections"));
    while crate::collection::count(&c) == 0 && t.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    assert_eq!(crate::collection::read(&c).unwrap(), [r.join("phone/IMG_0001.jpg")], "only what the target lacks");
    // copied from the collection into the target's inbox: the collection holds the copies
    app.close_panel();
    app.open_collection();
    settle(&mut app);
    app.send(Request::Copy { sources: vec![r.join("phone/IMG_0001.jpg")], dest: r.join("target/inbox"), conflict: Conflict::KeepBoth, names: ops::Names::Refuse, under: None });
    settle(&mut app);
    assert!(r.join("target/inbox/IMG_0001.jpg").exists() && r.join("phone/IMG_0001.jpg").exists());
    assert_eq!(crate::collection::read(&c).unwrap(), [r.join("target/inbox/IMG_0001.jpg")]);
    // undone: the copy goes, the collection holds the original again
    app.on_key(ch('U'));
    settle(&mut app);
    assert_eq!(crate::collection::read(&c).unwrap(), [r.join("phone/IMG_0001.jpg")]);
}

#[test]
fn also_in_leaves_out_copies_on_another_external_drive() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::create_dir_all(r.join("stick/backup")).unwrap();
    std::fs::create_dir_all(r.join("sorted")).unwrap();
    app.drives = vec![crate::drives::Drive { root: r.join("stick"), label: "STICK".into(), fs: "exfat".into(), dev: String::new(), free: 1, total: 2, read_only: false, internal: false }];
    let me = r.join("alpha.txt");
    while app.focused().is_some_and(|e| e.path != me) {
        app.on_key(key(KeyCode::Down));
    }
    app.copies = Some((me.clone(), vec![r.join("sorted/alpha.txt"), r.join("stick/backup/alpha.txt")]));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("sorted/") && !screen.contains("stick/backup/"), "{screen}");
}

#[test]
fn a_folder_without_files_goes_without_a_question_unless_a_hidden_file_is_in_it() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::create_dir_all(r.join("empty-tree/a/b")).unwrap();
    std::fs::create_dir_all(r.join("quiet/sub")).unwrap();
    std::fs::write(r.join("quiet/sub/.hidden"), "x").unwrap();
    app.reload();
    settle(&mut app);
    // only folders below: no question, straight to the trash
    type_text(&mut app, "empty-tree");
    app.on_key(key(KeyCode::Delete));
    assert!(!matches!(app.mode, Mode::Confirm { .. }), "nothing in it to lose");
    settle(&mut app);
    assert!(!r.join("empty-tree").exists());
    // a hidden file deep inside: asks
    app.on_key(key(KeyCode::Esc));
    type_text(&mut app, "quiet");
    app.on_key(key(KeyCode::Delete));
    assert!(matches!(app.mode, Mode::Confirm { .. }), "a hidden file counts");
}

#[test]
fn an_empty_compare_view_says_why_and_what_f_shows() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(b.join("archive")).unwrap();
    // nothing changed: one file moved into a folder, one only on the left
    std::fs::write(a.join("track-01.mp3"), "a track ".repeat(40)).unwrap();
    std::fs::copy(a.join("track-01.mp3"), b.join("archive/track-01.mp3")).unwrap();
    std::fs::write(a.join("notes.txt"), "missed").unwrap();
    app.compare_show = crate::app::Show::Changed;
    app.go_to(&a);
    app.open_panel(&b);
    app.start_compare();
    let t0 = Instant::now();
    while !matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()) && t0.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    // the view stays as chosen; the empty list says why and what the others hold
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert_eq!((c.show, c.view.len()), (crate::app::Show::Changed, 0));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 12)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content.iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("No changed files.") && screen.contains("f switches the view: 1 new · 1 moved"), "{screen}");
    assert!(screen.contains("none listed") && !screen.contains("no differences"), "{screen}");
}

#[test]
fn the_selection_shows_in_the_other_list() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(a.join("picked.txt"), "x").unwrap();
    std::fs::write(a.join("other.txt"), "x").unwrap();
    app.selection.insert(a.join("picked.txt"));
    // selected on the left, the right list active: the narrow list still marks it
    app.go_to(&b);
    app.open_panel(&a);
    settle(&mut app);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 12)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let buf = term.backend().buffer().clone();
    let row_of = |name: &str| (0..buf.area.height).find(|&y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>().contains(name)).unwrap();
    let dot_in = |y: u16| (0..buf.area.width).any(|x| buf[(x, y)].symbol() == "•" && buf[(x, y)].fg == crate::theme::YELLOW);
    assert!(dot_in(row_of("picked.txt")), "a yellow dot before the selected one");
    assert!(!dot_in(row_of("other.txt")));
}

#[test]
fn compare_takes_the_selection() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    for p in [a.join("mp3/x.mp3"), a.join("films/y.mkv"), a.join("notes/z.txt"), b.join("_mp3/x.mp3"), b.join("other/w.txt")] {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "bytes").unwrap();
    }
    app.go_to(&a);
    app.open_panel(&b);
    // one folder on each side: those two compared, whatever their names
    app.selection.extend([a.join("mp3"), b.join("_mp3")]);
    app.start_compare();
    let Mode::Compare(c) = &app.mode else { panic!() };
    assert_eq!((c.left.clone(), c.right.clone(), c.only.clone()), (a.join("mp3"), b.join("_mp3"), [None, None]));
    app.mode = Mode::Normal;
    // several on one side: that side is only those, the other whole
    app.selection.clear();
    app.selection.extend([a.join("mp3"), a.join("films")]);
    app.start_compare();
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    assert_eq!((c.left.clone(), c.right.clone()), (a.clone(), b.clone()));
    let mut left = c.only[0].clone().unwrap();
    left.sort();
    assert_eq!((left, c.only[1].clone()), (vec!["films".to_string(), "mp3".to_string()], None));
    // said in the title; Ctrl+X swaps it with the sides
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 12)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content.iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("(2 selected)"), "{screen}");
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    c.swap();
    assert!(c.only[0].is_none() && c.only[1].is_some());
}

#[test]
fn compare_one_way_and_a_read_only_side() {
    use crate::compare::Dir;
    let (d, mut app) = fixture();
    let r = root(&d);
    let (a, b) = (r.join("a"), r.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(a.join("only-left.txt"), "l").unwrap();
    std::fs::write(b.join("only-right.txt"), "r").unwrap();
    app.compare_show = crate::app::Show::ChangedNew;
    app.go_to(&a);
    app.open_panel(&b);
    app.start_compare();
    let t0 = Instant::now();
    while !matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()) && t0.elapsed() < Duration::from_secs(5) {
        if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
            app.on_msg(m);
        }
    }
    let listed = |app: &App| -> Vec<String> {
        let Mode::Compare(c) = &app.mode else { panic!() };
        c.view.iter().map(|&i| c.outcome.as_ref().unwrap().rows[i].rel.clone()).collect()
    };
    // ] only what goes to the right, [ only what goes to the left; again: both
    app.on_key(ch(']'));
    assert_eq!(listed(&app), ["only-left.txt"]);
    app.on_key(ch('['));
    assert_eq!(listed(&app), ["only-right.txt"]);
    app.on_key(ch('['));
    assert_eq!(listed(&app).len(), 2);
    // the left side read-only: nothing proposed towards it, and < says why
    let Mode::Compare(c) = &mut app.mode else { panic!() };
    c.read_only = [true, false];
    let right_only = c.outcome.as_ref().unwrap().rows.iter().find(|r| r.rel == "only-right.txt").unwrap().clone();
    assert_eq!(c.dir(&right_only), Dir::Skip);
    c.cursor = c.view.iter().position(|&i| c.outcome.as_ref().unwrap().rows[i].rel == "only-right.txt").unwrap();
    app.on_key(ch('<'));
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("left side is read-only")));
    // an empty one-way list says what hides the rest
    app.on_key(ch('['));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 12)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content.iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("Nothing goes to the left.") && screen.contains("[ shows both ways") && screen.contains("only ◀"), "{screen}");
}

#[cfg(unix)]
#[test]
fn names_the_drive_cant_hold_are_asked_about_and_can_be_collected() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::create_dir_all(r.join("stick")).unwrap();
    let icon = r.join("src/Icon\r");
    std::fs::create_dir_all(r.join("src")).unwrap();
    std::fs::write(&icon, "icon").unwrap();
    let request = Request::Copy { sources: vec![r.join("src")], dest: r.join("stick"), conflict: ops::Conflict::Skip, names: ops::Names::Refuse, under: None };
    // refused by the worker (nothing copied): asked, the paths shown
    let failed = Some("stick (exfat) can't hold 1 name: src/Icon\\r".to_string());
    app.on_msg(Msg::Ops(ops::Event::Done { batch: ops::Batch::new("Copy 1 item"), error: failed, kind: DoneKind::Do, names: Some((request, vec![icon.clone()])) }));
    assert!(matches!(app.mode, Mode::Names { .. }));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("src/Icon\\r") && screen.contains("replace what it can't hold with _") && screen.contains("[ ] collect it"), "{screen}");
    // l: collected too; esc: nothing copied, the path in the collection
    app.on_key(ch('l'));
    assert!(matches!(app.mode, Mode::Names { collect: true, .. }));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(app.mode, Mode::Normal));
    let c = crate::collection::the(&d.path().join("side/collections"));
    assert_eq!(crate::collection::read(&c).unwrap(), [icon]);
}

#[test]
fn inside_a_folder_being_copied_rows_are_marked_too() {
    let (d, mut app) = fixture();
    let v = root(&d).join("videos");
    for f in ["a/1.mov", "b/1.mov", "b/2.mov", "c.mov"] {
        std::fs::create_dir_all(v.join(f).parent().unwrap()).unwrap();
        std::fs::write(v.join(f), "x").unwrap();
    }
    let other = root(&d).join("other");
    std::fs::create_dir_all(&other).unwrap();
    // a copy of videos and other queued, now at videos/b/1.mov
    app.pending = 1;
    app.lane_main.push_back(Some(vec![v.clone(), other.clone()]));
    app.busy_changed();
    let at = |within: &str| ops::Progress { label: "Copy 2 items".into(), done: 1, total: 10, current: "videos".into(), within: within.into(), ..Default::default() };
    app.on_msg(Msg::Ops(ops::Event::Progress(at("b/1.mov"))));
    // done before it, worked on along its way, waiting after it
    assert_eq!(app.busy(&v.join("a")), None);
    assert_eq!(app.busy(&v.join("a/1.mov")), None);
    assert_eq!(app.busy(&v.join("b")), Some(true));
    assert_eq!(app.busy(&v.join("b/1.mov")), Some(true));
    assert_eq!(app.busy(&v.join("b/2.mov")), Some(false));
    assert_eq!(app.busy(&v.join("c.mov")), Some(false));
    // the queued item not reached yet: everything in it waits; outside: nothing
    std::fs::write(other.join("x.txt"), "x").unwrap();
    assert_eq!(app.busy(&other.join("x.txt")), Some(false));
    assert_eq!(app.busy(&root(&d).join("src")), None);
    // shown inside the folder: the marks in the list
    app.go_to(&v.join("b"));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let row = screen_row(&term, "2.mov");
    assert!(row.trim_start().starts_with('·'), "in the gutter: {row}");
}

#[test]
fn copying_hits_from_several_folders_asks_to_keep_their_folders() {
    let (d, mut app) = fixture();
    let r = root(&d);
    for f in ["reviews/a/rating.txt", "reviews/b/rating.txt"] {
        std::fs::create_dir_all(r.join(f).parent().unwrap()).unwrap();
        std::fs::write(r.join(f), f).unwrap();
    }
    let out = r.join("out");
    std::fs::create_dir(&out).unwrap();
    app.selection.insert(r.join("reviews/a/rating.txt"));
    app.selection.insert(r.join("reviews/b/rating.txt"));
    app.transfer_paths(app.selection.iter().cloned().collect(), out.clone(), false);
    assert!(matches!(app.mode, Mode::KeepFolders { .. }));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("2 items from 2 folders") && screen.contains("keep their folders") && screen.contains("out/reviews/"), "{screen}");
    // f: each in its folder, nothing clashing
    app.on_key(ch('f'));
    settle(&mut app);
    assert!(out.join("reviews/a/rating.txt").exists() && out.join("reviews/b/rating.txt").exists());
    // one undo: all of it
    app.on_key(ch('U'));
    settle(&mut app);
    assert!(!out.join("reviews").exists());
}

/// The screen's line showing `text`, from the frame on (the first one; empty: none).
fn screen_row(term: &ratatui::Terminal<ratatui::backend::TestBackend>, text: &str) -> String {
    let buf = term.backend().buffer();
    let w = buf.area.width as usize;
    let cells: Vec<&str> = buf.content().iter().map(|c| c.symbol()).collect();
    cells.chunks(w).map(|r| r.concat()).find(|l| l.contains(text)).map(|l| l.trim_start_matches(['│', '┃', ' ']).to_string()).unwrap_or_default()
}

#[test]
fn inverting_the_selection_swaps_the_rows_here_and_keeps_the_rest() {
    let (d, mut app) = fixture();
    let r = root(&d);
    // the rows shown (hidden files aren't)
    let rows: Vec<PathBuf> = (0..app.view.len()).filter_map(|i| app.row(i).map(|e| e.path.clone())).collect();
    assert!(rows.len() >= 3);
    // one selected here, one in another folder
    let elsewhere = r.join("src/main.rs");
    app.selection.insert(rows[0].clone());
    app.selection.insert(elsewhere.clone());
    app.on_key(ch(':'));
    app.cmd.input.set("invert_selection");
    app.on_key(key(KeyCode::Enter));
    assert!(!app.selection.contains(&rows[0]));
    assert!(rows[1..].iter().all(|p| app.selection.contains(p)));
    assert!(app.selection.contains(&elsewhere), "other folders keep theirs");
    // again: back as it was
    app.on_key(ch(':'));
    app.cmd.input.set("invert_selection");
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.selection.len(), 2);
    assert!(app.selection.contains(&rows[0]));
}


#[test]
fn a_scrolled_list_ticks_where_the_selection_and_the_copies_are() {
    let (d, mut app) = fixture();
    let dir = root(&d).join("many");
    std::fs::create_dir(&dir).unwrap();
    for i in 0..80 {
        std::fs::write(dir.join(format!("file-{i:03}.txt")), "x").unwrap();
    }
    app.go_to(&dir);
    settle(&mut app);
    let far = dir.join("file-070.txt");
    let near = dir.join("file-001.txt");
    // the last row selected (out of sight); the focused file's copy near the end
    app.selection.insert(dir.join("file-079.txt"));
    app.copies = Some((app.focused().unwrap().path.clone(), vec![far.clone()]));
    app.has_copies.insert(app.focused().unwrap().path.clone());
    app.has_copies.insert(near.clone());
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 24)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let list = app.hits.list;
    let col = list.x + list.width - 1;
    let buf = term.backend().buffer();
    let ticks: Vec<(u16, String, ratatui::style::Color)> = (list.y..list.y + list.height)
        .filter_map(|y| {
            let c = &buf[(col, y)];
            c.symbol().chars().next().is_some_and(|ch| ('\u{2801}'..='\u{28ff}').contains(&ch)).then(|| (y - list.y, c.symbol().to_string(), c.fg))
        })
        .collect();
    let teal = ticks.iter().find(|t| t.2 == crate::theme::TEAL).expect("a teal tick for the copy");
    let yellow = ticks.iter().find(|t| t.2 == crate::theme::YELLOW).expect("a yellow tick for the selection");
    assert!(teal.0 > list.height / 2 && yellow.0 >= teal.0, "near the end, the selection last: {ticks:?}");
    // ≡: the focused row only
    let screen: String = buf.content().iter().map(|c| c.symbol()).collect();
    assert_eq!(screen.matches('≡').count(), 1, "{screen}");
    // a list that fits: no ticks
    app.go_to(&root(&d));
    settle(&mut app);
    app.selection.insert(root(&d).join("alpha.txt"));
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let list = app.hits.list;
    let buf = term.backend().buffer();
    assert!((list.y..list.y + list.height).all(|y| !buf[(list.x + list.width - 1, y)].symbol().chars().any(|ch| ('\u{2801}'..='\u{28ff}').contains(&ch))));
}

#[cfg(unix)]
#[test]
fn zipping_toward_a_read_only_list_starts_here_and_says_why() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let ro = r.join("archive");
    std::fs::create_dir(&ro).unwrap();
    crate::drives::TEST_RO.with(|t| t.borrow_mut().push(ro.clone()));
    app.open_panel(&ro);
    app.cursor = app.view.iter().position(|&i| app.entries[i].name == "alpha.txt").unwrap();
    app.start_zip();
    // the folder shown instead, said in the title
    let Mode::Input { input, .. } = &app.mode else { panic!("{:?}", app.message) };
    assert!(input.text().ends_with("/root/alpha.zip"), "{}", input.text());
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("archive is read-only: here instead"), "{screen}");
    // its keys in its own frame (the list is narrow with two panels: what decides); the
    // rest in the footer, nothing twice
    let row = screen_row(&term, "ctrl-t trash originals");
    assert!(row.contains("enter keep originals") && row.contains("esc cancel") && !row.contains("tab complete"), "{row}");
    assert!(screen.matches("ctrl-t").count() == 1 && screen.contains("complete"), "{screen}");
    // the path edited toward it: said at once, and Enter refuses
    if let Mode::Input { input, .. } = &mut app.mode {
        input.set(&format!("{}/alpha.zip", ro.display()));
    }
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("read-only: Enter can't write here"), "{screen}");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(!ro.join("alpha.zip").exists() && app.message.as_ref().is_some_and(|m| m.1 && m.0.contains("read-only")), "{:?}", app.message);
    // a path from here: ./sub/x (made folders aren't: it must exist)
    app.start_zip();
    if let Mode::Input { input, .. } = &mut app.mode {
        input.set("./src/a");
    }
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(r.join("src/a.zip").is_file(), "{:?}", app.message);
    crate::drives::TEST_RO.with(|t| t.borrow_mut().clear());
}

#[test]
fn a_narrow_prompt_keeps_the_keys_that_decide_and_the_footer_gets_the_rest() {
    let (_d, mut app) = fixture();
    app.cursor = app.view.iter().position(|&i| app.entries[i].name == "alpha.txt").unwrap();
    app.start_zip();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(52, 20)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let buf = term.backend().buffer();
    let rows: Vec<String> = buf.content().chunks(52).map(|r| r.iter().map(|c| c.symbol()).collect()).collect();
    let frame = rows.iter().find(|r| r.contains("ctrl-t")).expect("the keys in the frame").clone();
    assert!(frame.contains("enter keep") && frame.contains("ctrl-t trash") && frame.contains("esc cancel"), "{frame}");
    assert!(!frame.contains("tab complete"), "tab left out first: {frame}");
    let footer = rows.last().unwrap();
    assert!(footer.contains("tab") && !footer.contains("ctrl-t"), "what didn't fit, in the footer: {footer}");
}


#[test]
fn something_selected_inside_a_selected_folder_is_said_marked_and_asked_about() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let src = r.join("src");
    std::fs::write(src.join("lib.rs"), "x").unwrap();
    // the folder selected, then something inside it
    app.selection.insert(src.clone());
    app.go_to(&src);
    settle(&mut app);
    app.cursor = app.view.iter().position(|&i| app.entries[i].name == "main.rs").unwrap();
    app.toggle_select(app.cursor);
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("main.rs is inside src, which is selected too")), "{:?}", app.message);
    // the rest of the folder: a dot before the icon; the frame says where you are
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 24)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let row = screen_row(&term, "lib.rs");
    assert!(row.trim_start().starts_with('•'), "{row}");
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("inside selected src/"), "{screen}");
    // copy or move: refused, saying which and how
    app.transfer_paths(app.selection.iter().cloned().collect(), r.join("TestFolder"), false);
    assert!(app.message.as_ref().is_some_and(|m| m.1 && m.0.contains("both are selected")), "{:?}", app.message);
    // trash: asked, saying the whole folder goes; yes: it goes (and nothing fails on the
    // item that went with it)
    app.trash_targets(false);
    let Mode::Confirm { question, .. } = &app.mode else { panic!("asked") };
    assert!(question.contains("all of src goes"), "{question}");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(!src.exists(), "{:?}", app.message);
    assert!(app.message.as_ref().is_none_or(|m| !m.1), "{:?}", app.message);
}

#[test]
fn the_frame_says_how_much_the_selection_is() {
    let (d, mut app) = fixture();
    let r = root(&d);
    std::fs::write(r.join("a.bin"), vec![0u8; 3000]).unwrap();
    std::fs::write(r.join("b.bin"), vec![0u8; 2000]).unwrap();
    app.reload();
    settle(&mut app);
    app.selection.insert(r.join("a.bin"));
    app.selection.insert(r.join("b.bin"));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 24)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let row = screen_row(&term, "2 selected");
    assert!(row.contains(&format!("2 selected · {}", crate::listing::human_size(5000))), "{row}");
}

#[test]
fn ctrl_arrows_send_folders_with_spaces_between_far_apart_places() {
    let (d, mut app) = fixture();
    let a = d.path().join("one drive").join("demo reviews (1999 - 2005)");
    let b = d.path().join("other drive").join("_backup Tom");
    std::fs::create_dir_all(a.join("inner folder")).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(a.join("z notes.txt"), "x").unwrap();
    app.go_to(&a);
    settle(&mut app);
    app.active_left = false;
    app.open_panel(&b);
    let ctrl = |c| KeyEvent::new(c, KeyModifiers::CONTROL);
    // active on the right, on a folder: Ctrl+← sends it left
    app.on_key(ctrl(KeyCode::Left));
    settle(&mut app);
    assert_eq!(app.panel.as_ref().unwrap().dir, a.join("inner folder"));
    // Ctrl+→: the left list's folder here
    app.open_panel(&b);
    app.on_key(ctrl(KeyCode::Right));
    settle(&mut app);
    assert_eq!(app.cwd, b);
    assert!(!app.active_left, "the right list stays active");
    // sent there, Tab, back: the other list's folder as it was
    app.go_to(&a);
    settle(&mut app);
    app.open_panel(&b);
    app.on_key(key(KeyCode::End));
    app.on_key(ctrl(KeyCode::Left));
    settle(&mut app);
    assert_eq!(app.panel.as_ref().unwrap().dir, a);
    app.on_key(key(KeyCode::Tab));
    app.on_key(KeyEvent::new(KeyCode::Left, KeyModifiers::ALT));
    settle(&mut app);
    assert_eq!(app.cwd, b, "back where it was");
    assert_eq!(app.panel.as_ref().unwrap().dir, a);
}

#[test]
fn a_drive_picked_in_the_jump_list_goes_back_where_you_were_on_it() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let drive = d.path().join("Backup");
    let deep = drive.join("texts").join("demo reviews");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("a.txt"), "a").unwrap();
    std::fs::write(deep.join("b.txt"), "b").unwrap();
    app.drives = vec![crate::drives::Drive { root: drive.clone(), label: "Backup".into(), fs: "exfat".into(), dev: String::new(), free: 1 << 30, total: 1 << 31, read_only: false, internal: false }];
    // somewhere deep on it, the cursor on b.txt; then away
    app.go_to(&deep);
    settle(&mut app);
    app.cursor = app.view.iter().position(|&i| app.entries[i].name == "b.txt").unwrap();
    app.go_to(&r);
    settle(&mut app);
    // the drive's row says where it goes, and goes there, on the row you were on
    backtick(&mut app);
    jump_down_to(&mut app, JumpKind::Drive);
    assert_eq!(app.jump_focused().unwrap().go, deep);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let row = screen_row(&term, "G free");
    assert!(row.contains("Backup") && row.contains("→ ") && row.contains("eviews/"), "{row}");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert_eq!(app.cwd, deep);
    assert_eq!(app.focused().unwrap().name, "b.txt");
    // picked again from on it: its root
    backtick(&mut app);
    jump_down_to(&mut app, JumpKind::Drive);
    assert_eq!(app.jump_focused().unwrap().go, drive);
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert_eq!(app.cwd, drive);
}


#[test]
fn renaming_several_hides_the_other_list_until_done() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let out = d.path().join("elsewhere");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(out.join("only-over-there.txt"), "x").unwrap();
    app.open_panel(&out);
    app.selection.insert(r.join("alpha.txt"));
    app.selection.insert(r.join("beta.rs"));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
    let screen = |term: &mut ratatui::Terminal<ratatui::backend::TestBackend>, app: &mut App| {
        // (past the layout's transition)
        for _ in 0..2 {
            term.draw(|f| crate::ui::draw(f, app)).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(app.cfg.layout_transition().as_millis() as u64 + 20));
        }
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        term.backend().buffer().content().iter().map(|c| c.symbol()).collect::<String>()
    };
    assert!(screen(&mut term, &mut app).contains("only-over-there"));
    app.on_key(ch('R'));
    assert!(matches!(app.mode, Mode::MultiRename(_)));
    assert!(!screen(&mut term, &mut app).contains("only-over-there"), "the other list out of the way");
    app.on_key(key(KeyCode::Esc));
    assert!(screen(&mut term, &mut app).contains("only-over-there"), "and back after");
    assert!(app.panel.is_some());
}

#[test]
fn shift_moves_select_from_an_unselected_row_and_unselect_from_a_selected_one() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let dir = r.join("many");
    std::fs::create_dir(&dir).unwrap();
    for i in 1..=40 {
        std::fs::write(dir.join(format!("f{i:02}.txt")), "x").unwrap();
    }
    app.go_to(&dir);
    settle(&mut app);
    app.hits.list.height = 10;
    let shift = |c| KeyEvent::new(c, KeyModifiers::SHIFT);
    // Shift+PageDown from the first: a page selected
    app.on_key(shift(KeyCode::PageDown));
    assert_eq!(app.cursor, 9);
    assert_eq!(app.selection.len(), 10);
    // Shift+End keeps going, from the same start
    app.on_key(shift(KeyCode::End));
    assert_eq!(app.selection.len(), 40);
    // a plain move ends it; Shift+↓ from a selected row unselects
    app.on_key(key(KeyCode::Home));
    app.on_key(shift(KeyCode::Down));
    app.on_key(shift(KeyCode::Down));
    assert_eq!(app.selection.len(), 37, "the first three unselected");
    assert!(!app.selection.contains(&dir.join("f03.txt")) && app.selection.contains(&dir.join("f04.txt")));
    // a new start (after a plain move) on an unselected row: Shift+PageUp selects again
    app.on_key(key(KeyCode::Down));
    app.on_key(key(KeyCode::Up));
    app.on_key(shift(KeyCode::PageUp));
    assert_eq!(app.selection.len(), 40);
}

#[test]
fn a_name_left_out_of_a_rename_keeps_its_name_and_takes_no_number() {
    let (d, mut app) = fixture();
    let r = root(&d);
    app.on_key(ch('A'));
    app.selection.remove(&r.join("src"));
    app.on_key(ch('R'));
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    type_text(&mut app, "file-$n");
    // Tab to the names (past "Start numbers at"), ↓ to beta.rs, Space: left out
    app.on_key(key(KeyCode::Tab));
    app.on_key(key(KeyCode::Tab));
    let Mode::MultiRename(dlg) = &app.mode else { panic!() };
    assert_eq!(dlg.field, crate::rename::LIST);
    app.on_key(key(KeyCode::Down));
    app.on_key(ch(' '));
    // typing there types nothing
    app.on_key(ch('x'));
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    assert!(screen_row(&term, "beta.rs").contains("[ ]") && screen_row(&term, "beta.rs").contains("left out"), "{}", screen_row(&term, "beta.rs"));
    assert!(screen_row(&term, "alpha.txt").contains("[x]"));
    let Mode::MultiRename(dlg) = &app.mode else { panic!() };
    assert_eq!(dlg.start.text(), "1");
    let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert_eq!(screen.matches("Start numbers at").count(), 1, "each field once");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    // numbers count only those renamed: 1 and 2, no gap
    assert!(r.join("file-1.txt").exists(), "{:?}", app.message);
    assert!(r.join("beta.rs").exists());
    assert!(r.join("file-2.toml").exists());
}

#[test]
fn the_scrollbar_can_be_dragged() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let dir = r.join("many");
    std::fs::create_dir(&dir).unwrap();
    for i in 1..=100 {
        std::fs::write(dir.join(format!("f{i:03}.txt")), "x").unwrap();
    }
    app.go_to(&dir);
    settle(&mut app);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let b = *app.hits.scrollbars.iter().find(|b| b.scrolls == crate::app::Scrolls::List).expect("the list's bar");
    let mouse = |kind, y| MouseEvent { kind, column: b.at.x, row: y, modifiers: KeyModifiers::NONE };
    let max = 100 - b.view;
    // pressed at its bottom: the end; dragged to the middle, then the top: there
    app.on_mouse(mouse(MouseEventKind::Down(MouseButton::Left), b.at.bottom() - 1));
    assert_eq!(app.offset, max);
    app.on_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), b.at.y + b.at.height / 2));
    assert!(app.offset > max / 3 && app.offset < max * 2 / 3, "{}", app.offset);
    app.on_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), 0));
    assert_eq!(app.offset, 0);
    app.on_mouse(mouse(MouseEventKind::Up(MouseButton::Left), 0));
    assert!(app.dragging.is_none());
    // the cursor stayed; drawn, the list stays where it was dragged
    assert_eq!(app.cursor, 0);
    app.on_mouse(mouse(MouseEventKind::Down(MouseButton::Left), b.at.bottom() - 1));
    app.on_mouse(mouse(MouseEventKind::Up(MouseButton::Left), b.at.bottom() - 1));
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    assert_eq!(app.offset, max);
    assert!(screen_row(&term, "f100.txt").contains("f100"));
}

#[test]
fn the_search_results_scrollbar_can_be_dragged() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let dir = r.join("many");
    std::fs::create_dir(&dir).unwrap();
    for i in 1..=100 {
        std::fs::write(dir.join(format!("shot{i:03}.txt")), "x").unwrap();
    }
    app.on_key(ch('/'));
    type_text(&mut app, "shot");
    wait_search(&mut app);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    let b = *app.hits.scrollbars.iter().find(|b| b.scrolls == crate::app::Scrolls::Search).expect("the search's bar");
    let mouse = |kind, y| MouseEvent { kind, column: b.at.x, row: y, modifiers: KeyModifiers::NONE };
    app.on_mouse(mouse(MouseEventKind::Down(MouseButton::Left), b.at.bottom() - 1));
    app.on_mouse(mouse(MouseEventKind::Up(MouseButton::Left), b.at.bottom() - 1));
    assert_eq!(app.search().unwrap().offset, b.total - b.view);
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    assert_eq!(app.search().unwrap().offset, b.total - b.view, "stays there when drawn");
    assert!(matches!(app.mode, Mode::Search(_)));
}

#[test]
fn a_list_whose_folder_is_gone_climbs_to_the_nearest_one_left() {
    let (d, mut app) = fixture();
    let r = root(&d);
    let deep = d.path().join("drive").join("backup").join("fotos");
    std::fs::create_dir_all(deep.join("2002")).unwrap();
    app.open_panel(&deep.join("2002"));
    // the copy it showed is removed: two levels go
    std::fs::remove_dir_all(d.path().join("drive").join("backup")).unwrap();
    app.refresh_panel();
    assert_eq!(app.panel.as_ref().unwrap().dir, d.path().join("drive"));
    assert_eq!(app.panel.as_ref().unwrap().focus.as_deref(), Some("backup"), "on the row it came from");
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("is gone: the other list shows")), "{:?}", app.message);
    // Tab works (it never refuses), and lands there
    app.on_key(key(KeyCode::Tab));
    assert_eq!(app.cwd, d.path().join("drive"));
    assert_eq!(app.panel.as_ref().unwrap().dir, r);
    // the active list's folder gone: up as well
    std::fs::create_dir_all(d.path().join("drive/x/y")).unwrap();
    app.go_to(&d.path().join("drive/x/y"));
    settle(&mut app);
    std::fs::remove_dir_all(d.path().join("drive/x")).unwrap();
    app.reload();
    assert_eq!(app.cwd, d.path().join("drive"));
    assert!(app.message.as_ref().is_some_and(|m| m.0.contains("is gone: up to")), "{:?}", app.message);
}

#[test]
fn a_copy_stopped_part_way_asks_whether_to_keep_what_it_copied() {
    let (d, mut app) = fixture();
    let part = d.path().join("stick").join("videos");
    std::fs::create_dir_all(&part).unwrap();
    std::fs::write(part.join("clip-001.mp4"), "x").unwrap();
    let ask = |app: &mut App| {
        app.mode = Mode::KeepOrTrash {
            question: "Stopped: 1 file copied so far".into(),
            keep: None,
            trash: crate::ops::Request::Trash { paths: vec![part.clone()] },
            answers: ["keep what's copied".into(), "move what's copied to the trash".into()],
        };
    };
    // Enter: kept, nothing sent
    ask(&mut app);
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    assert!(matches!(app.mode, Mode::Normal) && part.exists());
    // t: to the trash
    ask(&mut app);
    app.on_key(ch('t'));
    settle(&mut app);
    assert!(!part.exists());
}

#[test]
fn the_selection_can_be_grouped_into_a_new_folder() {
    let (d, mut app) = fixture();
    let r = root(&d);
    for f in ["2016-11-13 Berlin (8883).JPG", "2016-11-13 Berlin (8886).JPG"] {
        std::fs::write(r.join(f), "x").unwrap();
    }
    app.reload();
    for f in ["2016-11-13 Berlin (8883).JPG", "2016-11-13 Berlin (8886).JPG"] {
        app.selection.insert(r.join(f));
    }
    app.on_key(ch('N'));
    // named as the names begin, all of it selected: typing replaces it
    let Mode::Input { kind: InputKind::GroupFolder, input, .. } = &app.mode else { panic!("not the group prompt") };
    assert_eq!(input.text(), "2016-11-13 Berlin");
    let screen = screen_text(&mut app);
    assert!(screen.contains("New folder for the 2 items selected"), "{screen}");
    app.on_key(key(KeyCode::End));
    type_text(&mut app, " Walk");
    app.on_key(key(KeyCode::Enter));
    settle(&mut app);
    let dir = r.join("2016-11-13 Berlin Walk");
    assert!(dir.join("2016-11-13 Berlin (8883).JPG").exists() && dir.join("2016-11-13 Berlin (8886).JPG").exists());
    assert!(!r.join("2016-11-13 Berlin (8883).JPG").exists());
    assert!(app.selection.is_empty());
    assert_eq!(app.focused().map(|e| e.path.clone()), Some(dir.clone()));
    // one undo: the files back, the folder gone
    app.on_key(KeyEvent::new(KeyCode::Char('U'), KeyModifiers::SHIFT));
    settle(&mut app);
    assert!(r.join("2016-11-13 Berlin (8883).JPG").exists() && !dir.exists());
    // no selection: N is a plain new folder
    app.on_key(ch('N'));
    assert!(matches!(app.mode, Mode::Input { kind: InputKind::NewFolder, .. }));
}

#[test]
fn a_group_folder_is_named_as_the_names_begin() {
    let s = |v: &[&str]| super::operations::shared_start(&v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    assert_eq!(s(&["2016-11-13 Berlin (8883).JPG", "2016-11-13 Berlin (8886).JPG"]), "2016-11-13 Berlin");
    assert_eq!(s(&["holiday-001.jpg", "holiday-002.jpg"]), "holiday");
    assert_eq!(s(&["photo-001.jpg"]), "photo-001");
    assert_eq!(s(&["Berlin.jpg", "Bern.jpg"]), "", "a word cut in half goes");
    assert_eq!(s(&["notes.txt", "notes.md"]), "notes");
    assert_eq!(s(&["a.txt", "zebra.txt"]), "");
}
