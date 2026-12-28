//! The editor's dock windows, as the Python editor's `QMainWindow` docks
//! them (`editor/ui.py`): Scene Hierarchy on the left; the 3D View; beside
//! it the 2D views over Properties (3D : 2D 50:50, 2D : Properties
//! 600:300); the Asset Browser under the 3D view (3D : Asset Browser
//! 600:300). Every dock can float in its own window and dock again
//! (`editor/dock_floating.py`: a floating dock stays where it is dropped;
//! dragged with Shift held it docks where it is let go; a double click on
//! its title bar puts it back), be closed, and be shown again from View.
//! Docks in one area are tabbed (Qt's tabified docks).
//!
//! Settings > Editor > Layout chooses the 2D docks: "Radiant-inspired",
//! one 2D Views dock whose tabs switch Top, Side and Front (Python's);
//! "Hammer-inspired", Top, Side and Front each their own dock, in a
//! square with the 3D view ([`Docks::panes`]) as in Hammer: Properties over
//! the Asset Browser stand to their right, and Scene starts folded. Each
//! layout keeps its own arrangement.
//!
//! This is the state and the geometry, without drawing (`dock_ui.rs` in
//! the binary draws it), so it is tested headless.

use crate::settings::ViewLayout;
use egui::{pos2, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockId {
    Scene,
    View3D,
    /// Radiant: the tabbed 2D Views dock.
    Views2D,
    /// Hammer: one 2D view each (index into `ViewKind::ALL`: Top 0,
    /// Front 1, Side 2).
    View2D(usize),
    Properties,
    /// The Asset Browser (`asset_browser_dock`).
    Assets,
}

impl DockId {
    /// The title bar's text (Python: "Scene", "3D View", "2D Views"; the
    /// Properties dock's title is a space).
    pub fn title(self) -> &'static str {
        match self {
            DockId::Scene => "Scene",
            DockId::View3D => "3D View",
            DockId::Views2D => "2D Views",
            DockId::View2D(0) => "Top (XZ)",
            DockId::View2D(1) => "Front (XY)",
            DockId::View2D(_) => "Side (YZ)",
            DockId::Properties => " ",
            DockId::Assets => "Asset Browser",
        }
    }

    /// The View menu's name for it.
    pub fn menu_name(self) -> &'static str {
        match self {
            DockId::Scene => "Scene Hierarchy",
            DockId::Properties => "Properties/Console",
            d => d.title(),
        }
    }
}

/// Where a dock docks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Area {
    Left = 0,
    /// The 3D view's column.
    Centre = 1,
    /// The 2D views, top of the right column.
    Right = 2,
    /// Properties, under the 2D views.
    Below = 3,
    /// The Asset Browser, under the 3D view.
    Bottom = 4,
}

pub const AREAS: [Area; 5] = [Area::Left, Area::Centre, Area::Right, Area::Below, Area::Bottom];

/// The 2D docks' tab order: Top, Side, Front (Python's `right_tabs`).
pub const TAB_ORDER: [usize; 3] = [0, 2, 1];

#[derive(Clone, Debug, PartialEq)]
pub struct Dock {
    pub id: DockId,
    pub area: Area,
    pub visible: bool,
    /// Its window's rect while floating.
    pub floating: Option<Rect>,
    /// Floating outside Fio's window, in one of its own: where on the
    /// screens (`floating` keeps the place it goes back to inside).
    pub out: Option<Out>,
}

/// A window of a panel's own on the desktop, in pixels: its outer corner
/// (`None`: wherever the desktop puts it) and its inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Out {
    pub at: Option<(i32, i32)>,
    pub size: (u32, u32),
}

/// A separator between areas, dragged to resize them (4 px, as Qt's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    /// Scene | the rest.
    Left,
    /// 3D | 2D column.
    Columns,
    /// 2D | Properties.
    Rows,
    /// 3D | Asset Browser.
    Assets,
    /// Hammer: the cross between the four views.
    CrossX,
    CrossY,
}

pub const SEPARATOR: f32 = 4.0;
/// `SceneHierarchyDock`: default, least and most width; collapsed strip.
pub const SCENE_W: f32 = 200.0;
pub const SCENE_MIN_W: f32 = 140.0;
pub const SCENE_MAX_W: f32 = 400.0;
pub const STRIP_W: f32 = 28.0;
const MIN_AREA: f32 = 120.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Docks {
    pub layout: ViewLayout,
    /// Where the tool strip is (`ToolToolbar`: right by default; top,
    /// bottom or floating).
    pub toolbar: ToolbarPlace,
    /// Tab order within each area.
    pub docks: Vec<Dock>,
    /// The shown dock of each area (others are its tabs).
    pub current: [Option<DockId>; 5],
    pub scene_w: f32,
    pub scene_collapsed: bool,
    /// 3D column's share of the width right of Scene.
    pub col_frac: f32,
    /// 2D area's share of the right column's height.
    pub row_frac: f32,
    /// 3D area's share of its column's height (over the Asset Browser).
    pub assets_frac: f32,
    /// Hammer: where the cross between the views is, across and down (0..1).
    pub cross: [f32; 2],
    /// Navigation or the page of a LogicSwap is in front, and expanded:
    /// Properties has the Asset Browser's room too ([`Docks::widen`]).
    pub expanded: bool,
    /// What the user chose for it, and the sizes dragged to there.
    pub navigation: Wide,
    /// The Debug Console stays in view in Play, under the game.
    pub console_pinned: bool,
    /// Its share of the height there.
    pub console_frac: f32,
}

/// The Navigation tab's size, kept with the arrangement: expanded or shrunk
/// and, expanded, its own [`Docks::col_frac`], `row_frac` and `assets_frac`
/// once they were dragged (until then the arrangement's). Shrunk, it is as
/// big as Properties is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wide {
    pub on: bool,
    pub fracs: [Option<f32>; 3],
}

impl Default for Wide {
    fn default() -> Wide {
        Wide { on: true, fracs: [None; 3] }
    }
}

impl Wide {
    fn to_value(self) -> String {
        let f = self.fracs.map(|f| f.map_or("-".into(), |f| format!("{f}")));
        format!("{},{}", if self.on { "expanded" } else { "shrunk" }, f.join(","))
    }

    fn parse(v: &str) -> Option<Wide> {
        let parts: Vec<&str> = v.split(',').map(str::trim).collect();
        let [on, fracs @ ..] = &parts[..] else { return None };
        let on = match *on {
            "expanded" => true,
            "shrunk" => false,
            _ => return None,
        };
        let frac = |i: usize| fracs.get(i)?.parse().ok().filter(|v: &f32| v.is_finite()).map(|v| v.clamp(0.1, 0.9));
        Some(Wide { on, fracs: [frac(0), frac(1), frac(2)] })
    }
}

/// `[Layout] toolbar`: the tool strip's place (the native editor's own key;
/// Python keeps it in its Qt `state`).
pub const TOOLBAR_KEY: &str = "toolbar";

/// Where the tool strip is: docked along an edge Python allows
/// (`setAllowedAreas(Top | Bottom | Right)`), or floating at a point with
/// the orientation it had.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolbarPlace {
    Right,
    Top,
    Bottom,
    Floating { x: f32, y: f32, vertical: bool },
}

/// How close to an edge (pixels) a dropped tool strip docks there.
pub const TOOLBAR_SNAP: f32 = 48.0;

impl ToolbarPlace {
    /// Whether it runs top to bottom.
    pub fn vertical(self) -> bool {
        match self {
            ToolbarPlace::Right => true,
            ToolbarPlace::Top | ToolbarPlace::Bottom => false,
            ToolbarPlace::Floating { vertical, .. } => vertical,
        }
    }

    pub fn to_value(self) -> String {
        match self {
            ToolbarPlace::Right => "right".into(),
            ToolbarPlace::Top => "top".into(),
            ToolbarPlace::Bottom => "bottom".into(),
            ToolbarPlace::Floating { x, y, vertical } => {
                format!("float,{},{},{}", x.round() as i64, y.round() as i64, if vertical { "v" } else { "h" })
            }
        }
    }

    pub fn parse(v: &str) -> Option<ToolbarPlace> {
        let parts: Vec<&str> = v.trim().split(',').map(str::trim).collect();
        match parts.as_slice() {
            ["right"] => Some(ToolbarPlace::Right),
            ["top"] => Some(ToolbarPlace::Top),
            ["bottom"] => Some(ToolbarPlace::Bottom),
            ["float", x, y, o] => Some(ToolbarPlace::Floating {
                x: x.parse().ok().filter(|v: &f32| v.is_finite())?,
                y: y.parse().ok().filter(|v: &f32| v.is_finite())?,
                vertical: match *o {
                    "v" => true,
                    "h" => false,
                    _ => return None,
                },
            }),
            _ => None,
        }
    }

    /// Where a strip dragged by its grip lands when let go at `at`, in
    /// `area` (the window between the menu and status bars): docked at the
    /// top, bottom or right edge when within [`TOOLBAR_SNAP`] of it, else
    /// floating there with the orientation it had (`was`).
    pub fn drop_at(at: egui::Pos2, area: Rect, was: ToolbarPlace) -> ToolbarPlace {
        if at.x >= area.right() - TOOLBAR_SNAP {
            ToolbarPlace::Right
        } else if at.y <= area.top() + TOOLBAR_SNAP {
            ToolbarPlace::Top
        } else if at.y >= area.bottom() - TOOLBAR_SNAP {
            ToolbarPlace::Bottom
        } else {
            ToolbarPlace::Floating { x: at.x, y: at.y, vertical: was.vertical() }
        }
    }
}

/// Where each area and separator is, for one window size.
#[derive(Clone, Debug, PartialEq)]
pub struct Arranged {
    pub areas: [Option<Rect>; 5],
    pub handles: Vec<(Handle, Rect)>,
}

impl Docks {
    /// `ui.py`'s arrangement for this layout.
    pub fn new(layout: ViewLayout) -> Docks {
        let hammer = layout == ViewLayout::Hammer;
        let dock = |id, area| Dock { id, area, visible: true, floating: None, out: None };
        let mut docks = vec![dock(DockId::Scene, Area::Left), dock(DockId::View3D, Area::Centre)];
        if hammer {
            // 3D and Top, then Front and Side.
            docks.extend([0, 1, 2].map(|v| dock(DockId::View2D(v), Area::Centre)));
            docks.push(dock(DockId::Properties, Area::Right));
            docks.push(dock(DockId::Assets, Area::Below));
        } else {
            docks.push(dock(DockId::Views2D, Area::Right));
            docks.push(dock(DockId::Properties, Area::Below));
            docks.push(dock(DockId::Assets, Area::Bottom));
        }
        let mut d = Docks {
            layout,
            toolbar: ToolbarPlace::Right,
            docks,
            current: [None; 5],
            scene_w: SCENE_W,
            scene_collapsed: hammer,
            col_frac: if hammer { 0.75 } else { 0.5 },
            row_frac: if hammer { 0.5 } else { 600.0 / 900.0 },
            assets_frac: 600.0 / 900.0,
            cross: [0.5; 2],
            expanded: false,
            navigation: Wide::default(),
            console_pinned: false,
            console_frac: 0.3,
        };
        for a in AREAS {
            d.current[a as usize] = d.tabs(a).first().copied();
        }
        d
    }

    /// Play's window split for the pinned console: the game's part, and the
    /// console's under it. None when it is not pinned.
    pub fn play_split(&self, full: Rect) -> Option<(Rect, Rect)> {
        if !self.console_pinned {
            return None;
        }
        let least = MIN_AREA.min(full.height() * 0.5);
        let h = (full.height() * self.console_frac).clamp(least, full.height() - least).round();
        let y = full.max.y - h;
        Some((
            Rect::from_min_max(full.min, pos2(full.max.x, y - SEPARATOR)),
            Rect::from_min_max(pos2(full.min.x, y), full.max),
        ))
    }

    pub fn get(&self, id: DockId) -> Option<&Dock> {
        self.docks.iter().find(|d| d.id == id)
    }

    fn get_mut(&mut self, id: DockId) -> Option<&mut Dock> {
        self.docks.iter_mut().find(|d| d.id == id)
    }

    /// The docks docked (visible, not floating) in `area`, in tab order.
    pub fn tabs(&self, area: Area) -> Vec<DockId> {
        self.docks.iter().filter(|d| d.area == area && d.visible && d.floating.is_none()).map(|d| d.id).collect()
    }

    /// The dock `area` shows.
    pub fn shown(&self, area: Area) -> Option<DockId> {
        let tabs = self.tabs(area);
        match self.current[area as usize] {
            Some(c) if tabs.contains(&c) => Some(c),
            _ => tabs.first().copied(),
        }
    }

    /// Hammer: the docks docked in the middle stand in a square, each a
    /// pane of its own, instead of behind tabs: two to a row, parted at the
    /// cross ([`Docks::cross`]). Empty when `area` shows tabs.
    pub fn panes(&self, area: Area, r: Rect) -> Vec<(DockId, Rect)> {
        let ids = self.tabs(area);
        if self.layout != ViewLayout::Hammer || area != Area::Centre || ids.len() < 2 {
            return Vec::new();
        }
        let rows: Vec<&[DockId]> = ids.chunks(2).collect();
        // The `i`th of `n` shares of `lo..hi`; of two, the first has `f`.
        let share = |lo: f32, hi: f32, i: usize, n: usize, f: f32| {
            let room = hi - lo - SEPARATOR * (n - 1) as f32;
            if n == 2 {
                let at = lo + room * f;
                return if i == 0 { (lo, at) } else { (at + SEPARATOR, hi) };
            }
            let at = lo + (room / n as f32 + SEPARATOR) * i as f32;
            (at, at + room / n as f32)
        };
        let mut out = Vec::new();
        for (y, row) in rows.iter().enumerate() {
            let (y0, y1) = share(r.min.y, r.max.y, y, rows.len(), self.cross[1]);
            for (x, id) in row.iter().enumerate() {
                let (x0, x1) = share(r.min.x, r.max.x, x, row.len(), self.cross[0]);
                out.push((*id, Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))));
            }
        }
        out
    }

    /// The separators between [`Docks::panes`]: across, and down.
    fn cross_handles(&self, r: Rect) -> Vec<(Handle, Rect)> {
        let panes = self.panes(Area::Centre, r);
        let mut out = Vec::new();
        if let [(_, a), rest @ ..] = &panes[..] {
            if a.max.x < r.max.x {
                let end = if panes.len() == 3 { a.max.y } else { r.max.y };
                out.push((Handle::CrossX, Rect::from_min_max(pos2(a.max.x, r.min.y), pos2(a.max.x + SEPARATOR, end))));
            }
            if (2..4).contains(&rest.len()) {
                out.push((Handle::CrossY, Rect::from_min_max(pos2(r.min.x, a.max.y), pos2(r.max.x, a.max.y + SEPARATOR))));
            }
        }
        out
    }

    /// The docks floating inside Fio's window, in drawing order.
    pub fn floating(&self) -> Vec<(DockId, Rect)> {
        self.docks.iter().filter(|d| d.visible && d.out.is_none()).filter_map(|d| d.floating.map(|r| (d.id, r))).collect()
    }

    /// The docks in windows of their own.
    pub fn outside(&self) -> Vec<(DockId, Out)> {
        self.docks.iter().filter(|d| d.visible).filter_map(|d| d.out.map(|o| (d.id, o))).collect()
    }

    pub fn is_outside(&self, id: DockId) -> bool {
        self.get(id).is_some_and(|d| d.visible && d.out.is_some())
    }

    /// Give the dock a window of its own at `out`.
    pub fn take_out(&mut self, id: DockId, out: Out) {
        if let Some(d) = self.get_mut(id) {
            d.floating.get_or_insert(Rect::from_min_size(pos2(80.0, 80.0), egui::vec2(420.0, 480.0)));
            (d.out, d.visible) = (Some(out), true);
        }
    }

    /// Whether the dock is on screen (docked and its area's shown tab, or
    /// floating).
    pub fn is_showing(&self, id: DockId) -> bool {
        match self.get(id) {
            Some(d) if d.visible => {
                d.floating.is_some() || self.shown(d.area) == Some(id) || (self.layout == ViewLayout::Hammer && d.area == Area::Centre)
            }
            _ => false,
        }
    }

    pub fn select(&mut self, id: DockId) {
        if let Some(d) = self.get(id) {
            self.current[d.area as usize] = Some(id);
        }
    }

    /// Float at `rect` in Fio's window.
    pub fn float(&mut self, id: DockId, rect: Rect) {
        if let Some(d) = self.get_mut(id) {
            d.floating = Some(rect);
            d.out = None;
            d.visible = true;
        }
    }

    /// Dock into `area` as its shown tab.
    pub fn dock(&mut self, id: DockId, area: Area) {
        let Some(i) = self.docks.iter().position(|d| d.id == id) else { return };
        let mut d = self.docks.remove(i);
        if d.area != area {
            // Last of the new area's tabs.
            d.area = area;
            let at = self.docks.iter().rposition(|o| o.area == area).map(|p| p + 1).unwrap_or(self.docks.len());
            self.docks.insert(at, d);
        } else {
            self.docks.insert(i, d);
        }
        let d = self.get_mut(id).unwrap();
        d.floating = None;
        d.out = None;
        d.visible = true;
        self.current[area as usize] = Some(id);
    }

    /// The float button / a double click on the title bar: a docked dock
    /// floats at `rect`, a floating one docks back where it was.
    pub fn toggle_float(&mut self, id: DockId, rect: Rect) {
        match self.get(id) {
            Some(d) if d.floating.is_some() => {
                let area = d.area;
                self.dock(id, area);
            }
            Some(_) => self.float(id, rect),
            None => {}
        }
    }

    pub fn close(&mut self, id: DockId) {
        if let Some(d) = self.get_mut(id) {
            d.visible = false;
        }
    }

    /// View menu: show or hide.
    pub fn set_visible(&mut self, id: DockId, on: bool) {
        if on {
            if let Some(d) = self.get_mut(id) {
                d.visible = true;
                let (area, floating) = (d.area, d.floating.is_some());
                if !floating {
                    self.current[area as usize] = Some(id);
                }
            }
        } else {
            self.close(id);
        }
    }

    pub fn scene_width(&self) -> f32 {
        if self.scene_collapsed {
            STRIP_W
        } else {
            self.scene_w
        }
    }

    /// Lay the docked areas out in `full`: Scene, then the 3D column (3D
    /// over the Asset Browser) and the right column (2D over Properties).
    /// An empty area gives its room to its neighbour.
    pub fn arrange(&self, full: Rect) -> Arranged {
        let mut areas = [None; 5];
        let mut handles = Vec::new();
        let [col_frac, row_frac, assets_frac] = self.fracs();
        let has = |a: Area| !self.tabs(a).is_empty();
        let mut x0 = full.min.x;
        if has(Area::Left) {
            let w = self.scene_width().min(full.width() * 0.5);
            areas[Area::Left as usize] = Some(Rect::from_min_max(full.min, pos2(x0 + w, full.max.y)));
            if !self.scene_collapsed {
                handles.push((Handle::Left, Rect::from_min_max(pos2(x0 + w, full.min.y), pos2(x0 + w + SEPARATOR, full.max.y))));
            }
            x0 += w + SEPARATOR;
        }
        let rest = Rect::from_min_max(pos2(x0, full.min.y), full.max);
        let right_col = has(Area::Right) || has(Area::Below);
        let centre_col = has(Area::Centre) || has(Area::Bottom);
        let (centre, right) = match (centre_col, right_col) {
            (true, true) => {
                let w = (rest.width() - SEPARATOR).max(0.0);
                let a = (w * col_frac).clamp(MIN_AREA.min(w * 0.5), (w - MIN_AREA).max(w * 0.5));
                let split = rest.min.x + a;
                handles.push((Handle::Columns, Rect::from_min_max(pos2(split, rest.min.y), pos2(split + SEPARATOR, rest.max.y))));
                (
                    Some(Rect::from_min_max(rest.min, pos2(split, rest.max.y))),
                    Some(Rect::from_min_max(pos2(split + SEPARATOR, rest.min.y), rest.max)),
                )
            }
            (true, false) => (Some(rest), None),
            (false, true) => (None, Some(rest)),
            (false, false) => (None, None),
        };
        if let Some(col) = centre {
            match (has(Area::Centre), has(Area::Bottom)) {
                (true, true) => {
                    let h = (col.height() - SEPARATOR).max(0.0);
                    let a = (h * assets_frac).clamp(MIN_AREA.min(h * 0.5), (h - MIN_AREA).max(h * 0.5));
                    let split = col.min.y + a;
                    handles.push((Handle::Assets, Rect::from_min_max(pos2(col.min.x, split), pos2(col.max.x, split + SEPARATOR))));
                    areas[Area::Centre as usize] = Some(Rect::from_min_max(col.min, pos2(col.max.x, split)));
                    areas[Area::Bottom as usize] = Some(Rect::from_min_max(pos2(col.min.x, split + SEPARATOR), col.max));
                }
                (true, false) => areas[Area::Centre as usize] = Some(col),
                (false, true) => areas[Area::Bottom as usize] = Some(col),
                (false, false) => {}
            }
        }
        if let Some(col) = right {
            match (has(Area::Right), has(Area::Below)) {
                (true, true) => {
                    let h = (col.height() - SEPARATOR).max(0.0);
                    let a = (h * row_frac).clamp(MIN_AREA.min(h * 0.5), (h - MIN_AREA).max(h * 0.5));
                    let split = col.min.y + a;
                    handles.push((Handle::Rows, Rect::from_min_max(pos2(col.min.x, split), pos2(col.max.x, split + SEPARATOR))));
                    areas[Area::Right as usize] = Some(Rect::from_min_max(col.min, pos2(col.max.x, split)));
                    areas[Area::Below as usize] = Some(Rect::from_min_max(pos2(col.min.x, split + SEPARATOR), col.max));
                }
                (true, false) => areas[Area::Right as usize] = Some(col),
                (false, true) => areas[Area::Below as usize] = Some(col),
                (false, false) => {}
            }
        }
        if self.expanded {
            self.widen(&mut areas, &mut handles);
        }
        if let Some(r) = areas[Area::Centre as usize] {
            handles.extend(self.cross_handles(r));
        }
        Arranged { areas, handles }
    }

    /// The area Properties takes when expanded, and its own: the Asset
    /// Browser's, beside or under it, while nothing else is docked there.
    /// `None`: there is nothing to take (it is hidden, floating, or the two
    /// share an area or stand corner to corner).
    pub fn expands_over(&self) -> Option<(Area, Area)> {
        let docked = |id| self.get(id).filter(|d| d.visible && d.floating.is_none()).map(|d| d.area);
        let (own, over) = (docked(DockId::Properties)?, docked(DockId::Assets)?);
        let beside = |a, b| matches!((a, b), (Area::Bottom, Area::Below) | (Area::Centre, Area::Bottom) | (Area::Right, Area::Below));
        (self.tabs(over).len() == 1 && (beside(own, over) || beside(over, own))).then_some((own, over))
    }

    /// Give Properties' area the Asset Browser's too. Side by side, the 3D
    /// view ends where the panel begins.
    fn widen(&self, areas: &mut [Option<Rect>; 5], handles: &mut Vec<(Handle, Rect)>) {
        let Some((own, over)) = self.expands_over() else { return };
        let (Some(a), Some(b)) = (areas[own as usize], areas[over as usize]) else { return };
        areas[over as usize] = None;
        if matches!((own, over), (Area::Bottom, Area::Below) | (Area::Below, Area::Bottom)) {
            let r = Rect::from_min_max(pos2(a.min.x.min(b.min.x), a.min.y), pos2(a.max.x.max(b.max.x), a.max.y));
            areas[own as usize] = Some(r);
            // What stood over the Asset Browser comes down, or goes up, to it.
            let above = if over == Area::Bottom { Area::Centre } else { Area::Right };
            if let Some(v) = &mut areas[above as usize] {
                v.max.y = r.min.y - SEPARATOR;
            }
            let (keep, drop) = if own == Area::Below { (Handle::Rows, Handle::Assets) } else { (Handle::Assets, Handle::Rows) };
            handles.retain(|h| h.0 != drop);
            for (h, at) in handles.iter_mut() {
                if *h == keep {
                    (at.min.x, at.max.x) = (r.min.x, r.max.x);
                } else if *h == Handle::Columns {
                    at.max.y = r.min.y - SEPARATOR;
                }
            }
        } else {
            areas[own as usize] = Some(a.union(b));
            let drop = if own == Area::Right || own == Area::Below { Handle::Rows } else { Handle::Assets };
            handles.retain(|h| h.0 != drop);
        }
    }

    /// `col_frac`, `row_frac` and `assets_frac` as they are now.
    fn fracs(&self) -> [f32; 3] {
        let usual = [self.col_frac, self.row_frac, self.assets_frac];
        if !self.expanded || self.expands_over().is_none() {
            return usual;
        }
        std::array::from_fn(|i| self.navigation.fracs[i].unwrap_or(usual[i]))
    }

    /// One of them, dragged: expanded and shrunk each keep their own.
    fn set_frac(&mut self, i: usize, to: f32) {
        let to = to.clamp(0.1, 0.9);
        if self.expanded && self.expands_over().is_some() {
            self.navigation.fracs[i] = Some(to);
        } else {
            *[&mut self.col_frac, &mut self.row_frac, &mut self.assets_frac][i] = to;
        }
    }

    /// A separator dragged to `at` (the pointer), within `full`.
    pub fn drag_handle(&mut self, h: Handle, at: egui::Pos2, full: Rect) {
        let arr = self.arrange(full);
        match h {
            Handle::Left => self.scene_w = (at.x - full.min.x).clamp(SCENE_MIN_W, SCENE_MAX_W),
            Handle::Columns => {
                if let (Some(c), Some(r)) = (arr.areas[1].or(arr.areas[4]), arr.areas[2].or(arr.areas[3])) {
                    let w = r.max.x - c.min.x - SEPARATOR;
                    if w > 0.0 {
                        self.set_frac(0, (at.x - c.min.x) / w);
                    }
                }
            }
            Handle::Rows => {
                if let (Some(t), Some(b)) = (arr.areas[2], arr.areas[3]) {
                    let h = b.max.y - t.min.y - SEPARATOR;
                    if h > 0.0 {
                        self.set_frac(1, (at.y - t.min.y) / h);
                    }
                }
            }
            Handle::CrossX | Handle::CrossY => {
                if let Some(r) = arr.areas[Area::Centre as usize] {
                    let f = (at - r.min) / (r.size() - egui::Vec2::splat(SEPARATOR)).max(egui::Vec2::splat(1.0));
                    let (i, f) = if h == Handle::CrossX { (0, f.x) } else { (1, f.y) };
                    self.cross[i] = f.clamp(0.1, 0.9);
                }
            }
            Handle::Assets => {
                if let (Some(t), Some(b)) = (arr.areas[1], arr.areas[4]) {
                    let h = b.max.y - t.min.y - SEPARATOR;
                    if h > 0.0 {
                        self.set_frac(2, (at.y - t.min.y) / h);
                    }
                }
            }
        }
    }

    /// The docked area under `p` (Shift-drag docking).
    pub fn area_at(&self, full: Rect, p: egui::Pos2) -> Option<Area> {
        let arr = self.arrange(full);
        if let Some(a) = AREAS.into_iter().find(|a| arr.areas[*a as usize].is_some_and(|r| r.contains(p))) {
            return Some(a);
        }
        // An empty area is a target too: its home edge of the window.
        let edge = 60.0;
        if p.x < full.min.x + edge {
            Some(Area::Left)
        } else if p.x > full.max.x - edge && p.y > full.center().y {
            Some(Area::Below)
        } else if p.x > full.max.x - edge {
            Some(Area::Right)
        } else if p.y > full.max.y - edge {
            Some(Area::Bottom)
        } else {
            None
        }
    }
}

/// `[Layout]` keys: the Python editor's own two for the Scene dock, and
/// the native editor's arrangement (`docks`; Python keeps Qt's opaque
/// `state` there, which this leaves alone).
pub const LAYOUT_SECTION: &str = "Layout";
pub const SCENE_COLLAPSED_KEY: &str = "scene_hierarchy_collapsed";
pub const SCENE_WIDTH_KEY: &str = "scene_hierarchy_width";
const CONSOLE_PINNED_KEY: &str = "console_pinned";
const CONSOLE_HEIGHT_KEY: &str = "console_height";
pub const DOCKS_KEY: &str = "docks";
/// The Hammer-inspired layout's own arrangement: as `docks`, and with where
/// the cross is and whether Scene is folded (1) after its fractions.
pub const DOCKS_HAMMER_KEY: &str = "docks_hammer";

impl DockId {
    fn key(self) -> &'static str {
        match self {
            DockId::Scene => "scene",
            DockId::View3D => "view3d",
            DockId::Views2D => "views2d",
            DockId::View2D(0) => "top",
            DockId::View2D(1) => "front",
            DockId::View2D(_) => "side",
            DockId::Properties => "properties",
            DockId::Assets => "assets",
        }
    }

    fn from_key(k: &str) -> Option<DockId> {
        Some(match k {
            "scene" => DockId::Scene,
            "view3d" => DockId::View3D,
            "views2d" => DockId::Views2D,
            "top" => DockId::View2D(0),
            "front" => DockId::View2D(1),
            "side" => DockId::View2D(2),
            "properties" => DockId::Properties,
            "assets" => DockId::Assets,
            _ => return None,
        })
    }
}

fn area_from(n: &str) -> Option<Area> {
    AREAS.get(n.parse::<usize>().ok()?).copied()
}

impl Docks {
    /// The arrangement as one `[Layout] docks` value:
    /// `1|col_frac,row_frac[,assets_frac]|current per area|dock;dock...`, a dock being
    /// `key,area,visible[,x,y,w,h]` (the rect while floating), in tab order.
    pub fn to_value(&self) -> String {
        let cur: Vec<&str> = self.current.iter().map(|c| c.map(DockId::key).unwrap_or("-")).collect();
        let docks: Vec<String> = self
            .docks
            .iter()
            .map(|d| {
                let mut e = format!("{},{},{}", d.id.key(), d.area as usize, d.visible as u8);
                if let Some(r) = d.floating {
                    e += &format!(",{},{},{},{}", r.min.x.round(), r.min.y.round(), r.width().round(), r.height().round());
                }
                e
            })
            .collect();
        let mut fr = format!("{},{},{}", self.col_frac, self.row_frac, self.assets_frac);
        if self.layout == ViewLayout::Hammer {
            fr += &format!(",{},{},{}", self.cross[0], self.cross[1], u8::from(self.scene_collapsed));
        }
        format!("1|{fr}|{}|{}", cur.join(","), docks.join(";"))
    }

    /// Restore what [`Docks::to_value`] wrote, as far as it fits this
    /// layout: docks the layout lacks are skipped, ones the value lacks
    /// keep their defaults. A malformed value changes nothing.
    pub fn apply_value(&mut self, v: &str) {
        let parts: Vec<&str> = v.trim().split('|').collect();
        if parts.len() != 4 || parts[0] != "1" {
            return;
        }
        let fr: Vec<f32> = parts[1].split(',').filter_map(|x| x.parse().ok()).collect();
        let mut restored = Vec::new();
        for e in parts[3].split(';') {
            let f: Vec<&str> = e.split(',').collect();
            if f.len() != 3 && f.len() != 7 {
                return;
            }
            let (Some(id), Some(area)) = (DockId::from_key(f[0]), area_from(f[1])) else { return };
            let nums: Vec<f32> = f[3..].iter().filter_map(|x| x.parse().ok()).collect();
            if nums.len() != f.len() - 3 {
                return;
            }
            let floating = (nums.len() == 4).then(|| Rect::from_min_size(pos2(nums[0], nums[1]), egui::vec2(nums[2].max(1.0), nums[3].max(1.0))));
            restored.push(Dock { id, area, visible: f[2] == "1", floating, out: None });
        }
        // The layout's docks, in the saved order, then any it did not save.
        let mut docks: Vec<Dock> = restored.into_iter().filter(|d| self.get(d.id).is_some()).collect();
        for d in &self.docks {
            if !docks.iter().any(|x| x.id == d.id) {
                docks.push(d.clone());
            }
        }
        self.docks = docks;
        if let [c, r, ..] = fr[..] {
            self.col_frac = c.clamp(0.1, 0.9);
            self.row_frac = r.clamp(0.1, 0.9);
        }
        if let [_, _, a, ..] = fr[..] {
            self.assets_frac = a.clamp(0.1, 0.9);
        }
        if let (ViewLayout::Hammer, [_, _, _, x, y, folded]) = (self.layout, &fr[..]) {
            self.cross = [x.clamp(0.1, 0.9), y.clamp(0.1, 0.9)];
            self.scene_collapsed = *folded != 0.0;
        }
        for (i, c) in parts[2].split(',').enumerate().take(AREAS.len()) {
            self.current[i] = DockId::from_key(c).filter(|id| self.get(*id).is_some());
        }
    }

    fn docks_key(&self) -> &'static str {
        match self.layout {
            ViewLayout::Radiant => DOCKS_KEY,
            ViewLayout::Hammer => DOCKS_HAMMER_KEY,
        }
    }

    fn outside_key(&self) -> &'static str {
        match self.layout {
            ViewLayout::Radiant => "panel_windows",
            ViewLayout::Hammer => "panel_windows_hammer",
        }
    }

    /// The panels' own windows, as `[Layout] panel_windows` keeps them:
    /// `key,width,height,x,y;...` (`-`: no place).
    fn outside_value(&self) -> String {
        let one = |d: &Dock| {
            let o = d.out?;
            let (x, y) = o.at.map_or(("-".into(), "-".into()), |(x, y)| (x.to_string(), y.to_string()));
            Some(format!("{},{},{},{x},{y}", d.id.key(), o.size.0, o.size.1))
        };
        self.docks.iter().filter_map(one).collect::<Vec<_>>().join(";")
    }

    /// What [`Docks::outside_value`] wrote; an entry that makes no sense is
    /// left out (its dock floats inside).
    fn apply_outside(&mut self, v: &str) {
        for e in v.split(';') {
            let f: Vec<&str> = e.split(',').map(str::trim).collect();
            let [key, w, h, x, y] = f[..] else { continue };
            let (Some(id), Ok(w), Ok(h)) = (DockId::from_key(key), w.parse::<u32>(), h.parse::<u32>()) else { continue };
            if (100..=16384).contains(&w) && (80..=16384).contains(&h) {
                let was = self.get(id).map(|d| (d.visible, d.floating.is_some()));
                if let Some((visible, true)) = was {
                    self.take_out(id, Out { at: x.parse().ok().zip(y.parse().ok()), size: (w, h) });
                    if !visible {
                        self.close(id);
                    }
                }
            }
        }
    }

    fn navigation_key(&self) -> &'static str {
        match self.layout {
            ViewLayout::Radiant => "navigation",
            ViewLayout::Hammer => "navigation_hammer",
        }
    }

    /// Read the `[Layout]` keys from settings.ini's text.
    pub fn load_ini(&mut self, text: &str) {
        use crate::settings::{get_ini, parse_bool};
        if let Some(v) = get_ini(text, LAYOUT_SECTION, self.docks_key()) {
            self.apply_value(&v);
        }
        if let Some(v) = get_ini(text, LAYOUT_SECTION, self.outside_key()) {
            self.apply_outside(&v);
        }
        if let Some(w) = get_ini(text, LAYOUT_SECTION, self.navigation_key()).and_then(|v| Wide::parse(&v)) {
            self.navigation = w;
        }
        if let Some(t) = get_ini(text, LAYOUT_SECTION, TOOLBAR_KEY).and_then(|v| ToolbarPlace::parse(&v)) {
            self.toolbar = t;
        }
        if let Some(b) = get_ini(text, LAYOUT_SECTION, CONSOLE_PINNED_KEY).and_then(|v| parse_bool(&v)) {
            self.console_pinned = b;
        }
        if let Some(f) = get_ini(text, LAYOUT_SECTION, CONSOLE_HEIGHT_KEY).and_then(|v| v.trim().parse::<f32>().ok()).filter(|f| f.is_finite()) {
            self.console_frac = f.clamp(0.1, 0.9);
        }
        let folded = get_ini(text, LAYOUT_SECTION, SCENE_COLLAPSED_KEY).and_then(|v| parse_bool(&v));
        if let Some(b) = folded.filter(|_| self.layout == ViewLayout::Radiant) {
            self.scene_collapsed = b;
        }
        if let Some(w) = get_ini(text, LAYOUT_SECTION, SCENE_WIDTH_KEY).and_then(|v| v.trim().parse::<f32>().ok()) {
            self.scene_w = w.clamp(SCENE_MIN_W, SCENE_MAX_W);
        }
    }

    /// settings.ini's text with the `[Layout]` keys written (Python's
    /// spellings: `True`/`False`, a whole width).
    pub fn store_ini(&self, text: &str) -> String {
        use crate::settings::set_ini;
        let t = match self.layout {
            ViewLayout::Radiant => set_ini(text, LAYOUT_SECTION, SCENE_COLLAPSED_KEY, if self.scene_collapsed { "True" } else { "False" }),
            ViewLayout::Hammer => text.to_string(),
        };
        let t = set_ini(&t, LAYOUT_SECTION, SCENE_WIDTH_KEY, &format!("{}", self.scene_w.round() as i64));
        let t = set_ini(&t, LAYOUT_SECTION, TOOLBAR_KEY, &self.toolbar.to_value());
        let t = set_ini(&t, LAYOUT_SECTION, CONSOLE_PINNED_KEY, if self.console_pinned { "True" } else { "False" });
        let t = set_ini(&t, LAYOUT_SECTION, CONSOLE_HEIGHT_KEY, &format!("{:.3}", self.console_frac));
        let t = set_ini(&t, LAYOUT_SECTION, self.navigation_key(), &self.navigation.to_value());
        let out = self.outside_value();
        let t = if out.is_empty() && crate::settings::get_ini(&t, LAYOUT_SECTION, self.outside_key()).is_none() { t } else { set_ini(&t, LAYOUT_SECTION, self.outside_key(), &out) };
        set_ini(&t, LAYOUT_SECTION, self.docks_key(), &self.to_value())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_outside_is_remembered_and_comes_back_in() {
        for layout in [ViewLayout::Radiant, ViewLayout::Hammer] {
            let mut d = Docks::new(layout);
            assert!(!d.store_ini("").contains("panel_windows"));
            let out = Out { at: Some((-1500, 60)), size: (700, 900) };
            d.take_out(DockId::Properties, out);
            d.take_out(DockId::Assets, Out { at: None, size: (500, 400) });
            assert!(d.floating().is_empty() && d.is_showing(DockId::Properties) && d.is_outside(DockId::Properties));
            assert!(!d.tabs(Area::Below).contains(&DockId::Properties));
            let ini = d.store_ini("");
            let mut e = Docks::new(layout);
            e.load_ini(&ini);
            assert_eq!(e.outside(), d.outside());
            // Closed, it opens again where it was.
            e.close(DockId::Properties);
            assert!(!e.is_outside(DockId::Properties));
            let mut f = Docks::new(layout);
            f.load_ini(&e.store_ini(&ini));
            assert!(!f.is_outside(DockId::Properties));
            f.set_visible(DockId::Properties, true);
            assert!(f.outside().contains(&(DockId::Properties, out)));
            // Its Dock button, and a drop inside.
            f.toggle_float(DockId::Properties, Rect::NOTHING);
            f.float(DockId::Assets, Rect::from_min_size(pos2(5.0, 5.0), egui::vec2(300.0, 200.0)));
            assert!(f.outside().is_empty() && f.floating().len() == 1);
            let mut g = Docks::new(layout);
            g.load_ini(&f.store_ini(&ini));
            assert!(g.outside().is_empty());
            for bad in ["x", "properties,1,1,0,0", "properties,700,x,0,0", "nobody,700,700,0,0", ";;"] {
                g.apply_outside(bad);
                assert!(g.outside().is_empty(), "{bad}");
            }
        }
    }

    #[test]
    fn a_pinned_console_shares_plays_window_and_is_remembered() {
        let full = Rect::from_min_max(pos2(3.0, 40.0), pos2(1233.0, 756.0));
        let mut d = Docks::new(ViewLayout::Radiant);
        assert_eq!(d.play_split(full), None);
        d.console_pinned = true;
        for frac in [0.1, 0.3, 0.9] {
            d.console_frac = frac;
            let (game, console) = d.play_split(full).unwrap();
            assert_eq!((game.min, console.max), (full.min, full.max));
            assert_eq!(console.min.y - game.max.y, SEPARATOR);
            assert!(game.height() >= MIN_AREA - SEPARATOR && console.height() >= MIN_AREA, "{frac}");
        }
        d.console_frac = 0.45;
        let mut e = Docks::new(ViewLayout::Hammer);
        e.load_ini(&d.store_ini("; mine\n"));
        assert!(e.console_pinned && e.console_frac == 0.45);
        e.load_ini("[Layout]\nconsole_pinned = no\nconsole_height = nan\n");
        assert!(!e.console_pinned && e.console_frac == 0.45);
    }

    #[test]
    fn toolbar_place_drops_and_round_trips() {
        let area = Rect::from_min_max(pos2(0.0, 30.0), pos2(1280.0, 760.0));
        let was = ToolbarPlace::Right;
        assert_eq!(ToolbarPlace::drop_at(pos2(1260.0, 400.0), area, was), ToolbarPlace::Right);
        assert_eq!(ToolbarPlace::drop_at(pos2(600.0, 40.0), area, was), ToolbarPlace::Top);
        assert_eq!(ToolbarPlace::drop_at(pos2(600.0, 750.0), area, was), ToolbarPlace::Bottom);
        let f = ToolbarPlace::drop_at(pos2(600.0, 400.0), area, ToolbarPlace::Top);
        assert_eq!(f, ToolbarPlace::Floating { x: 600.0, y: 400.0, vertical: false });
        for p in [ToolbarPlace::Right, ToolbarPlace::Top, ToolbarPlace::Bottom, f] {
            assert_eq!(ToolbarPlace::parse(&p.to_value()), Some(p));
        }
        assert_eq!(ToolbarPlace::parse("left"), None);
        assert_eq!(ToolbarPlace::parse("float,1,nan,v"), None);
        // Saved with the layout; Reset puts it back on the right.
        let mut d = Docks::new(ViewLayout::Radiant);
        d.toolbar = ToolbarPlace::Top;
        let text = d.store_ini("");
        let mut e = Docks::new(ViewLayout::Radiant);
        e.load_ini(&text);
        assert_eq!(e.toolbar, ToolbarPlace::Top);
        assert_eq!(Docks::new(ViewLayout::Radiant).toolbar, ToolbarPlace::Right);
    }

    fn full() -> Rect {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1204.0, 804.0))
    }

    #[test]
    fn radiant_is_python_s_arrangement() {
        let d = Docks::new(ViewLayout::Radiant);
        assert_eq!(d.tabs(Area::Right), vec![DockId::Views2D]);
        let a = d.arrange(full());
        let [l, c, r, b, assets] = a.areas.map(Option::unwrap);
        assert_eq!(l.width(), SCENE_W);
        // 3D : 2D 50:50; 2D : Properties 600:300; 3D : Asset Browser 600:300.
        assert!((c.width() - r.width()).abs() < 1.0);
        assert!((r.height() / b.height() - 2.0).abs() < 0.02);
        assert_eq!(r.max.y + SEPARATOR, b.min.y);
        assert!((c.height() / assets.height() - 2.0).abs() < 0.02);
        assert_eq!((c.max.y + SEPARATOR, c.width()), (assets.min.y, assets.width()));
        assert_eq!(a.handles.len(), 4);
    }

    #[test]
    fn expanded_properties_take_the_asset_browser_s_room() {
        // Beside it: the panel is as wide as both, the views end above it.
        let mut d = Docks::new(ViewLayout::Radiant);
        d.assets_frac = 0.5;
        let was = d.arrange(full());
        d.expanded = true;
        let a = d.arrange(full());
        let [_, c, r, b, assets] = a.areas;
        let (c, r, b) = (c.unwrap(), r.unwrap(), b.unwrap());
        assert_eq!(assets, None);
        assert_eq!((b.min.x, b.max), (c.min.x, pos2(r.max.x, full().max.y)));
        assert_eq!((c.max.y, r.max.y), (b.min.y - SEPARATOR, b.min.y - SEPARATOR));
        assert!(a.handles.iter().all(|h| h.0 != Handle::Assets));
        // Shrunk, all is as it was.
        d.expanded = false;
        assert_eq!(d.arrange(full()), was);
        // Over it: the whole column.
        let mut d = Docks::new(ViewLayout::Hammer);
        d.expanded = true;
        let a = d.arrange(full());
        assert_eq!(a.areas[Area::Right as usize].unwrap().height(), full().height());
        assert_eq!(a.areas[Area::Below as usize], None);
        // With no Asset Browser there is nothing to take.
        d.close(DockId::Assets);
        assert_eq!(d.expands_over(), None);
    }

    /// Expanded and shrunk each keep the size they were dragged to, through
    /// a restart; expanded is how it starts.
    #[test]
    fn navigation_remembers_its_size() {
        for (layout, handle, at) in [(ViewLayout::Radiant, Handle::Rows, pos2(900.0, 300.0)), (ViewLayout::Hammer, Handle::Columns, pos2(700.0, 400.0))] {
            let mut d = Docks::new(layout);
            assert!(d.navigation.on, "expanded from the first time");
            let usual = d.arrange(full());
            d.expanded = true;
            d.drag_handle(handle, at, full());
            let wide = d.arrange(full());
            assert_ne!(wide, usual);
            d.expanded = false;
            assert_eq!(d.arrange(full()), usual, "Properties and the Asset Browser are as they were");
            // Dragged there, the other keeps its own.
            d.drag_handle(handle, at + egui::vec2(60.0, 60.0), full());
            let usual = d.arrange(full());
            d.expanded = true;
            assert_eq!(d.arrange(full()), wide);
            d.navigation.on = false;
            let mut e = Docks::new(layout);
            e.load_ini(&d.store_ini(""));
            assert!(!e.navigation.on && !e.expanded);
            assert_eq!(e.arrange(full()), usual);
            e.expanded = true;
            assert_eq!(e.arrange(full()), wide);
        }
    }

    #[test]
    fn hammer_stands_the_views_in_a_square() {
        let mut d = Docks::new(ViewLayout::Hammer);
        assert!(d.scene_collapsed, "Scene starts folded");
        let views = [DockId::View3D, DockId::View2D(0), DockId::View2D(1), DockId::View2D(2)];
        assert!(views.iter().all(|v| d.is_showing(*v)));
        assert_eq!((d.tabs(Area::Right), d.tabs(Area::Below)), (vec![DockId::Properties], vec![DockId::Assets]));
        let a = d.arrange(full());
        let r = a.areas[Area::Centre as usize].unwrap();
        // The whole height, and most of the width.
        assert_eq!(r.height(), full().height());
        assert!(r.width() > full().width() * 0.65);
        let p = d.panes(Area::Centre, r);
        assert_eq!(p.iter().map(|p| p.0).collect::<Vec<_>>(), views);
        let size = p[0].1.size();
        assert!(p.iter().all(|p| (p.1.size() - size).length() < 0.01), "{p:?}");
        assert_eq!((p[0].1.min, p[3].1.max), (r.min, r.max));
        // The cross is dragged, and stays within the views.
        d.drag_handle(Handle::CrossX, pos2(r.min.x + r.width() * 0.25, 0.0), full());
        d.drag_handle(Handle::CrossY, pos2(0.0, 9999.0), full());
        assert!((d.cross[0] - 0.25).abs() < 0.01 && d.cross[1] == 0.9);
        d.cross = [0.5; 2];
        // Front floats, and Side takes the row; back, it is where it was.
        let w = Rect::from_min_size(pos2(100.0, 100.0), egui::vec2(400.0, 300.0));
        d.toggle_float(DockId::View2D(1), w);
        assert_eq!(d.floating(), vec![(DockId::View2D(1), w)]);
        assert_eq!(d.panes(Area::Centre, r)[2].1.width(), r.width());
        d.toggle_float(DockId::View2D(1), w);
        assert_eq!(d.panes(Area::Centre, r), p);
        // One view left has all of it.
        for v in &views[1..] {
            d.close(*v);
        }
        assert!(d.panes(Area::Centre, r).is_empty());
        assert_eq!(d.shown(Area::Centre), Some(DockId::View3D));
        assert!(Docks::new(ViewLayout::Radiant).panes(Area::Centre, r).is_empty());
    }

    #[test]
    fn floating_the_shown_tab_shows_the_next() {
        let mut d = Docks::new(ViewLayout::Radiant);
        d.dock(DockId::Properties, Area::Right);
        assert_eq!(d.shown(Area::Right), Some(DockId::Properties));
        d.float(DockId::Properties, full());
        assert_eq!(d.shown(Area::Right), Some(DockId::Views2D));
    }

    #[test]
    fn empty_areas_give_room_and_closed_docks_come_back() {
        let mut d = Docks::new(ViewLayout::Radiant);
        d.close(DockId::Properties);
        let a = d.arrange(full());
        assert!(a.areas[Area::Below as usize].is_none());
        assert_eq!(a.areas[Area::Right as usize].unwrap().height(), full().height());
        d.float(DockId::View3D, full());
        d.close(DockId::Assets);
        let a = d.arrange(full());
        assert!(a.areas[Area::Centre as usize].is_none());
        assert_eq!(a.areas[Area::Right as usize].unwrap().min.x, SCENE_W + SEPARATOR);
        d.set_visible(DockId::Properties, true);
        assert!(d.is_showing(DockId::Properties));
    }

    #[test]
    fn shift_dock_moves_a_dock_to_another_area() {
        let mut d = Docks::new(ViewLayout::Radiant);
        d.float(DockId::Properties, full());
        let a = d.arrange(full());
        let target = d.area_at(full(), a.areas[Area::Centre as usize].unwrap().center()).unwrap();
        d.dock(DockId::Properties, target);
        assert_eq!(d.tabs(Area::Centre), vec![DockId::View3D, DockId::Properties]);
        assert_eq!(d.shown(Area::Centre), Some(DockId::Properties));
        assert!(d.tabs(Area::Below).is_empty());
    }

    #[test]
    fn each_layout_keeps_its_own_arrangement() {
        let mut r = Docks::new(ViewLayout::Radiant);
        r.close(DockId::Assets);
        r.col_frac = 0.4;
        let text = r.store_ini("");
        let mut h = Docks::new(ViewLayout::Hammer);
        h.load_ini(&text);
        assert_eq!(h, Docks::new(ViewLayout::Hammer), "nothing of Radiant's");
        h.cross = [0.3, 0.6];
        h.scene_collapsed = false;
        h.toolbar = ToolbarPlace::Top;
        let text = h.store_ini(&text);
        let load = |l| {
            let mut d = Docks::new(l);
            d.load_ini(&text);
            d
        };
        assert_eq!(load(ViewLayout::Hammer), h);
        r.toolbar = ToolbarPlace::Top;
        assert_eq!(load(ViewLayout::Radiant), r);
    }

    #[test]
    fn handles_resize_within_limits() {
        let mut d = Docks::new(ViewLayout::Radiant);
        d.drag_handle(Handle::Left, pos2(1000.0, 10.0), full());
        assert_eq!(d.scene_w, SCENE_MAX_W);
        d.drag_handle(Handle::Rows, pos2(900.0, 400.0), full());
        let a = d.arrange(full());
        assert!((a.areas[2].unwrap().max.y - 400.0).abs() < 1.0);
    }

    #[test]
    fn layout_round_trips_through_settings_ini() {
        let mut d = Docks::new(ViewLayout::Radiant);
        d.float(DockId::Views2D, Rect::from_min_size(pos2(300.0, 200.0), egui::vec2(500.0, 400.0)));
        d.dock(DockId::View3D, Area::Left);
        d.close(DockId::Properties);
        d.col_frac = 0.4;
        d.scene_collapsed = true;
        d.scene_w = 260.0;
        let text = d.store_ini("[Layout]\nstate = 00ff\n");
        assert!(text.contains("state = 00ff"), "Python's Qt state is kept");
        assert!(text.contains("scene_hierarchy_collapsed = True"));
        assert!(text.contains("scene_hierarchy_width = 260"));
        let mut back = Docks::new(ViewLayout::Radiant);
        back.load_ini(&text);
        assert_eq!(back, d);
        // Garbage changes nothing.
        let mut g = Docks::new(ViewLayout::Radiant);
        g.apply_value("1|x|y|scene,9,1");
        assert_eq!(g, Docks::new(ViewLayout::Radiant));
        // A value saved before the Asset Browser: it keeps its default place.
        let mut old = Docks::new(ViewLayout::Radiant);
        old.apply_value("1|0.4,0.6|scene,view3d,views2d,properties|scene,0,1;view3d,1,1;views2d,2,1;properties,3,1");
        assert_eq!(old.col_frac, 0.4);
        assert_eq!(old.get(DockId::Assets).unwrap().area, Area::Bottom);
        assert!(old.is_showing(DockId::Assets));
        assert_eq!(g, Docks::new(ViewLayout::Radiant));
    }
}
