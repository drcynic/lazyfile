//! Which panels show and where: a pure function from a few facts about the app to a
//! rect per panel ([`layout`]), so the rules live in one place and are tested without
//! drawing; and an [`Animator`] that eases every panel from where it was shown to where
//! the layout puts it (`agentic/plans/layout.md`).
use std::time::{Duration, Instant};

use ratatui::layout::{Constraint, Layout, Rect};

use crate::app::{App, Mode};

/// A panel's identity. A list keeps its identity by side: the left list stays `ListLeft`
/// when Tab moves the focus to the right one, and the one list of one-panel mode is the
/// side it will keep when a second opens (`App::active_left`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelId {
    /// While searching: the search's summary and filters, then the selection.
    Sidebar,
    ListLeft,
    ListRight,
    /// The jump list (`` ` ``), in a column on the left.
    Jump,
    /// The command panel (`:`), in the preview's column.
    Commands,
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
    /// The command panel is open.
    pub commands: bool,
    /// Searching: the sidebar shows.
    pub searching: bool,
    /// A file is being read, or command output shows: the preview takes the room.
    pub wide: bool,
    /// Command output shows (one list then, and no jump column).
    pub cmd_output: bool,
    /// Rows the selection box takes below the active list (0: none).
    pub selection_rows: u16,
    /// Renaming several: the dialog takes the list's place, and the preview gives way
    /// (its old → new names need the room; the command panel still comes).
    pub renaming: bool,
}

impl LayoutInput {
    /// Read from the app, for the area the panels get (`main`: all but the footer and
    /// the command row).
    pub fn of(app: &App, main: Rect) -> Self {
        let searching = app.search().is_some();
        let wide = app.reading || app.cmd_output_shown();
        let selection_rows = if searching || app.reading { 0 } else { super::sidebar::selection_box_height(app, main.height) };
        LayoutInput {
            // (renaming several: the other list has no part in it, out of the way)
            two: app.panel_shown() && !matches!(app.mode, Mode::MultiRename(_)),
            active_left: app.active_left,
            jump: matches!(app.mode, Mode::History(_)) && !app.reading,
            commands: app.cmd_list_shown(),
            searching,
            wide,
            cmd_output: app.cmd_output_shown(),
            selection_rows,
            renaming: matches!(app.mode, Mode::MultiRename(_)),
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

/// The panels and their rects, left to right (the selection box last, below the active
/// list). Panels without room are left out.
pub fn layout(s: &LayoutInput, main: Rect) -> Vec<(PanelId, Rect)> {
    // two panels (not while command output shows): the active list wide, the other
    // narrow; the sidebar and the preview at 70% of their width, the preview giving way
    // first, then the sidebar, when that leaves the lists too little
    let two = s.two && !s.cmd_output && main.width >= 80;
    // the command panel: a column of its own on the right, in the preview's place
    let cmds = s.commands && main.width >= 80 && !s.cmd_output;
    // the jump list: a column on the left ("where" is left), the lists moving right; the
    // preview stays while there is room
    let jump = s.jump && !s.searching && main.width >= 80 && !s.cmd_output;
    // (the command panel a little wider: its rows say what each command does)
    let cmd_w = (main.width * 2 / 5).clamp(40, 72);
    let jump_w = (main.width / 3).clamp(32, 56);
    let mut show_preview = main.width >= 100 && !s.renaming;
    // the left column: the jump list, or while searching the sidebar (the summary and its
    // filters)
    let side = if s.searching { (main.width / 5).clamp(22, 34) } else if jump { jump_w } else { 0 };
    let preview = if show_preview && !s.wide { main.width as u32 * 30 / 100 + 6 } else { 0 } as u16;
    let mut cons = vec![];
    // which split index holds the active list, the other list, the right column
    let (list_at, other_at, right_at);
    if two {
        let mut side2 = if jump { side } else { side * 7 / 10 };
        let mut preview2 = preview * 7 / 10;
        if main.width.saturating_sub(side2 + preview2) < 70 {
            preview2 = 0;
            show_preview = false;
        }
        if main.width.saturating_sub(side2 + preview2) < 60 {
            // the sidebar gives way; the jump list only as far as the lists need
            side2 = if jump { side2.min(main.width.saturating_sub(60)) } else { 0 };
        }
        if cmds {
            // the command panel where the preview was, the lists keeping at least 60 columns
            preview2 = cmd_w.min(main.width.saturating_sub(side2 + 60));
        }
        let lists = main.width - side2 - preview2;
        let active = lists * 65 / 100;
        let left = if s.active_left { active } else { lists - active };
        show_preview = (show_preview || preview2 > 0) && !cmds;
        cons.push(Constraint::Length(side2));
        cons.extend([Constraint::Length(left), Constraint::Length(lists - left)]);
        (list_at, other_at) = if s.active_left { (1, Some(2)) } else { (2, Some(1)) };
        cons.push(Constraint::Length(preview2));
        right_at = 3;
    } else {
        // (the list keeps at least 30 columns beside the jump list)
        let side = if jump { side.min(main.width.saturating_sub(30)) } else { side };
        cons.push(Constraint::Length(side));
        if cmds {
            // the command panel where the preview was, the list keeping at least 30 columns
            show_preview = false;
            cons.extend([Constraint::Min(30), Constraint::Length(cmd_w.min(main.width.saturating_sub(side + 30)))]);
        } else if show_preview && s.wide {
            // reading: a narrow list (names only), the rest for the file
            let list = (main.width.saturating_sub(side) / 3).max(28);
            cons.extend([Constraint::Length(list), Constraint::Min(40)]);
        } else if show_preview && main.width.saturating_sub(side + preview) >= 40 {
            cons.extend([Constraint::Min(30), Constraint::Length(preview)]);
        } else {
            // (beside the jump list the preview gives way when the list would get narrow)
            show_preview = false;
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
    put(if jump { PanelId::Jump } else { PanelId::Sidebar }, at(0));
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
    if cmds {
        put(PanelId::Commands, at(right_at));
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

/// What the animator follows a panel by: the right column is one slot, whoever holds
/// it (the preview, the command panel), so one taking the other's place changes its content
/// and eases its size instead of popping.
fn slot(id: PanelId) -> PanelId {
    match id {
        PanelId::Commands => PanelId::Preview,
        id => id,
    }
}

/// Eases the panels from where they were shown to where the layout puts them. A change
/// of the layout starts a transition from the rects shown at that moment (also halfway
/// through another one); a panel that wasn't there grows from the edge of the panel to
/// its left (the window's left edge if none; the selection box from below its list); a
/// panel that goes is gone at once and its neighbours take the room. A change of the
/// window's size jumps.
#[derive(Default)]
pub struct Animator {
    /// The area of the last frame.
    main: Rect,
    /// Where the running transition started from and goes to.
    from: Vec<(PanelId, Rect)>,
    to: Vec<(PanelId, Rect)>,
    /// When it started (None: in place).
    start: Option<Instant>,
    /// How long it takes (`Config::layout_transition`).
    duration: Duration,
    /// The panels' own identities, in the order of `to` (the jump list in the preview's slot).
    ids: Vec<PanelId>,
    /// Tests: the time instead of the clock.
    pub clock: Option<Instant>,
}

/// Cubic ease-out: fast at first, slow into place.
fn ease(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

/// Between two rects, edge by edge (so neighbours that share an edge keep sharing it).
fn lerp_rect(a: Rect, b: Rect, k: f32) -> Rect {
    let l = |a: u16, b: u16| (a as f32 + (b as f32 - a as f32) * k).round() as u16;
    let (x0, x1) = (l(a.x, b.x), l(a.right(), b.right()));
    let (y0, y1) = (l(a.y, b.y), l(a.bottom(), b.bottom()));
    Rect { x: x0, y: y0, width: x1.saturating_sub(x0), height: y1.saturating_sub(y0) }
}

impl Animator {
    pub fn now(&self) -> Instant {
        self.clock.unwrap_or_else(Instant::now)
    }

    /// The eased progress of the running transition (0 to 1); None when in place.
    fn progress(&self) -> Option<f32> {
        let x = self.now().checked_duration_since(self.start?).unwrap_or_default().as_secs_f32() / self.duration.as_secs_f32().max(1e-3);
        (x < 1.0).then(|| ease(x))
    }

    /// A transition is running (keep drawing).
    pub fn busy(&self) -> bool {
        self.progress().is_some()
    }

    /// The next frame forgets what was shown: the layout after it jumps into place (after
    /// a view of its own, like the compare view).
    pub fn forget(&mut self) {
        self.to.clear();
        self.from.clear();
        self.start = None;
    }

    /// The panels as shown now, by slot.
    fn shown(&self) -> Vec<(PanelId, Rect)> {
        match self.progress() {
            Some(k) => self.to.iter().map(|&(id, r)| (id, rect_of(&self.from, id).map_or(r, |f| lerp_rect(f, r, k)))).collect(),
            None => self.to.clone(),
        }
    }

    /// The rects to draw this frame for the layout `target` (from [`layout`]).
    /// `duration`: how long a change takes; zero jumps.
    pub fn frame(&mut self, target: &[(PanelId, Rect)], main: Rect, duration: Duration) -> Vec<(PanelId, Rect)> {
        self.ids = target.iter().map(|(id, _)| *id).collect();
        let target: Vec<(PanelId, Rect)> = target.iter().map(|&(id, r)| (slot(id), r)).collect();
        if target != self.to {
            let shown = self.shown();
            if !duration.is_zero() && main == self.main && !shown.is_empty() {
                // where each panel starts: where it is shown, or its origin
                self.from = target
                    .iter()
                    .enumerate()
                    .map(|(i, &(id, r))| {
                        let start = rect_of(&shown, id).unwrap_or_else(|| match id {
                            PanelId::Selection => Rect { y: r.bottom(), height: 0, ..r },
                            _ => {
                                // the panel to its left in the target, where it is shown now
                                let x = target[..i].iter().rev().filter(|(p, _)| *p != PanelId::Selection).find_map(|(p, _)| rect_of(&shown, *p)).map_or(main.x, |n| n.right());
                                Rect { x, width: 0, ..r }
                            }
                        });
                        (id, start)
                    })
                    .collect();
                self.start = Some(self.now());
                self.duration = duration;
            } else {
                self.start = None;
            }
            self.to = target.clone();
        }
        self.main = main;
        // back to the panels' own identities
        self.shown().into_iter().zip(&self.ids).map(|((_, r), id)| (*id, r)).collect()
    }

    /// How far a panel that is getting wider has come (0 to 1): its columns fade in as it
    /// does. None when it isn't widening.
    pub fn widening(&self, id: PanelId) -> Option<f32> {
        let k = self.progress()?;
        let id = slot(id);
        let (f, t) = (rect_of(&self.from, id)?, rect_of(&self.to, id)?);
        (t.width > f.width).then_some(k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PanelId::*;

    fn base() -> LayoutInput {
        LayoutInput { two: false, active_left: true, jump: false, commands: false, searching: false, wide: false, cmd_output: false, selection_rows: 0, renaming: false }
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
    fn the_jump_list_takes_a_column_on_the_left() {
        // left of the list, the preview staying
        let p = layout(&LayoutInput { jump: true, ..base() }, MAIN);
        assert_eq!(ids(&p), [Jump, ListLeft, Preview]);
        tiles(&p, MAIN);
        // with two panels: the lists keep 60 columns, the preview gives way first
        let p = layout(&LayoutInput { jump: true, two: true, ..base() }, MAIN);
        assert_eq!(ids(&p)[..3], [Jump, ListLeft, ListRight]);
        tiles(&p, MAIN);
        assert!(rect_of(&p, ListLeft).unwrap().width + rect_of(&p, ListRight).unwrap().width >= 60);
        // narrow: the preview gives way, the list keeps 30
        let narrow = Rect::new(0, 0, 100, 40);
        let p = layout(&LayoutInput { jump: true, ..base() }, narrow);
        assert_eq!(ids(&p), [Jump, ListLeft]);
        assert!(rect_of(&p, ListLeft).unwrap().width >= 30);
        // not while searching
        let p = layout(&LayoutInput { jump: true, searching: true, ..base() }, MAIN);
        assert_eq!(ids(&p), [Sidebar, ListLeft, Preview]);
    }

    #[test]
    fn renaming_several_takes_the_previews_room() {
        let p = layout(&LayoutInput { renaming: true, ..base() }, MAIN);
        assert_eq!(ids(&p), [ListLeft]);
        // the command panel still comes
        let p = layout(&LayoutInput { renaming: true, commands: true, ..base() }, MAIN);
        assert_eq!(ids(&p), [ListLeft, Commands]);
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

    const D: Duration = Duration::from_millis(150);

    fn anim(clock: Instant) -> Animator {
        Animator { clock: Some(clock), ..Animator::default() }
    }

    fn step(a: &mut Animator, ms: u64) {
        a.clock = Some(a.clock.unwrap() + Duration::from_millis(ms));
    }

    fn width(p: &[(PanelId, Rect)], id: PanelId) -> u16 {
        rect_of(p, id).unwrap().width
    }

    #[test]
    fn opening_grows_the_other_list_out_of_the_active_one() {
        let t0 = Instant::now();
        let mut a = anim(t0);
        let one = layout(&base(), MAIN);
        assert_eq!(a.frame(&one, MAIN, D), one, "the first frame is in place");
        let two = layout(&LayoutInput { two: true, ..base() }, MAIN);
        let start = a.frame(&two, MAIN, D);
        // at first as with one panel: the new list at the active one's right edge, no width
        assert_eq!(rect_of(&start, ListLeft), rect_of(&one, ListLeft));
        let r = rect_of(&start, ListRight).unwrap();
        assert_eq!((r.x, r.width), (rect_of(&one, ListLeft).unwrap().right(), 0));
        assert!(a.busy());
        step(&mut a, 50);
        let mid = a.frame(&two, MAIN, D);
        assert!(0 < width(&mid, ListRight) && width(&mid, ListRight) < width(&two, ListRight));
        tiles(&mid, MAIN);
        step(&mut a, 200);
        assert_eq!(a.frame(&two, MAIN, D), two);
        assert!(!a.busy());
        // the other side: it grows from the window's left edge
        let mut a = anim(t0);
        a.frame(&layout(&LayoutInput { active_left: false, ..base() }, MAIN), MAIN, D);
        let start = a.frame(&layout(&LayoutInput { two: true, active_left: false, ..base() }, MAIN), MAIN, D);
        let r = rect_of(&start, ListLeft).unwrap();
        assert_eq!((r.x, r.width), (0, 0));
    }

    #[test]
    fn tab_moves_the_divider() {
        let mut a = anim(Instant::now());
        let left = layout(&LayoutInput { two: true, ..base() }, MAIN);
        let right = layout(&LayoutInput { two: true, active_left: false, ..base() }, MAIN);
        a.frame(&left, MAIN, D);
        let mut last = width(&a.frame(&right, MAIN, D), ListLeft);
        assert_eq!(last, width(&left, ListLeft), "starts where it was");
        for _ in 0..6 {
            step(&mut a, 30);
            let p = a.frame(&right, MAIN, D);
            tiles(&p, MAIN);
            assert!(width(&p, ListLeft) <= last);
            last = width(&p, ListLeft);
        }
        assert_eq!(last, width(&right, ListLeft));
        // Tab back halfway: from where it is, not from the end
        let mut a = anim(Instant::now());
        a.frame(&left, MAIN, D);
        a.frame(&right, MAIN, D);
        step(&mut a, 40);
        let half = width(&a.frame(&right, MAIN, D), ListLeft);
        assert!(half < width(&left, ListLeft) && half > width(&right, ListLeft));
        assert_eq!(width(&a.frame(&left, MAIN, D), ListLeft), half);
    }

    #[test]
    fn the_jump_list_slides_in_from_the_left() {
        let mut a = anim(Instant::now());
        let one = layout(&base(), MAIN);
        a.frame(&one, MAIN, D);
        let jump = layout(&LayoutInput { jump: true, ..base() }, MAIN);
        let start = a.frame(&jump, MAIN, D);
        // at first no width at the window's left edge; the list where it was
        assert_eq!(rect_of(&start, Jump).map(|r| (r.x, r.width)), Some((0, 0)));
        assert_eq!(rect_of(&start, ListLeft), rect_of(&one, ListLeft));
        step(&mut a, 2000);
        assert_eq!(rect_of(&a.frame(&jump, MAIN, D), Jump), rect_of(&jump, Jump), "then in place");
    }

    #[test]
    fn the_command_panel_takes_the_previews_place_without_popping() {
        let mut a = anim(Instant::now());
        let one = layout(&base(), MAIN);
        a.frame(&one, MAIN, D);
        let cmds = layout(&LayoutInput { commands: true, ..base() }, MAIN);
        let start = a.frame(&cmds, MAIN, D);
        assert_eq!(rect_of(&start, Commands), rect_of(&one, Preview), "where the preview was");
        assert_eq!(rect_of(&start, Preview), None);
    }

    #[test]
    fn the_selection_box_rises_from_below() {
        let mut a = anim(Instant::now());
        a.frame(&layout(&base(), MAIN), MAIN, D);
        let boxed = layout(&LayoutInput { selection_rows: 8, ..base() }, MAIN);
        let start = a.frame(&boxed, MAIN, D);
        let s = rect_of(&start, Selection).unwrap();
        assert_eq!((s.y, s.height), (40, 0));
        assert_eq!(rect_of(&start, ListLeft).unwrap().height, 40);
        step(&mut a, 60);
        let mid = a.frame(&boxed, MAIN, D);
        let (l, s) = (rect_of(&mid, ListLeft).unwrap(), rect_of(&mid, Selection).unwrap());
        assert_eq!(l.bottom(), s.y, "the list ends where the box begins");
        assert!(s.height > 0 && s.height < 8);
    }

    #[test]
    fn jumps_when_the_window_changes_or_transitions_are_off() {
        let mut a = anim(Instant::now());
        a.frame(&layout(&base(), MAIN), MAIN, D);
        let two = layout(&LayoutInput { two: true, ..base() }, MAIN);
        assert_eq!(a.frame(&two, MAIN, Duration::ZERO), two);
        assert!(!a.busy());
        let wide = Rect { width: 200, ..MAIN };
        let one = layout(&base(), wide);
        assert_eq!(a.frame(&one, wide, D), one);
        // after a view of its own (the compare view)
        a.forget();
        let two = layout(&LayoutInput { two: true, ..base() }, wide);
        assert_eq!(a.frame(&two, wide, D), two);
    }

    #[test]
    fn the_duration_is_the_one_given() {
        let two = layout(&LayoutInput { two: true, ..base() }, MAIN);
        for (ms, busy) in [(50, false), (300, true)] {
            let mut a = anim(Instant::now());
            a.frame(&layout(&base(), MAIN), MAIN, D);
            a.frame(&two, MAIN, Duration::from_millis(ms));
            step(&mut a, 100);
            assert_eq!(a.busy(), busy, "{ms} ms, 100 ms later");
        }
        let cfg = crate::config::Config { transitions: true, transition_ms: 200, ..Default::default() };
        assert_eq!(cfg.layout_transition(), Duration::from_millis(300));
        assert_eq!(crate::config::Config { transitions: false, ..cfg }.layout_transition(), Duration::ZERO);
    }

    #[test]
    fn widening_columns_fade_in() {
        let mut a = anim(Instant::now());
        let left = layout(&LayoutInput { two: true, ..base() }, MAIN);
        let right = layout(&LayoutInput { two: true, active_left: false, ..base() }, MAIN);
        a.frame(&left, MAIN, D);
        a.frame(&right, MAIN, D);
        assert_eq!(a.widening(ListRight), Some(0.0));
        assert_eq!(a.widening(ListLeft), None, "narrowing");
        step(&mut a, 500);
        a.frame(&right, MAIN, D);
        assert_eq!(a.widening(ListRight), None, "in place");
    }
}
