//! The ui's tests.
use super::*;

#[test]
fn two_folders_told_apart() {
    let t = |a: &str, b: &str| telling_apart(Path::new(a), Path::new(b));
    assert_eq!(t("/x/bin/Debug/net10.0", "/x/bin/Debug/net10.0-keep"), (("…/Debug/".into(), "net10.0".into()), ("…/Debug/".into(), "net10.0-keep".into())));
    // the same name: back until they differ
    assert_eq!(t("/a/photos", "/b/photos"), (("/".into(), "a/photos".into()), ("/".into(), "b/photos".into())));
    assert_eq!(t("/m/one/pics/2024", "/m/two/pics/2024"), (("/m/".into(), "one/pics/2024".into()), ("/m/".into(), "two/pics/2024".into())));
}


#[test]
fn time_left_by_the_rate_so_far() {
    use std::time::Duration;
    let s = Duration::from_secs;
    assert_eq!(time_left(0, 100, s(60)), None, "nothing done yet");
    assert_eq!(time_left(10, 100, s(2)), None, "too early to tell");
    assert_eq!(time_left(50, 100, s(600)).as_deref(), Some("~10 min left"));
    assert_eq!(time_left(90, 100, s(9)).as_deref(), Some("a few s left"));
    assert_eq!(time_left(50, 100, s(42)).as_deref(), Some("~45 s left"));
    assert_eq!(time_left(10, 100, s(1000)).as_deref(), Some("~2 h 30 min left"));
    assert_eq!(time_left(100, 100, s(60)), None, "done");
}

#[test]
fn extensions_shaded_also_in_cut_names() {
    assert_eq!(ext_in("photo-001.jpg", "photo-001.jpg"), Some(9));
    assert_eq!(ext_in("photo-001.jpg", "ph…01.jpg"), Some(5));
    assert_eq!(ext_in("Makefile", "Makefile"), None);
    let spans = name_spans("a-rather-long-name.txt", false, 12, fg(SUBTEXT), BASE);
    let last = spans.last().unwrap();
    assert_eq!(last.content, ".txt");
    assert_eq!(last.style.fg, Some(blend(SUBTEXT, BASE, 0.8)));
    assert_eq!(spans.iter().map(|s| s.content.as_ref()).collect::<String>().chars().count(), 12);
    // folders: no extension
    // a folder: no extension (its dot is part of the name), only its `/` shaded
    let f = name_spans("v1.2/", true, 20, fg(SUBTEXT), BASE);
    assert_eq!((f.len(), f[0].content.as_ref(), f[1].content.as_ref()), (2, "v1.2", "/"));
    assert_ne!(f[1].style.fg, f[0].style.fg);
}

#[test]
fn the_cut_fades_in() {
    let out = shade_cut(vec![Span::styled("photo-0…01.jpg", fg(TEXT))], BASE);
    let col = |i: usize| out.iter().flat_map(|s| s.content.chars().map(move |_| s.style.fg)).nth(i).flatten();
    assert_eq!(out.iter().map(|s| s.content.as_ref()).collect::<String>(), "photo-0…01.jpg", "the text unchanged");
    assert_eq!(col(3), Some(TEXT), "four before: as it was");
    assert_eq!(col(4), Some(blend(TEXT, BASE, 0.8)));
    assert_eq!(col(5), Some(blend(TEXT, BASE, 0.55)));
    assert_eq!(col(6), Some(blend(TEXT, BASE, 0.3)), "nearest the cut: faintest");
    assert_eq!(col(7), Some(TEXT), "the … itself as it was");
    let plain = vec![Span::raw("no cut")];
    assert_eq!(shade_cut(plain.clone(), BASE), plain);
}

#[test]
fn size_bars_in_eighths() {
    assert_eq!(size_bar(100, 100, 8), "████████");
    assert_eq!(size_bar(50, 100, 8), "████    ");
    assert_eq!(size_bar(1, 64, 8), "▏       ", "an eighth of a column");
    assert_eq!(size_bar(50, 100, 5), "██▌  ");
    assert_eq!(size_bar(0, 100, 8), "        ");
    assert_eq!(size_bar(5, 0, 8), "        ");
}

fn folded(path: &str, max: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    fold_path(path, max).into_iter().map(|a| a.map_or('…', |i| chars[i])).collect()
}

#[test]
fn four_size_steps_share_a_row_of_braille() {
    // all four full: every dot of every column
    assert_eq!(fine_bar(&[4, 4, 4, 4], 4, 2), "⣿⣿");
    // only the second step, half as many: one column, its second dot row
    assert_eq!(fine_bar(&[0, 2, 0, 0], 4, 2), "⠒");
    // the bottom row: the dots 7 and 8
    assert_eq!(fine_bar(&[0, 0, 0, 2], 4, 2), "⣀");
    // a step of three halves: a full column and a left half
    assert_eq!(fine_bar(&[3, 0, 0, 0], 4, 2), "⠉⠁");
    assert_eq!(fine_bar(&[0, 0, 0, 0], 4, 2), "");
}

#[test]
fn folders_wrap_after_a_slash() {
    assert_eq!(wrap_path("~/project/build/output/", 12), ["~/project/", "build/", "output/"]);
    assert_eq!(wrap_path("a/averyveryverylongname/", 8), ["a/", "averyver", "yverylon", "gname/"]);
}

#[test]
fn folding_never_fails_whatever_the_width() {
    // a long name that doesn't fill the row: it took the start's share and panicked
    let name = "MS-Evaluation_Software_Development_Kit_Licence_Terms_Final.pdf";
    let paths = [
        format!(".local/share/some-package/pkg/usr/share/doc/licenses/{name}"),
        format!("a/{name}"),
        name.to_string(),
        "a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p/q/r/s/t/u/v/w/x/y/z/x.txt".to_string(),
        "pics/👉👉👉👉👉👉/photo-👉👉👉-001.jpg".to_string(),
    ];
    for p in &paths {
        let full: Vec<char> = p.chars().collect();
        for max in 1..140 {
            let shown = fold_path(p, max);
            let width: usize = shown.iter().map(|a| a.map_or(1, |i| full[i].width().unwrap_or(0))).sum();
            assert!(width <= max.max(2), "{p} at {max}: {width} wide");
            let idx: Vec<usize> = shown.iter().flatten().copied().collect();
            assert!(idx.windows(2).all(|w| w[0] < w[1]), "{p} at {max}");
        }
    }
}

#[test]
fn long_paths_fold_in_the_middle() {
    let p = ".local/share/app/pkg/app-sdk/usr/share/doc/app-sdk/Getting_Started.pdf";
    // fits: as it is
    assert_eq!(folded(p, 200), p);
    let f = folded(p, 50);
    assert!(f.chars().count() <= 50, "{f}");
    // the start; the end from a folder on, with the name
    assert!(f.starts_with(".local/share/") && f.contains("…/") && f.ends_with("/doc/app-sdk/Getting_Started.pdf"), "{f}");
    assert_eq!(f.matches('…').count(), 1);
    // a name that fills the room alone: its end, as before
    let long = "a/b/an-extremely-long-file-name-that-fills-everything.pdf";
    let f = folded(long, 30);
    assert!(f.starts_with('…') && f.ends_with("everything.pdf") && f.chars().count() <= 30, "{f}");
}

#[test]
fn without_the_focus_everything_is_dimmed_and_says_so() {
    let (_d, mut app) = crate::app::tests::fixture();
    let shot = |app: &mut App| {
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        t.draw(|f| draw(f, app)).unwrap();
        t.backend().buffer().clone()
    };
    let text = |b: &ratatui::buffer::Buffer| b.content().iter().map(|c| c.symbol()).collect::<String>();
    // how colorful: the spread between the channels
    let chroma = |c: Color| match c {
        Color::Rgb(r, g, b) => r.max(g).max(b) - r.min(g).min(b),
        _ => 0,
    };
    // what comes in on its own (the free space) first: until two draws are alike
    let mut on = shot(&mut app);
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let again = shot(&mut app);
        if text(&again) == text(&on) {
            break;
        }
        on = again;
    }
    assert!(!text(&on).contains("not focused"));
    assert!(on.content().iter().any(|c| chroma(c.fg) > 60), "colored borders and names");
    app.focused = false;
    let off = shot(&mut app);
    assert!(text(&off).contains("not focused"));
    // the frames quiet gray, the cursor bar faint; the content muted a little, not gone
    let frame = |c: &ratatui::buffer::Cell| c.symbol().chars().next().is_some_and(|ch| ('\u{2500}'..='\u{257f}').contains(&ch));
    assert!(off.content().iter().filter(|c| frame(c)).all(|c| c.fg == blend(OVERLAY0, BASE, 0.45)));
    assert!(on.content().iter().any(|c| c.bg == cursor_bg()) && !off.content().iter().any(|c| c.bg == cursor_bg()));
    for (a, b) in on.content().iter().zip(off.content()).filter(|(a, _)| !frame(a) && chroma(a.fg) > 60) {
        assert!(chroma(b.fg) < chroma(a.fg) && chroma(b.fg) > 10, "muted, still colored: {:?} → {:?}", a.fg, b.fg);
    }
    // the same text everywhere but the footer; there the label, and no half hint after it
    let n = on.content().len();
    for (i, (a, b)) in on.content().iter().zip(off.content()).enumerate().take(n - 120) {
        assert_eq!(a.symbol(), b.symbol(), "cell {i}");
    }
    let footer: String = off.content()[n - 120..].iter().map(|c| c.symbol()).collect();
    assert!(footer.starts_with(" ○ not focused ") && !footer.contains("pc select"), "{footer}");
    app.focused = true;
    assert_eq!(text(&shot(&mut app)), text(&on), "back as it was");
}

#[test]
fn paths_fold_after_whole_folders_and_fill_the_room() {
    let p = "project/build/output/linux-x64/release/package/share/doc/licenses/EULA.pdf";
    assert_eq!(folded(p, 38), "project/build/…e/doc/licenses/EULA.pdf");
    for max in 20..p.len() {
        let f = folded(p, max);
        let (head, tail) = f.split_once('…').unwrap();
        assert!(f.chars().count() <= max, "{max}: {f}");
        // the start ends after a `/` (whole folders); the end fills the rest: no gap
        assert!(head.is_empty() || (head.ends_with('/') && p.starts_with(head)), "{max}: {f}");
        assert!(p.ends_with(tail), "{max}: {f}");
        assert_eq!(f.chars().count(), max, "{f}");
    }
}

#[test]
fn one_decimal() {
    assert_eq!(magnitude(0), ("0".into(), 0));
    assert_eq!(magnitude(942), ("942".into(), 0));
    assert_eq!(magnitude(1234), ("1.2".into(), 1));
    assert_eq!(magnitude(12_345), ("12.3".into(), 1));
    assert_eq!(magnitude(123_456), ("123.5".into(), 1));
    assert_eq!(magnitude(999_970), ("1.0".into(), 2));
    assert_eq!(magnitude(4_383_060_993), ("4.4".into(), 3));
    let t = |sp: Vec<Span>| sp.iter().map(|s| s.content.to_string()).collect::<String>();
    // the numbers end in the same column, brackets or not
    assert_eq!(t(size_magnitude(12_345, false, false, 9, 1.0, |c| c)), "   12.3k ");
    assert_eq!(t(size_magnitude(12_345, false, true, 9, 1.0, |c| c)), "  (12.3k)");
    assert_eq!(t(size_magnitude(942, false, false, 9, 1.0, |c| c)), "    942  ");
    assert_eq!(t(size_magnitude(942, true, true, 9, 1.0, |c| c)), "  (~942) ");
}

#[test]
fn size_digits_by_place_and_group() {
    // 12 345 678: 3 and 6 are hundreds, 1 4 7 tens, 2 5 8 ones
    let spans = size_spans(12345678, false, 10, 1.0, false, |c| c);
    assert_eq!(spans[0].content, "  ");
    let a = |s: &Span| s.style.fg;
    assert_eq!(a(&spans[8]), Some(blend(TEXT, BASE, 0.7 * 0.8)), "8: ones, last group");
    assert_eq!(a(&spans[7]), Some(blend(TEXT, BASE, 0.8 * 0.8)), "7: tens");
    assert_eq!(a(&spans[6]), Some(blend(TEXT, BASE, 0.8)), "6: hundreds");
    assert_eq!(a(&spans[5]), Some(blend(TEXT, BASE, 0.7 * 0.85)), "5: ones, second group");
    assert!(spans.iter().all(|s| !s.style.add_modifier.contains(Modifier::UNDERLINED)));
    let ul = size_spans(12345678, false, 10, 1.0, true, |c| c);
    let underlined: String = ul.iter().filter(|s| s.style.add_modifier.contains(Modifier::UNDERLINED)).map(|s| s.content.to_string()).collect();
    assert_eq!(underlined, "36");
}

#[test]
fn searched_text_is_marked_in_the_preview() {
    let re = regex::RegexBuilder::new("garden").case_insensitive(true).build().unwrap();
    let line = Line::from(vec![Span::raw("My Gar"), Span::styled("den and ", Style::default().bold()), Span::raw("garden")]);
    let out = mark_matches(line, &re);
    let text: String = out.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(text, "My Garden and garden", "nothing lost or doubled");
    let marked: String = out.spans.iter().filter(|s| s.style.fg == Some(PEACH)).map(|s| s.content.as_ref()).collect();
    assert_eq!(marked, "Gardengarden", "both, the first across two spans");
    assert!(out.spans.iter().any(|s| s.content == "den" && s.style.add_modifier.contains(Modifier::BOLD)), "the span's own style stays");
}

#[test]
fn a_folded_path_keeps_its_match_positions_and_width() {
    let path = "photos/2024/trip/photo-001.jpg";
    for (max, p) in [(15, path), (40, path), (20, "pics/👉photo-001.jpg"), (10, "pics/👉photo-001.jpg"), (14, "a/b/c/d/e/f/g/h/i/x.txt")] {
        let shown = fold_path(p, max);
        let full: Vec<char> = p.chars().collect();
        let width: usize = shown.iter().map(|a| a.map_or(1, |i| full[i].width().unwrap_or(0))).sum();
        assert!(width <= max, "{p} folded to {max}: {width} wide");
        // indices only go forward: each shown character is where it was
        let idx: Vec<usize> = shown.iter().flatten().copied().collect();
        assert!(idx.windows(2).all(|w| w[0] < w[1]), "{p}: {idx:?}");
        assert_eq!(idx.last(), Some(&(full.len() - 1)), "the name's end is always shown");
    }
}

#[test]
fn path_title_parts() {
    let text = |sp: Vec<Span>| sp.iter().map(|s| s.content.to_string()).collect::<String>();
    let (d, mut app) = crate::app::tests::fixture();
    let r = crate::app::tests::root(&d);
    std::fs::create_dir_all(r.join("src/deep")).unwrap();
    app.go_to(&r.join("src/deep"));
    let t = text(path_title(&app, 500));
    // (C:/… on Windows)
    assert!(t.ends_with("/root/src/deep/") && (t.starts_with('/') || cfg!(windows)), "{t}");
    assert_eq!(text(path_title(&app, 13)), "…/src/deep/");
    app.bookmarks.add(&r.join("src"));
    // a bookmark: its name as a tab (dark on its color, a shaded `/`, a pointed end), no number
    let pt = icons().point;
    let sp = path_title(&app, 100);
    assert_eq!(text(sp.clone()), format!(" src/{pt} deep/"));
    assert_ne!(sp[1].style.fg, sp[0].style.fg, "the slash is shaded");
    assert_eq!(sp[0].style.bg, Some(blend(LAVENDER, BASE, 0.75)));
    assert!(sp[sp.len() - 2].style.add_modifier.contains(Modifier::BOLD));
    app.go_to(&r.join("src"));
    assert_eq!(text(path_title(&app, 100)), format!(" src/{pt}"));
}

#[cfg(windows)]
#[test]
fn a_drive_root_has_one_slash_and_its_letter_in_capitals() {
    let text = |sp: Vec<Span>| sp.iter().map(|s| s.content.to_string()).collect::<String>();
    let (_d, mut app) = crate::app::tests::fixture();
    // (only the title: nothing on the drive is read)
    app.drives.clear();
    assert_eq!(text(path_title_of(&app, Path::new(r"c:\"), 100, 0.0)), "C:/");
    assert_eq!(text(path_title_of(&app, Path::new(r"c:\Program Files"), 100, 0.0)), "C:/Program Files/");
}

#[test]
fn extensions() {
    assert_eq!(ext_start("photo.jpg"), Some(5));
    assert_eq!(ext_start("archive.tar.gz"), Some(11));
    assert_eq!(ext_start(".bashrc"), None);
    assert_eq!(ext_start("Makefile"), None);
    assert_eq!(ext_start("odd."), None);
}

#[test]
fn truncation() {
    assert_eq!(trunc("hello", 10), "hello");
    assert_eq!(trunc("hello world", 6), "hello…");
    let m = trunc_middle("a-very-long-file-name.jpeg", 16);
    assert!(m.ends_with(".jpeg"), "{m}");
    assert!(m.width() <= 16);
}

#[test]
fn long_messages_wrap() {
    assert_eq!(wrap_words("one two three", 7), vec!["one two", "three"]);
    assert_eq!(wrap_words("/a/very/long/path", 6), vec!["/a/ver", "y/long", "/path"]);
    assert_eq!(wrap_words("", 5), vec![""]);
}

#[test]
fn renders_without_panic() {
    let (_d, mut app) = crate::app::tests::fixture();
    let backend = ratatui::backend::TestBackend::new(120, 30);
    let mut t = ratatui::Terminal::new(backend).unwrap();
    t.draw(|f| draw(f, &mut app)).unwrap();
    let buf = t.backend().buffer().clone();
    let text: String = buf.content().iter().map(|c| c.symbol()).collect();
    assert!(text.contains("Cargo.toml"));
    // tiny terminal
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(20, 5)).unwrap();
    t.draw(|f| draw(f, &mut app)).unwrap();
}

#[test]
fn a_leaving_row_fades_into_its_own_ground() {
    use crate::theme::*;
    // a list row: the cursor mark, the name, a note, then size and date (the right columns)
    let cursor = blend(SURFACE1, BASE, 0.9);
    let left = vec![Span::styled("▌", fg(LAVENDER)), Span::styled(" src/", fg(TEXT)), Span::styled("  (empty)", fg(SUBTEXT).italic()), Span::raw(" ".repeat(40))];
    let right = vec![Span::styled("     (12)", fg(TEXT)), Span::styled("  ", Style::default()), Span::styled(format!("{:>16} ", "now"), fg(TEXT))];
    let fixed: usize = right.iter().map(|s| s.width()).sum();
    let line = Line::from(left.into_iter().chain(right).collect::<Vec<_>>()).style(Style::default().bg(cursor));
    let total: usize = line.spans.iter().map(|s| s.width()).sum();
    let text = |l: &Line| l.spans.iter().map(|s| s.content.to_string()).collect::<String>();
    let color_of = |l: &Line, what: &str| l.spans.iter().find(|s| s.content.contains(what)).and_then(|s| s.style.fg);
    // at the start: as it was
    let start = leaving_row(&line, fixed, total, 0.0, true);
    assert_eq!(text(&start), text(&line));
    assert_eq!(color_of(&start, "now"), Some(TEXT));
    // on the way: the date nearer the row's ground, never darker than it (not to black)
    let mid = leaving_row(&line, fixed, total - 4, 0.3, true);
    let bg = mid.style.bg.unwrap();
    let lum = |c: Color| match c {
        Color::Rgb(r, g, b) => r as u32 + g as u32 + b as u32,
        _ => 0,
    };
    let date = color_of(&mid, "now").unwrap();
    assert!(lum(date) < lum(TEXT) && lum(date) > lum(bg), "{date:?} between {TEXT:?} and the ground {bg:?}");
    assert_eq!(text(&mid).width(), total - 4);
    // narrower: the name stays whole, the columns lose their left part first (the folder
    // count goes, the date stays), fainter
    let narrow = leaving_row(&line, fixed, fixed + 10, 0.3, true);
    assert!(text(&narrow).starts_with("▌ src/  (empty)") && text(&narrow).contains("now") && !text(&narrow).contains("(12)"), "{:?}", text(&narrow));
    assert_eq!(text(&narrow).width(), fixed + 10);
    assert!(lum(color_of(&narrow, "now").unwrap()) < lum(date), "fainter with less of it left");
    // at any width the name is never cut while some column still shows
    for w in 1..=total {
        let t = text(&leaving_row(&line, fixed, w, 0.3, true));
        assert_eq!(t.width(), w);
        assert!(!t.contains("now") || t.starts_with("▌ src/  (empty)"), "{w}: {t:?}");
    }
    // too narrow for the columns: the name only, cut to the width
    let tiny = leaving_row(&line, fixed, 12, 0.5, true);
    assert_eq!(text(&tiny), "▌ src/  (emp");
    // at the end: the note and the mark faded into the quiet bar
    let end = leaving_row(&line, fixed, 20, 1.0, true);
    assert_eq!(end.style.bg, Some(other_cursor_bg()));
    assert_eq!(color_of(&end, "(empty)"), end.style.bg);
    assert_eq!(color_of(&end, "▌"), end.style.bg);
}

#[test]
fn the_path_slides_into_and_out_of_a_folder() {
    let text = |sp: Vec<Span>| sp.iter().map(|s| s.content.to_string()).collect::<String>();
    let (d, mut app) = crate::app::tests::fixture();
    let r = crate::app::tests::root(&d);
    let (deep, deeper) = (r.join("src/deep"), r.join("src/deep/deeper"));
    std::fs::create_dir_all(&deeper).unwrap();
    let max = 16;
    for (from, to) in [(&deep, &deeper), (&deeper, &deep)] {
        app.go_to(to);
        let (was, now) = (text(path_title_of(&app, from, max, 0.0)), text(path_title_of(&app, to, max, 0.0)));
        assert_ne!(was, now);
        let turn = |ago: i64| crate::app::Turn {
            start: if ago < 0 { std::time::Instant::now() + std::time::Duration::from_secs(1) } else { std::time::Instant::now() - std::time::Duration::from_millis(ago as u64) },
            deeper: to == &deeper,
            from: from.clone(),
            old: Vec::new(),
        };
        // going in: the old title at the start; going out: the folder left is gone at once
        app.turn = Some(turn(-1));
        let first = text(path_title(&app, max));
        if to == &deeper {
            assert_eq!(first, was, "going in, at the start");
        } else {
            assert!(!first.contains("deeper"), "going out, at the start: {first:?}");
        }
        // on the way: something in between, never a folder's name cut at the end
        app.turn = Some(turn(40));
        let mid = text(path_title(&app, max));
        assert!(mid != was && mid != now && mid.width() <= max, "on the way: {mid:?} (from {was:?} to {now:?})");
        for ms in (0..100).step_by(5) {
            app.turn = Some(turn(ms));
            let t = text(path_title(&app, max));
            assert!(t.ends_with('/') && t.width() <= max, "{ms} ms: {t:?}");
        }
        app.turn = Some(turn(5000));
        assert_eq!(text(path_title(&app, max)), now);
        app.turn = None;
        assert_eq!(text(path_title(&app, max)), now);
    }
    // all of it fits: no sliding, the new title at once
    app.turn = Some(crate::app::Turn { start: std::time::Instant::now(), deeper: true, from: deep.clone(), old: Vec::new() });
    app.go_to(&deeper);
    let still = text(path_title(&app, 500));
    app.turn = Some(crate::app::Turn { start: std::time::Instant::now(), deeper: true, from: deep.clone(), old: Vec::new() });
    assert_eq!(text(path_title(&app, 500)), still);
}

#[test]
fn vim_labels() {
    use super::footer::vim_label;
    // what changes files keeps its Shift; vim-direct drops it as for the rest
    assert_eq!(vim_label("M  F6", false), "M  F6");
    assert_eq!(vim_label("D  del  F8", false), "D  del  F8");
    assert_eq!(vim_label("M  F6", true), "m  F6");
    assert_eq!(vim_label("S", false), "s");
    assert_eq!(vim_label("H", false), ".");
    assert_eq!(vim_label("G  ctrl-l", false), "ctrl-l");
    assert_eq!(vim_label("tab  ⇧↑↓ J K", false), "tab  ⇧↑↓ J K");
    assert_eq!(vim_label("type", false), "/");
    assert_eq!(vim_label("ctrl-c", false), "ctrl-c");
}

#[test]
fn a_folded_path_ends_at_the_edge() {
    // whole folders leave columns over: they go after the `…`, the name ends at the edge
    let p = "Tests/TiXL.DebugClient/obj/Release/net10.0-windows/TiXL.DebugClient.csproj.FileListAbsolute.txt";
    let chars: Vec<char> = p.chars().collect();
    for room in 60..90 {
        let fold = fold_path(p, room);
        let width: usize = fold.iter().map(|a| a.map_or(1, |i| unicode_width::UnicodeWidthChar::width(chars[i]).unwrap_or(0))).sum();
        assert_eq!(width + fold_pad(p, &fold, room), room, "at {room}");
    }
    // not folded: nothing added
    assert_eq!(fold_pad("a/b.txt", &fold_path("a/b.txt", 40), 40), 0);
    // the folder part of a collection row: the same fold, then the name fills the rest
    let spans = folder_spans("Tests/TiXL.DebugClient/obj/Release/net10.0-windows/", "TiXL.DebugClient.csproj.FileListAbsolute.txt", 70, Style::default(), BASE);
    let w: usize = spans.iter().map(|s| s.width()).sum();
    assert_eq!(w + "TiXL.DebugClient.csproj.FileListAbsolute.txt".len(), 70);
    assert!(spans.iter().any(|s| s.content == "…"));
}

#[test]
fn the_list_cursor_fades_while_the_jump_list_has_the_focus() {
    let (_d, mut app) = crate::app::tests::fixture();
    let shot = |app: &mut App| {
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        t.draw(|f| draw(f, app)).unwrap();
        t.backend().buffer().clone()
    };
    let quiet = blend(LAVENDER, BASE, super::list::QUIET_CURSOR_TINT);
    let before = shot(&mut app);
    assert!(before.content().iter().any(|c| c.bg == cursor_bg()) && !before.content().iter().any(|c| c.bg == quiet));
    app.on_key(crate::app::tests::ch('`'));
    assert!(matches!(app.mode, crate::app::Mode::History(_)), "the jump list is open");
    let during = shot(&mut app);
    assert!(during.content().iter().any(|c| c.bg == quiet), "the list's cursor faded");
}

#[test]
fn a_long_parent_keeps_its_start_and_as_much_of_its_end_as_fits() {
    use crate::ui::panels::cut_middle;
    let p = "Backup/archive/texts/demo reviews/";
    assert_eq!(cut_middle(p, 60), p, "room: whole");
    assert_eq!(cut_middle(p, 24), "Backup/…/demo reviews/");
    assert_eq!(cut_middle(p, 30), "Backup/…/texts/demo reviews/");
    assert_eq!(cut_middle("/home/user/a/b/c/", 13), "/home/…/b/c/", "/ goes with its folder");
    assert_eq!(cut_middle("~/very/long/folder/name/", 9), "~/…/name/");
    assert!(cut_middle(p, 6).starts_with('…') && cut_middle(p, 6).chars().count() <= 6, "too narrow: its end");
    assert_eq!(cut_middle(p, 2), "");
}
