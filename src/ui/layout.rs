//! Which panels show and where: a pure function from a few facts about the app to a
//! rect per panel ([`layout`]), so the rules live in one place and are tested without
//! drawing. Stage 1 of `agentic/plans/layout.md`: today's rules, unchanged; the opening
//! and Tab slides are still passed in as their eased progress.
use ratatui::layout::{Constraint, Layout, Rect};

use crate::app::{App, Mode, Slide};

/// A panel's identity. A list keeps its identity by side: the left list stays `ListLeft`
/// when Tab moves the focus to the right one, and the one list of one-panel mode is the
/// side it will keep when a second opens (`App::active_left`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelId {
    /// While searching: the search's summary and filters, then the selection.
    Sidebar,
    ListLeft,
    ListRight,
    /// The jump list (`` ` ``), in the preview's column.
    Jump,
    /// The preview, a file being read, or command output.
    Preview,
    /// Below the active list: the selection, while some of it is out of sight.
    Selection,
}

/// The facts the layout depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutInput {
    /// Two lists (not while command output shows or under 80 columns: checked here).
    pub two: bool,
    pub active_left: bool,
    /// The jump list is open.
    pub jump: bool,
    /// Searching: the sidebar shows.
    pub searching: bool,
    /// A file is being read, or command output shows: the preview takes the room.
    pub wide: bool,
    /// Command output shows (one list then, and no jump column).
    pub cmd_output: bool,
    /// Rows the selection box takes below the active list (0: none).
    pub selection_rows: u16,
    /// Opening two panels or moving across: the kind and its eased progress (0 to 1).
    pub slide: Option<(f32, Slide)>,
}

impl LayoutInput {
    /// Read from the app, for the area the panels get (`main`: all but the footer and
    /// the command row).
    pub fn of(app: &App, main: Rect) -> Self {
        let searching = app.search().is_some();
        let wide = app.reading || app.cmd_output_shown();
        let selection_rows = if searching || app.reading { 0 } else { super::sidebar::selection_box_height(app, main.height) };
        LayoutInput {
            two: app.panel_shown(),
            active_left: app.active_left,
            jump: matches!(app.mode, Mode::History(_)) && !app.reading,
            searching,
            wide,
            cmd_output: app.cmd_output_shown(),
            selection_rows,
            slide: slide_progress(app),
        }
    }

    /// The active list's identity.
    pub fn active(&self) -> PanelId {
        if self.active_left { PanelId::ListLeft } else { PanelId::ListRight }
    }

    /// The other list's identity.
    pub fn other(&self) -> PanelId {
        if self.active_left { PanelId::ListRight } else { PanelId::ListLeft }
    }
}

/// The slide in progress, eased (cubic out); None once it has ended.
pub fn slide_progress(app: &App) -> Option<(f32, Slide)> {
    let (t, k) = app.slide?;
    let x = t.elapsed().as_secs_f32() / crate::app::SLIDE.as_secs_f32();
    (x < 1.0).then(|| (1.0 - (1.0 - x).powi(3), k))
}

/// The panels and their rects, left to right (the selection box last, below the active
/// list). Panels without room are left out.
pub fn layout(s: &LayoutInput, main: Rect) -> Vec<(PanelId, Rect)> {
    // two panels (not while command output shows): the active list wide, the other
    // narrow; the sidebar and the preview at 70% of their width, the preview giving way
    // first, then the sidebar, when that leaves the lists too little
    let two = s.two && !s.cmd_output && main.width >= 80;
    // the jump list: a column of its own on the right, in the preview's place; the lists
    // (one or two) stay as they are
    let jump = s.jump && !s.searching && main.width >= 80 && !s.cmd_output;
    let jump_w = (main.width / 3).clamp(32, 64);
    let mut show_preview = main.width >= 100;
    // the sidebar only while searching (the summary and its filters)
    let side = if s.searching { (main.width / 5).clamp(22, 34) } else { 0 };
    let preview = if show_preview && !s.wide { main.width as u32 * 30 / 100 + 6 } else { 0 } as u16;
    let mut cons = vec![];
    // which split index holds the active list, the other list, the right column
    let (list_at, other_at, right_at);
    if two {
        let mut side2 = side * 7 / 10;
        let mut preview2 = preview * 7 / 10;
        if main.width.saturating_sub(side2 + preview2) < 70 {
            preview2 = 0;
            show_preview = false;
        }
        if main.width.saturating_sub(side2 + preview2) < 60 {
            side2 = 0;
        }
        if jump {
            // the jump list where the preview was, the lists keeping at least 60 columns
            preview2 = jump_w.min(main.width.saturating_sub(side2 + 60));
        }
        let lists = main.width - side2 - preview2;
        let active = lists * 65 / 100;
        // where the left column ends, once in place
        let left_to = if s.active_left { active } else { lists - active };
        // sliding there: opening, the sidebar and the preview narrow while the other
        // list grows from nothing; across, the divider moves
        let lerp = |a: u16, b: u16, k: f32| (a as f32 + (b as f32 - a as f32) * k).round() as u16;
        let (side2, preview2, left) = match s.slide {
            Some((k, Slide::Open)) => {
                // from the one-panel widths
                let (sw, pw) = (lerp(side, side2, k), lerp(if jump { preview2 } else { preview }, preview2, k));
                let lists_now = main.width.saturating_sub(sw + pw);
                let other = lerp(0, lists - active, k).min(lists_now);
                (sw, pw, if s.active_left { lists_now - other } else { other })
            }
            Some((k, Slide::Across)) => (side2, preview2, lerp(lists - left_to, left_to, k)),
            None => (side2, preview2, left_to),
        };
        show_preview = (show_preview || preview2 > 0) && !jump;
        let lists = main.width.saturating_sub(side2 + preview2);
        cons.push(Constraint::Length(side2));
        cons.extend([Constraint::Length(left), Constraint::Length(lists - left)]);
        (list_at, other_at) = if s.active_left { (1, Some(2)) } else { (2, Some(1)) };
        cons.push(Constraint::Length(preview2));
        right_at = 3;
    } else {
        cons.push(Constraint::Length(side));
        if jump {
            // the jump list where the preview was, the list keeping at least 30 columns
            show_preview = false;
            cons.extend([Constraint::Min(30), Constraint::Length(jump_w.min(main.width.saturating_sub(side + 30)))]);
        } else if show_preview && s.wide {
            // reading: a narrow list (names only), the rest for the file
            let list = (main.width.saturating_sub(side) / 3).max(28);
            cons.extend([Constraint::Length(list), Constraint::Min(40)]);
        } else if show_preview {
            cons.extend([Constraint::Min(30), Constraint::Length(preview)]);
        } else {
            cons.push(Constraint::Min(30));
        }
        (list_at, other_at, right_at) = (1, None, 2);
    }
    let split = Layout::horizontal(cons).split(main);
    let at = |i: usize| split.get(i).copied().unwrap_or_default();
    let mut out = Vec::with_capacity(5);
    let mut put = |id, r: Rect| {
        if r.width > 0 && r.height > 0 {
            out.push((id, r));
        }
    };
    put(PanelId::Sidebar, at(0));
    // left to right
    let list = at(list_at);
    let list_main = Rect { height: list.height - s.selection_rows.min(list.height), ..list };
    let mut lists = vec![(s.active(), list_main)];
    if let Some(o) = other_at {
        lists.push((s.other(), at(o)));
    }
    lists.sort_by_key(|(_, r)| r.x);
    for (id, r) in lists {
        put(id, r);
    }
    if jump {
        put(PanelId::Jump, at(right_at));
    } else if show_preview {
        put(PanelId::Preview, at(right_at));
    }
    if list_main.height < list.height {
        put(PanelId::Selection, Rect { y: list_main.bottom(), height: list.height - list_main.height, ..list });
    }
    out
}

/// The rect of a panel, if it shows.
pub fn rect_of(panels: &[(PanelId, Rect)], id: PanelId) -> Option<Rect> {
    panels.iter().find(|(p, _)| *p == id).map(|(_, r)| *r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use PanelId::*;

    fn base() -> LayoutInput {
        LayoutInput { two: false, active_left: true, jump: false, searching: false, wide: false, cmd_output: false, selection_rows: 0, slide: None }
    }
    const MAIN: Rect = Rect { x: 0, y: 0, width: 160, height: 40 };

    fn ids(p: &[(PanelId, Rect)]) -> Vec<PanelId> {
        p.iter().map(|(id, _)| *id).collect()
    }

    /// The panels fill the width without gaps or overlaps (the selection box aside).
    fn tiles(p: &[(PanelId, Rect)], main: Rect) {
        let mut x = main.x;
        for (id, r) in p.iter().filter(|(id, _)| *id != Selection) {
            assert_eq!(r.x, x, "{id:?} starts where the one before ends: {p:?}");
            x = r.right();
        }
        assert_eq!(x, main.right(), "the panels fill the width: {p:?}");
    }

    #[test]
    fn one_list_with_the_preview() {
        let p = layout(&base(), MAIN);
        assert_eq!(ids(&p), [ListLeft, Preview]);
        tiles(&p, MAIN);
        assert_eq!(rect_of(&p, Preview).unwrap().width, 160 * 30 / 100 + 6);
        // the one list keeps the side it will have with two
        let p = layout(&LayoutInput { active_left: false, ..base() }, MAIN);
        assert_eq!(ids(&p), [ListRight, Preview]);
    }

    #[test]
    fn narrow_no_preview() {
        let narrow = Rect { width: 90, ..MAIN };
        let p = layout(&base(), narrow);
        assert_eq!(ids(&p), [ListLeft]);
        tiles(&p, narrow);
    }

    #[test]
    fn reading_a_narrow_list_and_a_wide_file() {
        let p = layout(&LayoutInput { wide: true, ..base() }, MAIN);
        assert_eq!(ids(&p), [ListLeft, Preview]);
        tiles(&p, MAIN);
        assert!(rect_of(&p, Preview).unwrap().width > rect_of(&p, ListLeft).unwrap().width);
    }

    #[test]
    fn searching_the_sidebar_on_the_left() {
        let p = layout(&LayoutInput { searching: true, ..base() }, MAIN);
        assert_eq!(ids(&p), [Sidebar, ListLeft, Preview]);
        tiles(&p, MAIN);
    }

    #[test]
    fn two_lists_the_active_one_wide() {
        for active_left in [true, false] {
            let s = LayoutInput { two: true, active_left, ..base() };
            let p = layout(&s, MAIN);
            assert_eq!(ids(&p), [ListLeft, ListRight, Preview]);
            tiles(&p, MAIN);
            let (a, o) = (rect_of(&p, s.active()).unwrap(), rect_of(&p, s.other()).unwrap());
            assert!(a.width > o.width, "active {a:?}, other {o:?}");
        }
        // too narrow for two: one list
        let p = layout(&LayoutInput { two: true, ..base() }, Rect { width: 79, ..MAIN });
        assert_eq!(ids(&p), [ListLeft]);
    }

    #[test]
    fn the_jump_list_takes_the_preview_column() {
        let p = layout(&LayoutInput { jump: true, ..base() }, MAIN);
        assert_eq!(ids(&p), [ListLeft, Jump]);
        tiles(&p, MAIN);
        let p = layout(&LayoutInput { jump: true, two: true, ..base() }, MAIN);
        assert_eq!(ids(&p), [ListLeft, ListRight, Jump]);
        tiles(&p, MAIN);
        // not while searching
        let p = layout(&LayoutInput { jump: true, searching: true, ..base() }, MAIN);
        assert_eq!(ids(&p), [Sidebar, ListLeft, Preview]);
    }

    #[test]
    fn command_output_one_list() {
        let p = layout(&LayoutInput { two: true, cmd_output: true, wide: true, ..base() }, MAIN);
        assert_eq!(ids(&p), [ListLeft, Preview]);
    }

    #[test]
    fn the_selection_box_below_the_active_list() {
        let s = LayoutInput { two: true, active_left: false, selection_rows: 6, ..base() };
        let p = layout(&s, MAIN);
        assert_eq!(ids(&p), [ListLeft, ListRight, Preview, Selection]);
        let (list, sel) = (rect_of(&p, ListRight).unwrap(), rect_of(&p, Selection).unwrap());
        assert_eq!((list.height, sel.y, sel.height), (34, 34, 6));
        assert_eq!((sel.x, sel.width), (list.x, list.width));
        assert_eq!(rect_of(&p, ListLeft).unwrap().height, 40, "only under the active one");
    }

    #[test]
    fn opening_grows_the_other_list_from_nothing() {
        let s = LayoutInput { two: true, slide: Some((0.0, Slide::Open)), ..base() };
        let p = layout(&s, MAIN);
        assert_eq!(rect_of(&p, ListRight), None, "no width yet");
        let half = layout(&LayoutInput { slide: Some((0.5, Slide::Open)), ..s }, MAIN);
        let done = layout(&LayoutInput { slide: None, ..s }, MAIN);
        let w = |p: &[(PanelId, Rect)]| rect_of(p, ListRight).unwrap().width;
        assert!(0 < w(&half) && w(&half) < w(&done));
        tiles(&half, MAIN);
    }

    #[test]
    fn across_moves_the_divider() {
        // Tab to the right: the divider moves from the left list being wide to narrow
        let s = LayoutInput { two: true, active_left: false, slide: Some((0.0, Slide::Across)), ..base() };
        let start = layout(&s, MAIN);
        let end = layout(&LayoutInput { slide: None, ..s }, MAIN);
        let w = |p: &[(PanelId, Rect)]| rect_of(p, ListLeft).unwrap().width;
        assert!(w(&start) > w(&end));
        let mid = layout(&LayoutInput { slide: Some((0.5, Slide::Across)), ..s }, MAIN);
        assert!(w(&start) > w(&mid) && w(&mid) > w(&end));
    }
}
