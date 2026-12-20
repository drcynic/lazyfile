//! Clicks, the wheel and drags.
use super::*;

impl App {
    /// The wheel over the list of commands: scrolled by `by` lines; the chosen row moves
    /// along when it would leave the rows shown (or the scroll margin).
    fn scroll_commands(&mut self, by: isize) {
        let (total, h) = self.hits.cmd_view;
        let lines = &self.hits.cmd_lines;
        if lines.is_empty() || h == 0 {
            return;
        }
        if !self.cmd.listing && crate::command::naming(&self.cmd.input.text()).is_none() {
            if !self.cmd.input.chars.is_empty() {
                return;
            }
            self.cmd.listing = true;
            self.cmd.pick = 0;
        }
        let s = (self.cmd.list_scroll as isize + by).clamp(0, total.saturating_sub(h) as isize) as usize;
        self.cmd.list_scroll = s;
        let margin = crate::ui::SCROLL_MARGIN.min(h.saturating_sub(1) / 2);
        let (lo, hi) = (if s == 0 { 0 } else { s + margin }, if s + h >= total { total } else { (s + h).saturating_sub(margin + 1) });
        let at = lines.get(self.cmd.pick).copied().unwrap_or(0);
        if at < lo {
            self.cmd.pick = lines.iter().position(|&l| l >= lo).unwrap_or(0);
        } else if at > hi {
            self.cmd.pick = lines.iter().rposition(|&l| l <= hi).unwrap_or(0);
        }
    }

    pub fn on_mouse(&mut self, m: MouseEvent) {
        let (x, y) = (m.column, m.row);
        // a scrollbar: pressed, it jumps there; dragged, it follows; let go, done
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(b) = self.hits.scrollbars.iter().find(|b| x == b.at.x && y >= b.at.y && y < b.at.bottom()).copied() {
                    self.dragging = Some(b);
                    return self.drag_bar(b, y);
                }
            }
            MouseEventKind::Drag(MouseButton::Left) if let Some(b) = self.dragging => return self.drag_bar(b, y),
            MouseEventKind::Up(_) if self.dragging.take().is_some() => return,
            _ => {}
        }
        // compare: the wheel moves through the pairs, or over the differences scrolls them;
        // a click focuses a pair
        if matches!(self.mode, Mode::Compare(_)) {
            // a file on one side only, previewed: the wheel scrolls it
            let p = self.hits.preview;
            let over = x >= p.x && x < p.x + p.width && y >= p.y && y < p.y + p.height;
            match m.kind {
                MouseEventKind::ScrollDown if over && self.preview_entry().is_some() => return self.scroll_preview_by(3),
                MouseEventKind::ScrollUp if over && self.preview_entry().is_some() => return self.scroll_preview_by(-3),
                _ => {}
            }
        }
        if let Mode::Compare(c) = &mut self.mode {
            let inside = |r: Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
            let (list, facts) = (self.hits.list, self.hits.preview);
            let n = c.view.len();
            match m.kind {
                MouseEventKind::ScrollDown if inside(facts) => c.diff_scroll += 3,
                MouseEventKind::ScrollUp if inside(facts) => c.diff_scroll = c.diff_scroll.saturating_sub(3),
                MouseEventKind::ScrollDown if inside(list) => c.cursor = (c.cursor + 3).min(n.saturating_sub(1)),
                MouseEventKind::ScrollUp if inside(list) => c.cursor = c.cursor.saturating_sub(3),
                MouseEventKind::Down(MouseButton::Left) if inside(list) => {
                    let row = c.offset + (y - list.y) as usize;
                    if row < n {
                        c.cursor = row;
                    }
                }
                _ => return,
            }
            self.ask_diff();
            self.ask_preview();
            return;
        }
        // a row of the jump list: go there (as Enter on it)
        if matches!(self.mode, Mode::History(_))
            && matches!(m.kind, MouseEventKind::Down(MouseButton::Left))
            && let Some(&(_, i)) = self.hits.jump_rows.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y == r.y)
        {
            if let Mode::History(h) = &mut self.mode {
                h.cursor = i;
            }
            self.history_follow();
            self.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            return;
        }
        // a help topic in the list: open it
        if matches!(self.mode, Mode::Command)
            && self.cmd_list_shown()
            && matches!(m.kind, MouseEventKind::Down(MouseButton::Left))
            && let Some(&(_, name)) = self.hits.topics.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y == r.y)
        {
            self.cmd.topic = Some(name);
            self.cmd.topic_scroll = 0;
            return;
        }
        // a command in the list: run it (one taking arguments: typed, to add them)
        if matches!(self.mode, Mode::Command)
            && self.cmd_list_shown()
            && matches!(m.kind, MouseEventKind::Down(MouseButton::Left))
            && let Some(&(_, name)) = self.hits.commands.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y == r.y)
        {
            if crate::command::usage(name).is_some() {
                self.cmd.input.set(&format!("{name} "));
            } else {
                self.cmd.input.set(name);
                self.cmd.pick = 0;
                self.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            }
            return;
        }
        // quick edit: click, drag, double-click, wheel in the text
        if let Mode::Edit(ed) = &mut self.mode {
            let r = self.hits.preview;
            let inside = x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
            match m.kind {
                MouseEventKind::Down(MouseButton::Left) if inside => ed.click(x, y, m.modifiers.contains(KeyModifiers::SHIFT)),
                MouseEventKind::Drag(MouseButton::Left) => ed.drag(x, y),
                MouseEventKind::ScrollDown if inside => ed.scroll(3),
                MouseEventKind::ScrollUp if inside => ed.scroll(-3),
                _ => {}
            }
            return;
        }
        if let Mode::Search(s) = &mut self.mode {
            // a row of what's hidden: show that again
            if matches!(m.kind, MouseEventKind::Down(MouseButton::Left))
                && let Some(&(_, k)) = self.hits.hidden_chips.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y == r.y)
            {
                s.unhide(k);
                return;
            }
            // "n hidden" in the bottom border: open or close that list
            if matches!(m.kind, MouseEventKind::Down(MouseButton::Left))
                && let Some(r) = self.hits.hidden_count
                && x >= r.x
                && x < r.x + r.width
                && y == r.y
            {
                s.hidden_open = !s.hidden_open;
                self.search_hidden_open = s.hidden_open;
                return;
            }
            match m.kind {
                // the wheel scrolls; the focused hit stays
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if {
                    let r = self.hits.preview;
                    x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
                } =>
                {
                    self.scroll_preview(x, y, if m.kind == MouseEventKind::ScrollDown { 3 } else { -3 });
                }
                // over the sidebar summary with every extension listed: scroll those
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
                    if s.all_exts && { let r = self.hits.summary; x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height } =>
                {
                    s.ext_offset = if m.kind == MouseEventKind::ScrollDown { (s.ext_offset + 3).min(s.summary.exts.len().saturating_sub(self.hits.ext_rows)) } else { s.ext_offset.saturating_sub(3) };
                }
                MouseEventKind::ScrollDown => {
                    s.follow = false;
                    let h = self.hits.list.height as usize;
                    s.offset = (s.offset + 3).min(s.hits.len().saturating_sub(h));
                }
                MouseEventKind::ScrollUp => {
                    s.follow = false;
                    s.offset = s.offset.saturating_sub(3);
                }
                MouseEventKind::Down(MouseButton::Left) => {
                    let l = self.hits.list;
                    if let Some((_, facet)) = self.hits.facets.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y == r.y) {
                        match facet {
                            Facet::Ext(e) => s.toggle_ext(e),
                            Facet::Size(b) => s.toggle_size(*b),
                            Facet::MoreExts => {
                                s.all_exts = !s.all_exts;
                                s.ext_offset = 0;
                            }
                        }
                        s.follow = true;
                    } else if x >= l.x && x < l.x + l.width && y >= l.y && y < l.y + l.height {
                        s.cursor = (s.offset + (y - l.y) as usize).min(s.hits.len().saturating_sub(1));
                        s.follow = true;
                    }
                }
                _ => {}
            }
            return;
        }
        if let Mode::MultiRename(d) = &mut self.mode {
            // a click on a field focuses it, on a switch flips it
            if matches!(m.kind, MouseEventKind::Down(MouseButton::Left))
                && let Some(&(rect, n)) = self.hits.rename_fields.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
            {
                match n {
                    0..=4 => {
                        d.field = n;
                        // on the input line: the cursor goes where clicked
                        if y == rect.y + 1 {
                            let inp = d.input();
                            inp.cursor = (x.saturating_sub(rect.x + 1) as usize).min(inp.chars.len());
                        }
                    }
                    10 => d.keep_ext = !d.keep_ext,
                    11 => d.regex = !d.regex,
                    12 => d.plain = !d.plain,
                    _ => d.ignore_case = !d.ignore_case,
                }
                return;
            }
            let r = self.hits.rename_preview;
            if x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height {
                match m.kind {
                    MouseEventKind::ScrollDown => d.scroll += 3,
                    MouseEventKind::ScrollUp => d.scroll = d.scroll.saturating_sub(3),
                    // a click on a row: left out, or back in
                    MouseEventKind::Down(MouseButton::Left) => {
                        let i = d.scroll + (y - r.y) as usize;
                        d.toggle_skip(i);
                        d.row = i.min(d.items.len().saturating_sub(1));
                    }
                    _ => {}
                }
            }
            return;
        }
        // the command line: the wheel over the output scrolls it; anything else goes back
        // to the list and is handled there
        if matches!(self.mode, Mode::Command) {
            let r = self.hits.preview;
            let over = x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
            match m.kind {
                // a help page open: the wheel scrolls it
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if over && self.cmd.topic.is_some() => {
                    let s = &mut self.cmd.topic_scroll;
                    *s = if m.kind == MouseEventKind::ScrollUp { s.saturating_sub(3) } else { *s + 3 };
                    return;
                }
                // the list of commands: the wheel scrolls it, the chosen row kept in view
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if over && self.cmd_list_shown() => {
                    self.scroll_commands(if m.kind == MouseEventKind::ScrollUp { -3 } else { 3 });
                    return;
                }
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if over => {
                    if let Some(run) = &mut self.cmd.run {
                        let max = run.lines.len().saturating_sub(r.height as usize);
                        run.scroll = if m.kind == MouseEventKind::ScrollUp { (run.scroll + 3).min(max) } else { run.scroll.saturating_sub(3) };
                    }
                    return;
                }
                MouseEventKind::Moved | MouseEventKind::Drag(_) | MouseEventKind::Up(_) => return,
                _ => self.mode = Mode::Normal,
            }
        }
        if !matches!(self.mode, Mode::Normal) {
            return;
        }
        let inside = |r: Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        let click = matches!(m.kind, MouseEventKind::Down(MouseButton::Left));
        if click && self.pending > 0 && inside(self.hits.stop) {
            self.worker.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            self.info("Cancelling…");
            return;
        }
        if click && self.panel.is_some() && inside(self.hits.panel_close) {
            self.close_panel();
            return;
        }
        // the target panel: a click swaps, the wheel scrolls it
        if self.panel.is_some() && inside(self.hits.panel) {
            let h = self.hits.panel.height as usize;
            match m.kind {
                MouseEventKind::Down(MouseButton::Left) => self.swap_panel(),
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                    if let Some(p) = self.panel.as_mut() {
                        let max = p.entries.len().saturating_sub(h);
                        p.offset = if m.kind == MouseEventKind::ScrollDown { (p.offset + 3).min(max) } else { p.offset.saturating_sub(3) };
                    }
                }
                _ => {}
            }
            return;
        }
        match m.kind {
            // over the preview text: scroll that
            MouseEventKind::ScrollDown if self.scroll_preview(x, y, 3) => {}
            MouseEventKind::ScrollUp if self.scroll_preview(x, y, -3) => {}
            // the wheel scrolls; the focused file stays
            MouseEventKind::ScrollDown => {
                self.follow = false;
                let h = self.hits.list.height as usize;
                self.offset = (self.offset + 3).min(self.view.len().saturating_sub(h));
            }
            MouseEventKind::ScrollUp => {
                self.follow = false;
                self.offset = self.offset.saturating_sub(3);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some((_, facet)) = self.hits.preview_facets.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y == r.y).cloned() {
                    self.search_folder_for(facet);
                    return;
                }
                if inside(self.hits.list) {
                    let r = self.hits.list_offset + (y - self.hits.list.y) as usize;
                    if r >= self.view.len() {
                        return;
                    }
                    if m.modifiers.contains(KeyModifiers::CONTROL) {
                        self.toggle_select(r);
                        self.cursor = r;
                        return;
                    }
                    if m.modifiers.contains(KeyModifiers::SHIFT) {
                        let a = self.cursor;
                        self.select_range(a, r, true);
                        self.cursor = r;
                        return;
                    }
                    let double = self.last_click.is_some_and(|(t, row)| row == r && t.elapsed() < Duration::from_millis(400));
                    self.cursor = r;
                    if double {
                        self.last_click = None;
                        self.open_focused();
                    } else {
                        self.last_click = Some((Instant::now(), r));
                    }
                    return;
                }
                if let Some((_, p)) = self.hits.folders.iter().find(|(r, _)| inside(*r)) {
                    // an item of the selection box: its folder, on it; a folder row: there
                    let p = p.clone();
                    if self.selection.contains(&p) {
                        self.go_to_item(&p);
                    } else {
                        self.go_to(&p);
                    }
                }
            }
            MouseEventKind::Down(MouseButton::Right)
                if inside(self.hits.list) => {
                    let r = self.hits.list_offset + (y - self.hits.list.y) as usize;
                    if r < self.view.len() {
                        self.toggle_select(r);
                        self.cursor = r;
                    }
                }
            _ => {}
        }
    }

    /// A scrollbar held at row `y`: what it scrolls shows the part there (the top of the
    /// bar: the start; its bottom: the end). The cursor stays where it is.
    fn drag_bar(&mut self, b: crate::app::ScrollBar, y: u16) {
        let span = b.at.height.saturating_sub(1).max(1) as f32;
        let k = (y.saturating_sub(b.at.y) as f32 / span).clamp(0.0, 1.0);
        let offset = (k * b.total.saturating_sub(b.view) as f32).round() as usize;
        match b.scrolls {
            crate::app::Scrolls::List => {
                self.follow = false;
                self.offset = offset;
            }
            crate::app::Scrolls::RenameNames => {
                if let Mode::MultiRename(d) = &mut self.mode {
                    d.scroll = offset;
                }
            }
            crate::app::Scrolls::Search => {
                if let Some(s) = self.search_mut() {
                    s.follow = false;
                    s.offset = offset;
                }
            }
            crate::app::Scrolls::Compare => {
                if let Mode::Compare(c) = &mut self.mode {
                    c.cursor = (k * b.total.saturating_sub(1) as f32).round() as usize;
                }
                self.ask_diff();
            }
        }
    }

    pub fn on_paste(&mut self, t: &str) {
        if let Mode::Edit(ed) = &mut self.mode {
            ed.paste(t);
            return;
        }
        if let Mode::Input { input, .. } = &mut self.mode {
            input.insert_str(t);
            return;
        }
        if let Mode::Command = self.mode {
            self.cmd.input.insert_str(t);
            return;
        }
        if let Mode::MultiRename(d) = &mut self.mode {
            d.input().insert_str(t);
            d.want_dates();
            return;
        }
        if let Mode::Search(s) = &mut self.mode {
            s.typing().insert_str(t);
            s.refresh();
            return;
        }
        let t = t.trim();
        // a pasted path: go there
        let p = PathBuf::from(t);
        if p.is_absolute() && p.exists() {
            self.go_to(&p);
        } else {
            let f = format!("{}{}", self.filter, t);
            self.set_filter(f);
        }
    }
}
