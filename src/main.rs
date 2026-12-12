mod app;
mod config;
mod dates;
mod filter;
mod input;
mod listing;
mod ops;
mod preview;
mod rename;
mod search;
mod sizes;
mod theme;
mod ui;
mod worklist;

use anyhow::Result;
use app::App;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyEventKind};
use ratatui::crossterm::event::{KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags};
use ratatui::crossterm::execute;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// From Cargo.toml: the single source of the version number.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The terminal accepted the kitty keyboard protocol.
pub static KITTY_KEYS: AtomicBool = AtomicBool::new(false);

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("lazyfile {VERSION}");
        return Ok(());
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("lazyfile {VERSION}: a keyboard-driven file manager");
        println!("usage: lazyfile [FOLDER]");
        println!("config: {}", config::path().display());
        println!("LF_NO_ICONS=1 disables Nerd Font icons");
        return Ok(());
    }
    let start = match args.iter().skip(1).find(|a| !a.starts_with('-')) {
        Some(p) => std::fs::canonicalize(p).map_err(|e| anyhow::anyhow!("{p}: {e}"))?,
        None => std::env::current_dir()?,
    };
    let start = if start.is_dir() { start } else { start.parent().map(PathBuf::from).unwrap_or(start) };
    let (cfg, warning) = config::load();
    theme::set_icon_style(cfg.icons);
    let mut app = App::new(cfg, start, app::Env::system());
    if let Some(w) = warning {
        app.fail(w);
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
    // which image protocol the terminal speaks (kitty, sixel, iTerm2; else half blocks)
    app.picker = Some(ratatui_image::picker::Picker::from_query_stdio().unwrap_or_else(|_| ratatui_image::picker::Picker::halfblocks()));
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
    res
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    loop {
        terminal.draw(|f| ui::draw(f, app))?;
        let frame = if app.animating() { 16 } else { 100 };
        if event::poll(Duration::from_millis(frame))? {
            loop {
                match event::read()? {
                    Event::Key(k) if k.kind != KeyEventKind::Release => app.on_key(k),
                    Event::Mouse(m) => app.on_mouse(m),
                    Event::Paste(t) => app.on_paste(&t),
                    _ => {}
                }
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
        while let Ok(m) = app.rx.try_recv() {
            app.on_msg(m);
        }
        app.tick();
        if let Some(path) = app.edit.take() {
            if run_editor(terminal, app, &path) {
                app.reload();
            }
        }
        if let Some(items) = app.rename_in_editor.take() {
            let tmp = std::env::temp_dir().join(format!("lazyfile-rename-{}.txt", std::process::id()));
            let text: String = items.iter().map(|p| format!("{}\n", p.file_name().unwrap_or_default().to_string_lossy())).collect();
            if std::fs::write(&tmp, text).is_ok() && run_editor(terminal, app, &tmp) {
                let edited = std::fs::read_to_string(&tmp).unwrap_or_default();
                app.finish_editor_rename(items, &edited);
            }
            let _ = std::fs::remove_file(&tmp);
        }
        if app.quit {
            return Ok(());
        }
    }
}

/// Run $VISUAL / $EDITOR on a file, with the terminal handed over.
fn run_editor(terminal: &mut DefaultTerminal, app: &mut App, path: &std::path::Path) -> bool {
    let editor = std::env::var("VISUAL").or_else(|_| std::env::var("EDITOR")).unwrap_or_else(|_| if cfg!(windows) { "notepad".into() } else { "vi".into() });
    restore_terminal();
    #[cfg(not(windows))]
    let status = std::process::Command::new("sh").arg("-c").arg(format!("{editor} \"$1\"")).arg("sh").arg(path).status();
    #[cfg(windows)]
    let status = std::process::Command::new("cmd").arg("/C").arg(&editor).arg(path).status();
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
    ratatui::restore();
}
