mod app;
mod collection;
mod audit;
mod command;
mod compare;
mod archive;
mod config;
mod dates;
mod docs;
mod drives;
mod editor;
mod help;
mod dupes;
mod folders;
mod markdown;
mod rank;
mod modes;
mod filter;
mod git;
mod index;
mod input;
mod keymap;
mod kitty;
mod listing;
mod ops;
mod pack;
mod places;
mod preview;
mod rename;
mod search;
mod sizes;
mod previewers;
mod private;
mod snapshot;
mod bookmarks;
mod phones;
mod session;
mod taken;
mod theme;
mod ui;


use anyhow::Result;
use app::App;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste, EnableFocusChange, EnableMouseCapture, Event, KeyEventKind};
use ratatui::crossterm::event::{KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// From Cargo.toml: the single source of the version number.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The terminal accepted the kitty keyboard protocol.
pub static KITTY_KEYS: AtomicBool = AtomicBool::new(false);

/// `lazyfile snapshot FOLDER [-o FILE]`: a snapshot of FOLDER written to FILE (by
/// default `<folder>-<date>.ncdu.json` in the current folder), progress on stderr.
fn snapshot_command(args: &[String]) -> Result<()> {
    let mut folder = None;
    let mut out = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--output" => out = it.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!("usage: lazyfile snapshot FOLDER [-o FILE]");
                println!("Writes what FOLDER holds (names, sizes, dates and a checksum of each file;");
                println!("none of the contents) to FILE, by default <folder>-<date>.ncdu.json here.");
                println!("Open it in lazyfile like an archive, or compare a folder against it.");
                return Ok(());
            }
            _ if folder.is_none() => folder = Some(PathBuf::from(a)),
            _ => anyhow::bail!("one folder at a time ({a}?)"),
        }
    }
    let folder = folder.ok_or_else(|| anyhow::anyhow!("usage: lazyfile snapshot FOLDER [-o FILE]"))?;
    if !folder.is_dir() {
        anyhow::bail!("{}: not a folder", folder.display());
    }
    let out = out.unwrap_or_else(|| PathBuf::from(snapshot::file_name(&ops::real_path(&folder).unwrap_or(folder.clone()))));
    if out.exists() {
        anyhow::bail!("{} is already there: nothing replaced (-o names another file)", out.display());
    }
    let started = std::time::Instant::now();
    let stats = snapshot::write(&folder, &out, &mut |s| {
        eprint!("\r{} files, {}   ", s.files, listing::human_size(s.bytes));
    })
    .map_err(|e| anyhow::anyhow!("{}: {e}", out.display()))?;
    eprintln!("\r{} files in {} folders, {}, in {:.1}s", stats.files, stats.folders, listing::human_size(stats.bytes), started.elapsed().as_secs_f32());
    if stats.unreadable > 0 {
        eprintln!("{} files couldn't be read (listed without a checksum)", stats.unreadable);
    }
    println!("{}", out.display());
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("lazyfile {VERSION}");
        return Ok(());
    }
    // lazyfile snapshot FOLDER [-o FILE]: no screen, one file written
    if args.get(1).is_some_and(|a| a == "snapshot") && (args.len() > 2 || !std::path::Path::new("snapshot").is_dir()) {
        return snapshot_command(&args[2..]);
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("lazyfile {VERSION}: a keyboard-driven file manager");
        println!("usage: lazyfile [--cwd-file FILE] [FOLDER]");
        println!("       lazyfile snapshot FOLDER [-o FILE]   write a snapshot of FOLDER (names, sizes,");
        println!("                                           dates, checksums; no contents) and quit");
        println!("       … | lazyfile [-0]                    the paths piped in, one per line (-0: NUL-separated),");
        println!("                                           as a collection to browse");
        println!("  --cwd-file FILE  on quit, write the folder lazyfile was in to FILE");
        println!("                   (for a shell function that goes there; see the README)");
        println!("config: {}", config::path().display());
        println!("LF_NO_ICONS=1 disables Nerd Font icons");
        return Ok(());
    }
    let cli = Cli::parse(&args);
    // paths piped in (`find … | lazyfile`): a collection to start in (keys still come from
    // the terminal)
    let piped = if std::io::IsTerminal::is_terminal(&std::io::stdin()) { Vec::new() } else { read_piped(args.iter().any(|a| a == "-0" || a == "--null"), &std::env::current_dir()?) };
    let (cfg, warning) = config::load();
    let start = match &cli.folder {
        Some(p) => ops::real_path(std::path::Path::new(p)).map_err(|e| anyhow::anyhow!("{p}: {e}"))?,
        None => start_folder(&cfg.start_in, session::Session::default_path().as_deref(), std::env::current_dir()?),
    };
    let start = if start.is_dir() { start } else { start.parent().map(PathBuf::from).unwrap_or(start) };
    theme::set_icon_style(cfg.icons);
    let drive_roots = if cfg.drive_roots.is_empty() { drives::default_roots() } else { cfg.drive_roots.clone() };
    let mount_phones = cfg.mount_phones;
    let mut app = App::new(cfg, start, app::Env::system());
    // the folder index: read, and walked in the background when stale
    app.start_folder_index();
    if !piped.is_empty()
        && let Some(dir) = app.collections_dir.clone()
    {
        app.make_collection(&dir, "piped", &piped);
    }
    // contents kept for undoing quick-edit saves: a month
    ops::Journal::at(ops::Journal::default_path()).prune_saved(30);
    // drives at once, then watched
    app.drives = drives::scan(&drive_roots);
    // a broken config or bindings: said at start
    let warnings: Vec<String> = warning.into_iter().chain(app.keymap.warnings.iter().cloned()).collect();
    if !warnings.is_empty() {
        app.fail(warnings.join("\n"));
    }

    // --dump[=WxH] [keys…]: render one frame as text (for checking layouts without a terminal)
    if let Some(a) = args.iter().find(|a| a.starts_with("--dump")) {
        let (w, h) = a.strip_prefix("--dump=").and_then(|s| s.split_once('x')).map(|(w, h)| (w.parse().unwrap_or(120), h.parse().unwrap_or(30))).unwrap_or((120, 30));
        if let Some(keys) = args.iter().position(|x| x == "--keys").and_then(|i| args.get(i + 1)) {
            for c in keys.chars() {
                app.on_key(event::KeyEvent::new(
                    match c {
                        '\n' => event::KeyCode::Enter,
                        '<' => event::KeyCode::Left,
                        '>' => event::KeyCode::Right,
                        '\t' => event::KeyCode::Tab,
                        'v' => event::KeyCode::Down,
                        '^' => event::KeyCode::Up,
                        '`' => event::KeyCode::Esc,
                        c => event::KeyCode::Char(c),
                    },
                    if c.is_uppercase() { event::KeyModifiers::SHIFT } else { event::KeyModifiers::NONE },
                ));
            }
        }
        // let the workers answer (preview, operations)
        for _ in 0..30 {
            app.tick();
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(30)) {
                app.on_msg(m);
            }
        }
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h))?;
        t.draw(|f| ui::draw(f, &mut app))?;
        let buf = t.backend().buffer();
        for y in 0..h {
            let line: String = (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect();
            println!("{}", line.trim_end());
        }
        return Ok(());
    }

    let mut terminal = init_terminal();
    setup_images(&mut app);
    let tx = app.tx.clone();
    let tx2 = app.tx.clone();
    drives::watch(
        drive_roots,
        mount_phones,
        move |d| {
            let _ = tx.send(app::Msg::Drives(d));
        },
        move |n| {
            let _ = tx2.send(app::Msg::Note(n));
        },
    );
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().name() == Some("main") {
            restore_terminal();
            prev_hook(info);
        }
    }));
    let res = run(&mut terminal, &mut app);
    restore_terminal();
    app.sizes.save();
    app.save_folders();
    app.save_dupes();
    app.save_session();
    if let Some(f) = &cli.cwd_file {
        write_cwd(f, &app.cwd);
    }
    res
}

/// The command line: the folder to start in, and where to write the last folder.
#[derive(Debug, Default, PartialEq)]
struct Cli {
    folder: Option<String>,
    cwd_file: Option<PathBuf>,
}

impl Cli {
    fn parse(args: &[String]) -> Cli {
        let mut cli = Cli::default();
        let mut it = args.iter().skip(1);
        while let Some(a) = it.next() {
            if let Some(v) = a.strip_prefix("--cwd-file=") {
                cli.cwd_file = Some(PathBuf::from(v));
            } else if a == "--cwd-file" {
                cli.cwd_file = it.next().map(PathBuf::from);
            } else if a == "--keys" {
                it.next();
            } else if !a.starts_with('-') && cli.folder.is_none() {
                cli.folder = Some(a.clone());
            }
        }
        cli
    }
}

/// The paths piped in: one per line (or NUL-separated with `-0`), relative ones from `cwd`;
/// empty lines left out.
fn read_piped(nul: bool, cwd: &std::path::Path) -> Vec<PathBuf> {
    use std::io::Read;
    let mut bytes = Vec::new();
    if std::io::stdin().read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    piped_paths(&String::from_utf8_lossy(&bytes), nul, cwd)
}

fn piped_paths(text: &str, nul: bool, cwd: &std::path::Path) -> Vec<PathBuf> {
    text.split(if nul { '\0' } else { '\n' })
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let p = PathBuf::from(l.strip_prefix("./").unwrap_or(l));
            if p.is_absolute() { p } else { cwd.join(p) }
        })
        .collect()
}

/// The last folder, for the shell to go to (the path as it is, no newline).
fn write_cwd(file: &std::path::Path, cwd: &std::path::Path) {
    #[cfg(unix)]
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(cwd.as_os_str()).to_vec();
    #[cfg(not(unix))]
    let bytes = cwd.to_string_lossy().into_owned().into_bytes();
    let _ = std::fs::write(file, bytes);
}


/// Which image protocol the terminal speaks (kitty, sixel, iTerm2; else half blocks).
fn setup_images(app: &mut App) {
    use ratatui_image::picker::{Picker, ProtocolType};
    let mut picker = Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks());
    let konsole = std::env::var("KONSOLE_VERSION").is_ok_and(|v| !v.is_empty());
    app.image_mode = match app.cfg.image_protocol.as_str() {
        "none" => app::ImageMode::None,
        "kitty-direct" => app::ImageMode::Direct,
        "kitty" | "sixel" | "iterm2" | "halfblocks" => {
            picker.set_protocol_type(match app.cfg.image_protocol.as_str() {
                "kitty" => ProtocolType::Kitty,
                "sixel" => ProtocolType::Sixel,
                "iterm2" => ProtocolType::Iterm2,
                _ => ProtocolType::Halfblocks,
            });
            app::ImageMode::Protocol
        }
        // Konsole speaks kitty graphics, but not the placeholder form ratatui-image uses
        _ if konsole && picker.protocol_type() == ProtocolType::Halfblocks => app::ImageMode::Direct,
        _ => app::ImageMode::Protocol,
    };
    app.picker = Some(picker);
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    let mut direct = kitty::Direct::default();
    let res = run_loop(terminal, app, &mut direct);
    direct.clear(&mut std::io::stdout());
    res
}

fn run_loop(terminal: &mut DefaultTerminal, app: &mut App, direct: &mut kitty::Direct) -> Result<()> {
    loop {
        // a preview that is cached or prefetched arrives within milliseconds:
        // wait for it briefly instead of drawing an empty panel first
        app.ask_preview();
        let t = std::time::Instant::now();
        while app.preview_waiting && t.elapsed() < Duration::from_millis(40) {
            match app.rx.recv_timeout(Duration::from_millis(5)) {
                Ok(m) => app.on_msg(m),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
        }
        // one frame at a time: terminals that know synchronized output (mode 2026) hold the
        // screen until the frame is complete, so a half-drawn one never shows; the others
        // ignore it
        let _ = execute!(std::io::stdout(), BeginSynchronizedUpdate);
        let drawn = terminal.draw(|f| ui::draw(f, app)).map(|_| ());
        let drawn = drawn.and_then(|_| {
            if app.image_mode == app::ImageMode::Direct {
                let font = app.picker.as_ref().map(|p| (p.font_size().width, p.font_size().height)).unwrap_or((8, 16));
                let want = match (&app.image_slot, &app.preview) {
                    (Some((path, rect)), Some(p)) if p.path == *path => match (&p.png, &p.body) {
                        (Some(png), preview::Body::Image(img)) => Some((path, *rect, png.as_slice(), (img.width(), img.height()))),
                        _ => None,
                    },
                    _ => None,
                };
                // the next preview still on its way: the picture shown stays until it's there
                // (taking it away first would leave the panel empty for a moment)
                if want.is_some() || !app.preview_waiting {
                    direct.sync(&mut std::io::stdout(), want, font)?;
                }
            }
            Ok(())
        });
        let _ = execute!(std::io::stdout(), EndSynchronizedUpdate);
        drawn?;
        let frame = if app.animating() { 16 } else { 100 };
        if event::poll(Duration::from_millis(frame))? {
            // everything waiting, read at once: a paste the terminal typed in comes as keys
            let mut burst = vec![event::read()?];
            while event::poll(Duration::ZERO)? {
                burst.push(event::read()?);
            }
            keylog(&burst);
            for e in app::paste_runs(burst) {
                match e {
                    Event::Key(k) if k.kind != KeyEventKind::Release => app.on_key(k),
                    Event::Mouse(m) => app.on_mouse(m),
                    Event::Paste(t) => app.on_paste(&t),
                    Event::FocusGained => app.focused = true,
                    Event::FocusLost => app.focused = false,
                    _ => {}
                }
            }
        }
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        app.tick();
        if app.edit.is_some() || app.rename_in_editor.is_some() || app.shell.is_some() {
            direct.clear(&mut std::io::stdout());
        }
        if let Some(path) = app.edit.take()
            && run_editor(terminal, app, &path) {
                app.reload();
            }
        if let Some(items) = app.rename_in_editor.take() {
            let tmp = crate::private::dir("rename").unwrap_or_else(|_| std::env::temp_dir()).join(format!("lazyfile-rename-{}.txt", std::process::id()));
            let text: String = items.iter().map(|p| format!("{}\n", p.file_name().unwrap_or_default().to_string_lossy())).collect();
            if std::fs::write(&tmp, text).is_ok() && run_editor(terminal, app, &tmp) {
                let edited = std::fs::read_to_string(&tmp).unwrap_or_default();
                app.finish_editor_rename(items, &edited);
            }
            let _ = std::fs::remove_file(&tmp);
        }
        if let Some((command, dir)) = app.shell.take() {
            run_in_terminal(terminal, &command, &dir);
            app.reload();
        }
        if app.quit {
            return Ok(());
        }
    }
}

/// A command from the command line with the terminal handed over (vim, htop, a shell).
fn run_in_terminal(terminal: &mut DefaultTerminal, command: &str, dir: &std::path::Path) {
    restore_terminal();
    let (sh, flag) = command::shell();
    let _ = std::process::Command::new(sh).arg(flag).arg(command).current_dir(dir).status();
    *terminal = init_terminal();
    let _ = terminal.clear();
}

/// Run $VISUAL / $EDITOR on a file, with the terminal handed over.
fn run_editor(terminal: &mut DefaultTerminal, app: &mut App, path: &std::path::Path) -> bool {
    let editor = app.cfg.editor_cmd();
    restore_terminal();
    #[cfg(not(windows))]
    let status = std::process::Command::new("sh").arg("-c").arg(format!("{editor} \"$1\"")).arg("sh").arg(path).status();
    // the editor run itself, the file one argument: not through cmd.exe, which reads
    // & | ^ in a file name as commands
    #[cfg(windows)]
    let status = {
        let words = command::split_words(&editor);
        match words.split_first() {
            Some((prog, args)) => std::process::Command::new(prog).args(args).arg(path).status(),
            None => Err(std::io::Error::other("no editor")),
        }
    };
    *terminal = init_terminal();
    let _ = terminal.clear();
    match status {
        Ok(s) if s.success() => true,
        _ => {
            app.fail(format!("Editor '{editor}' failed"));
            false
        }
    }
}

fn init_terminal() -> DefaultTerminal {
    let t = ratatui::init();
    let _ = execute!(std::io::stdout(), EnableMouseCapture);
    let _ = execute!(std::io::stdout(), EnableBracketedPaste);
    // the terminal says when its window gains or loses the focus (dimmed without it)
    let _ = execute!(std::io::stdout(), EnableFocusChange);
    let kitty = ratatui::crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false);
    if kitty {
        let _ = execute!(std::io::stdout(), PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES));
    }
    KITTY_KEYS.store(kitty, Ordering::Relaxed);
    t
}

pub fn restore_terminal() {
    if KITTY_KEYS.load(Ordering::Relaxed) {
        let _ = execute!(std::io::stdout(), PopKeyboardEnhancementFlags);
    }
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    let _ = execute!(std::io::stdout(), DisableBracketedPaste);
    let _ = execute!(std::io::stdout(), DisableFocusChange);
    ratatui::restore();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piped_paths_one_per_line_or_nul_separated() {
        let cwd = std::path::Path::new("/work");
        let got = piped_paths("./a.txt\r\nsub/b.txt\n\n/abs/c.txt\n", false, cwd);
        assert_eq!(got, [cwd.join("a.txt"), cwd.join("sub/b.txt"), PathBuf::from("/abs/c.txt")]);
        // -0: names may hold line breaks
        let got = piped_paths("odd\nname.txt\0other.txt\0", true, cwd);
        assert_eq!(got, [cwd.join("odd\nname.txt"), cwd.join("other.txt")]);
    }

    fn args(a: &[&str]) -> Vec<String> {
        std::iter::once("lazyfile").chain(a.iter().copied()).map(String::from).collect()
    }

    #[test]
    fn command_line() {
        assert_eq!(Cli::parse(&args(&["photos"])), Cli { folder: Some("photos".into()), cwd_file: None });
        let c = Cli::parse(&args(&["--cwd-file", "/tmp/x", "photos"]));
        assert_eq!((c.folder.as_deref(), c.cwd_file), (Some("photos"), Some(PathBuf::from("/tmp/x"))), "the file isn't the folder");
        let c = Cli::parse(&args(&["--cwd-file=/tmp/y"]));
        assert_eq!((c.folder, c.cwd_file), (None, Some(PathBuf::from("/tmp/y"))));
        assert_eq!(Cli::parse(&args(&["--dump=80x20", "--keys", "READ", "dir"])).folder.as_deref(), Some("dir"));
    }

    #[test]
    fn writes_the_last_folder() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("cwd");
        write_cwd(&f, &d.path().join("some folder"));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), d.path().join("some folder").to_string_lossy());
    }
}

/// Where lazyfile starts when no folder is given: with `start_in = "last"` the folder it
/// was left in last time (if it's still there), else `here`.
fn start_folder(start_in: &str, session: Option<&std::path::Path>, here: PathBuf) -> PathBuf {
    if start_in == "last"
        && let Some(last) = session::Session::load(session).history.pop()
        && last.is_dir()
    {
        return last;
    }
    here
}

#[cfg(test)]
mod start_tests {
    use super::*;

    #[test]
    fn starts_where_it_was_left_or_here() {
        let d = tempfile::tempdir().unwrap();
        let (here, left) = (d.path().join("here"), d.path().join("left"));
        std::fs::create_dir_all(&here).unwrap();
        std::fs::create_dir_all(&left).unwrap();
        let f = d.path().join("session.json");
        assert_eq!(start_folder("last", Some(&f), here.clone()), here, "no session yet");
        session::Session { history: vec![here.clone(), left.clone()], ..Default::default() }.save(&f).unwrap();
        assert_eq!(start_folder("last", Some(&f), here.clone()), left);
        assert_eq!(start_folder("here", Some(&f), here.clone()), here);
        std::fs::remove_dir(&left).unwrap();
        assert_eq!(start_folder("last", Some(&f), here.clone()), here, "gone: here");
    }
}

/// `LAZYFILE_KEYLOG=<file>`: every key event as the terminal sends it (also releases),
/// one burst per line, with the time; for finding out what a keyboard layout or terminal
/// really sends (dead keys, AltGr, Shift+digit). Off unless set; nothing else is written.
fn keylog(burst: &[Event]) {
    use std::io::Write;
    static FILE: std::sync::OnceLock<Option<std::sync::Mutex<std::fs::File>>> = std::sync::OnceLock::new();
    let Some(f) = FILE.get_or_init(|| std::env::var_os("LAZYFILE_KEYLOG").and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()).map(std::sync::Mutex::new)) else { return };
    let keys: Vec<String> = burst
        .iter()
        .filter_map(|e| match e {
            Event::Key(k) => Some(format!("{:?} {:?} {:?}", k.kind, k.code, k.modifiers)),
            _ => None,
        })
        .collect();
    if keys.is_empty() {
        return;
    }
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % 100_000).unwrap_or(0);
    if let Ok(mut f) = f.lock() {
        let _ = writeln!(f, "{ms:>6} {}", keys.join(" | "));
    }
}
