//! "Play with": a map of one's own that is always played in a game of the
//! `packages` folder. Play then begins a match in it at once, on the map as
//! it is in the editor, and Stop gives the editor back as it was.
//!
//! A package says itself that it can do this, in its data file [`FILE`]: which
//! of its maps is the kit (`guest_map.rs`), what can be chosen, and which maps
//! it knows by how their names begin. So a map called `DM_Tower` needs nothing
//! set. What is set by hand is [`KEY`] on the map's primary Player Start.
//! Nothing here is about one package.
//!
//! ```text
//! kit     kit
//! rules   match.txt
//! always  menu no
//! choice  mode Match: free Deathmatch, flags Capture the Flag
//! number  bots Bots: 0 to 8, 7
//! named   CTF_: mode flags
//! place   {"label": "Orange spawn", "type": "PlayerStart", "properties": {"team": "red"}}
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use fio_app::console::ToastLevel;
use fio_app::game_code::Home;
use fio_editor::ready::Ready;
use fio_editor::Editor;
use fio_format::game_data::GameData;
use fio_format::package_session::PackageSession;
use fio_game::Files;
use fio_json::Value;
use fio_nav::Navigation;

use crate::guest_map::Guest;
use crate::loading::{Source, Then};
use crate::net_same::Go;
use crate::App;

/// The data file a package offers this with.
pub(crate) const FILE: &str = "own_maps.txt";
/// The property: absent or empty, [`NOTHING`], or the package's title and what
/// is chosen, `Multiplayer; mode free; bots 7`.
pub(crate) const KEY: &str = "play_with";
pub(crate) const NOTHING: &str = "nothing";
/// The most a package can offer: it is a stranger's file.
const MOST_CHOICES: usize = 8;
const MOST_OPTIONS: usize = 40;
const MOST_NAMES: usize = 200;
/// The folders are looked at again no sooner than this.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

type Pair = (String, String);

/// What can be chosen of one thing.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum How {
    /// One of these: the word in the rules, and what it is called.
    One(Vec<Pair>),
    Number(i64, i64),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choice {
    /// What begins its line in the rules.
    pub word: String,
    pub label: String,
    pub how: How,
    usual: String,
}

impl Choice {
    /// `value` as the rules have it, if it can be chosen.
    fn fits(&self, value: &str) -> Option<String> {
        match &self.how {
            How::One(all) => all
                .iter()
                .find(|(w, _)| w.eq_ignore_ascii_case(value))
                .map(|(w, _)| w.clone()),
            How::Number(least, most) => value
                .parse::<i64>()
                .ok()
                .filter(|n| (least..=most).contains(&n))
                .map(|n| n.to_string()),
        }
    }

    /// `Deathmatch`, `7 bots`.
    fn said(&self, value: &str) -> String {
        match &self.how {
            How::One(all) => all
                .iter()
                .find(|(w, _)| w == value)
                .map_or(value, |(_, t)| t)
                .to_string(),
            How::Number(..) => {
                let what = self.label.to_lowercase();
                let one = what.strip_suffix('s').filter(|_| value == "1");
                format!("{value} {}", one.unwrap_or(&what))
            }
        }
    }
}

/// What a package offers.
#[derive(Clone, Debug)]
pub(crate) struct Offer {
    pub package: Arc<PackageSession>,
    /// The package's member that is the kit.
    kit: String,
    /// The data file the rules are in.
    rules: String,
    /// Lines for it, whatever is chosen.
    always: Vec<String>,
    pub choices: Vec<Choice>,
    /// How a map's name begins, and what is usual there.
    named: Vec<(String, Vec<Pair>)>,
    /// Its own part of the 2D views' menu: what a map needs for it.
    pub places: Vec<Ready>,
}

/// A word that is a line's in a data file.
fn word(text: &str) -> Option<String> {
    let fits = |c: char| c.is_alphanumeric() || "_-.".contains(c);
    (!text.is_empty() && text.len() <= 64 && text.chars().all(fits)).then(|| text.to_string())
}

/// Words for a person: one line, not a long one.
fn shown(text: &str) -> Option<String> {
    let text = text.trim();
    let fits = !text.is_empty()
        && text.chars().count() <= 60
        && !text.chars().any(|c| c.is_control() || c == ';');
    fits.then(|| text.to_string())
}

impl Offer {
    /// What `text` says; and a line about each that says nothing. No kit: it
    /// offers nothing.
    fn read(package: Arc<PackageSession>, text: &str) -> (Option<Offer>, Vec<String>) {
        let (mut kit, mut wrong) = (None, Vec::new());
        let mut places = Vec::new();
        let (mut rules, mut always, mut choices, mut named) =
            (String::new(), Vec::new(), Vec::<Choice>::new(), Vec::new());
        let lines = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'));
        for line in lines {
            let (what, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let rest = rest.trim();
            let choice = |rest: &str| {
                let (head, options) = rest.split_once(':')?;
                let (name, label) = head.trim().split_once(char::is_whitespace)?;
                Some((word(name)?, shown(label)?, options.trim().to_string()))
            };
            let read = (|| {
                match what {
                    "kit" => {
                        let member = format!("maps/{}.json", word(rest)?);
                        kit = Some(package.member(&member)?);
                    }
                    "rules" => rules = word(rest)?,
                    "always" => always.push(pair(rest).map(|(a, b)| format!("{a} {b}"))?),
                    "choice" if choices.len() < MOST_CHOICES => {
                        let (word_, label, options) = choice(rest)?;
                        let one = |o: &str| {
                            let (w, title) = o.trim().split_once(char::is_whitespace)?;
                            Some((word(w)?, shown(title)?))
                        };
                        let all: Vec<Pair> = options
                            .split(',')
                            .take(MOST_OPTIONS)
                            .map(one)
                            .collect::<Option<_>>()?;
                        choices.push(Choice {
                            word: word_,
                            label,
                            usual: all.first()?.0.clone(),
                            how: How::One(all),
                        });
                    }
                    "number" if choices.len() < MOST_CHOICES => {
                        let (word, label, options) = choice(rest)?;
                        let (range, usual) = options.split_once(',')?;
                        let (least, most) = range.split_once(" to ")?;
                        let (least, most): (i64, i64) =
                            (least.trim().parse().ok()?, most.trim().parse().ok()?);
                        let mut c = Choice {
                            word,
                            label,
                            how: How::Number(least, most),
                            usual: String::new(),
                        };
                        c.usual = c.fits(usual.trim())?;
                        choices.push(c);
                    }
                    "named" if named.len() < MOST_NAMES => {
                        let (start, usual) = rest.split_once(':').unwrap_or((rest, ""));
                        let usual = usual.split(',').map(str::trim).filter(|u| !u.is_empty());
                        named.push((word(start.trim())?, usual.map(pair).collect::<Option<_>>()?));
                    }
                    "place" if places.len() < MOST_OPTIONS => places.push(Ready::read(rest)?),
                    _ => return None,
                }
                Some(())
            })();
            if read.is_none() {
                wrong.push(format!(
                    "{FILE}: '{}' says nothing",
                    line.chars().take(80).collect::<String>()
                ));
            }
        }
        (
            kit.map(|kit| Offer {
                package,
                kit,
                rules,
                always,
                choices,
                named,
                places,
            }),
            wrong,
        )
    }

    /// What it is called in the setting.
    pub fn title(&self) -> String {
        title_of(&self.package)
    }

    /// What is usual for a map whose name begins as this one knows: the
    /// longest beginning.
    fn knows(&self, map: &str) -> Option<&[Pair]> {
        let begins = |start: &str| {
            map.get(..start.len())
                .is_some_and(|m| m.eq_ignore_ascii_case(start))
        };
        let known = self.named.iter().filter(|(start, _)| begins(start));
        known
            .max_by_key(|(start, _)| start.len())
            .map(|(_, usual)| &usual[..])
    }

    /// A match on `map`: `chosen` goes before what is usual.
    fn on(self: &Arc<Offer>, map: &str, chosen: &[Pair]) -> Match {
        let usual = self.knows(map).unwrap_or_default();
        let value = |c: &Choice| {
            let said = |of: &[Pair]| {
                of.iter()
                    .find(|(w, _)| *w == c.word)
                    .and_then(|(_, v)| c.fits(v))
            };
            said(chosen)
                .or_else(|| said(usual))
                .unwrap_or_else(|| c.usual.clone())
        };
        Match {
            values: self.choices.iter().map(value).collect(),
            offer: self.clone(),
        }
    }
}

/// What a package is called: one without a title, as its file is.
pub(crate) fn title_of(p: &PackageSession) -> String {
    match p.title.trim() {
        "" | "Untitled" => call(&p.path.file_stem().unwrap_or_default().to_string_lossy()),
        title => call(title),
    }
}

fn pair(text: &str) -> Option<Pair> {
    let (a, b) = text.trim().split_once(char::is_whitespace)?;
    Some((word(a)?, word(b.trim())?))
}

/// A title as the setting has it: a `;` ends it there.
fn call(title: &str) -> String {
    title.replace(';', ",").trim().to_string()
}

/// A package, and what is chosen of each thing it lets one choose.
#[derive(Clone, Debug)]
pub(crate) struct Match {
    pub offer: Arc<Offer>,
    pub values: Vec<String>,
}

impl Match {
    /// `Multiplayer, Deathmatch, 7 bots`.
    pub fn said(&self) -> String {
        let of = self
            .offer
            .choices
            .iter()
            .zip(&self.values)
            .map(|(c, v)| c.said(v));
        std::iter::once(self.offer.title())
            .chain(of)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// As [`KEY`] has it.
    pub fn setting(&self) -> String {
        let of = self
            .offer
            .choices
            .iter()
            .zip(&self.values)
            .map(|(c, v)| format!("{} {v}", c.word));
        std::iter::once(self.offer.title())
            .chain(of)
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// The lines that go after the package's own rules.
    fn lines(&self) -> String {
        let chosen = self
            .offer
            .choices
            .iter()
            .zip(&self.values)
            .map(|(c, v)| format!("{} {v}", c.word));
        self.offer
            .always
            .iter()
            .cloned()
            .chain(chosen)
            .map(|l| l + "\n")
            .collect()
    }
}

/// What a map is played with.
#[derive(Clone, Debug)]
pub(crate) enum With {
    /// Said by hand.
    Nothing,
    /// By its name; None: no package knows it.
    Automatic(Option<Match>),
    Game(Match),
    /// A package that is not here.
    Missing(String),
}

impl With {
    pub fn game(self) -> Option<Match> {
        match self {
            With::Automatic(m) => m,
            With::Game(m) => Some(m),
            _ => None,
        }
    }
}

/// What `setting` comes to for the map called `map` (without `.json`).
pub(crate) fn resolve(setting: &str, map: &str, offers: &[Arc<Offer>]) -> With {
    let mut parts = setting.split(';').map(str::trim);
    let title = parts.next().unwrap_or_default();
    if title.is_empty() {
        let known = offers.iter().find(|o| o.knows(map).is_some());
        return With::Automatic(known.map(|o| o.on(map, &[])));
    }
    if title.eq_ignore_ascii_case(NOTHING) {
        return With::Nothing;
    }
    let chosen: Vec<Pair> = parts.filter_map(pair).collect();
    match offers
        .iter()
        .find(|o| o.title().eq_ignore_ascii_case(title))
    {
        Some(o) => With::Game(o.on(map, &chosen)),
        None => With::Missing(title.chars().take(60).collect()),
    }
}

/// What the setting's rows are drawn from.
#[derive(Clone, Debug, Default)]
pub(crate) struct Page {
    pub offers: Vec<Arc<Offer>>,
    pub map: String,
    /// Its name counts ([`App::goes_by_name`]).
    pub auto: bool,
}

impl Page {
    fn with(&self, said: &str) -> With {
        match resolve(said, &self.map, &self.offers) {
            With::Automatic(_) if !self.auto => With::Automatic(None),
            with => with,
        }
    }
}

/// A package's file, as it was looked at.
type Stamp = (u64, Option<SystemTime>);

/// The editor's map while a match is played on it, and how the editor was.
pub(crate) struct Parked {
    ed: Editor,
    /// Which document that is (`net_same.rs`).
    doc: u64,
    /// Its file's name, and where that is (its name again, if it has none).
    file: String,
    map: PathBuf,
    /// The game it is played in, if this machine's editor began it.
    the_match: Option<Match>,
    /// Navigation its file has not: none of it, or this.
    nav: Option<Option<Arc<Navigation>>>,
    nav_filed: Option<Arc<Navigation>>,
    cam: crate::gfx::Camera,
    fly_speed: f32,
    views: [fio_app::view2d::View2D; 3],
    framed: [bool; 3],
    camera_mode: fio_sim::play_camera::CameraMode,
    generated: Option<u64>,
    made_by: Option<Home>,
    stores: fio_sim::index::KeptStores,
    sections: crate::prefab_ui::Sections,
    gui_editor: crate::gui_editor_ui::GuiEditors,
    items: Option<crate::items_ui::ItemsWin>,
    windows: crate::windows_ui::Windows,
}

#[derive(Default)]
pub(crate) struct OwnMatch {
    offers: Vec<Arc<Offer>>,
    looked: Option<Instant>,
    /// Each package looked at, whether it offers anything or not.
    seen: Vec<(PathBuf, Stamp, Option<Arc<Offer>>)>,
    pub parked: Option<Box<Parked>>,
    /// The match that is being read.
    coming: Option<Match>,
    /// Play stops only to go on in another of the game's worlds.
    stays: bool,
    /// What the last match was played with: its code stays compiled.
    pub code: Option<Home>,
    /// What Play would begin now, for the Play button and the Debug menu.
    pub shown: Option<Match>,
}

impl OwnMatch {
    /// The editor's map while a match is played on it, and which document it
    /// is.
    pub fn editor(&self) -> Option<(&Editor, u64)> {
        self.parked.as_ref().map(|p| (&p.ed, p.doc))
    }

    /// Where its file is.
    pub fn map(&self) -> Option<PathBuf> {
        self.parked.as_ref()?.ed.path.clone()
    }

    /// The data file its match's rules are in.
    pub fn rules(&self) -> Option<String> {
        let m = self.parked.as_ref()?.the_match.as_ref()?;
        Some(m.offer.rules.clone())
    }
}

/// Where packages are: Fio's folder, and the person's. (A test looks at
/// nobody's.)
fn folders(root: &Path) -> Vec<PathBuf> {
    let mut all = vec![root.join("packages")];
    if !cfg!(test) {
        all.push(fio_app::user_paths::user_data_dir().join("packages"));
    }
    all
}

/// The files of the packages there are.
pub(crate) fn packages(root: &Path) -> Vec<PathBuf> {
    let is = |p: &PathBuf| {
        p.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("fiopak"))
    };
    let mut files = Vec::new();
    for folder in folders(root) {
        let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut all: Vec<PathBuf> = all.map(|e| e.path()).filter(is).collect();
        all.sort();
        files.extend(all);
    }
    files
}

/// What the package at `path` offers, if anything.
fn offer_of(path: &Path) -> (Option<Offer>, Vec<String>) {
    let Ok(package) = PackageSession::open(path) else {
        return Default::default();
    };
    // (Only a game with code of its own has data.)
    let data = package
        .code
        .as_ref()
        .and_then(|_| GameData::of_package(path).ok());
    let Some(text) = data.and_then(|d| d.read(FILE)) else {
        return Default::default();
    };
    Offer::read(Arc::new(package), &String::from_utf8_lossy(&text))
}

impl App {
    /// The packages that can play maps of one's own. `now`: the folders are
    /// looked at again, however short ago that was.
    fn offers(&mut self, now: bool) {
        let m = &mut self.own_match;
        if now || m.looked.is_none_or(|at| at.elapsed() >= LOOK_AGAIN) {
            let mut before = std::mem::take(&mut m.seen);
            for path in packages(&self.root) {
                let Ok(is) = std::fs::metadata(&path) else {
                    continue;
                };
                let stamp = (is.len(), is.modified().ok());
                let known = before
                    .iter()
                    .position(|(p, s, _)| *p == path && *s == stamp);
                m.seen.push(match known {
                    Some(i) => before.swap_remove(i),
                    None => {
                        let (offer, wrong) = offer_of(&path);
                        for line in wrong {
                            self.ui
                                .console
                                .log("Warning", format!("{}: {line}", path.display()));
                        }
                        (path, stamp, offer.map(Arc::new))
                    }
                });
            }
            m.offers.clear();
            for o in m.seen.iter().filter_map(|s| s.2.as_ref()) {
                if !m
                    .offers
                    .iter()
                    .any(|had| had.title().eq_ignore_ascii_case(&o.title()))
                {
                    m.offers.push(o.clone());
                }
            }
            m.looked = Some(Instant::now());
        }
    }

    /// For the Player Start's page.
    pub(crate) fn play_with_page(&self) -> Page {
        Page {
            offers: self.own_match.offers.clone(),
            map: self.open_map_name(),
            auto: self.goes_by_name(),
        }
    }

    /// The open map's name, as packages know maps by it.
    pub(crate) fn open_map_name(&self) -> String {
        self.ed
            .path
            .as_deref()
            .and_then(Path::file_stem)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Whether the open map's name says what it is played with. One of a
    /// package, or of a project with code of its own, is that game's already.
    pub(crate) fn goes_by_name(&self) -> bool {
        let of_a_game = || self.game_home().is_some_and(|h| h.size().is_some());
        self.package.is_none() && self.ed.path.is_some() && !of_a_game()
    }

    /// What the open map is played with. (A package's own maps: with that.)
    pub(crate) fn played_with(&mut self, now: bool) -> With {
        let none = With::Automatic(None);
        if self.package.is_some() {
            return none;
        }
        let Some(start) = fio_sim::session::pick_start(&self.ed.world) else {
            return none;
        };
        let said = self.ed.world.things.props[start.row]
            .get(KEY)
            .and_then(Value::as_str);
        let said = said.unwrap_or_default().to_string();
        self.offers(now);
        if said.trim().is_empty() && !self.goes_by_name() {
            return none;
        }
        resolve(&said, &self.open_map_name(), &self.own_match.offers)
    }

    /// Once a frame: what the Play button says.
    pub(crate) fn see_own_match(&mut self) {
        // (In Play, or with the World away, it stays as it was.)
        if !self.owner.away() && !self.playing() {
            self.own_match.shown = self.played_with(false).game();
        }
    }

    /// The Play button, F5 and Debug > PLAY on an open map: with what it is
    /// played with, or by itself.
    pub(crate) fn play_own(&mut self) {
        if self.net_lets(Go::Own).is_none() {
            return;
        }
        match self.played_with(true) {
            With::Game(m) | With::Automatic(Some(m)) => self.begin_own_match(m),
            With::Missing(title) => {
                self.play_alone();
                let text = format!(
                    "'{title}' is not in the packages folder: this map is played by itself"
                );
                self.say(ToastLevel::Warning, text);
            }
            _ => self.play_alone(),
        }
    }

    /// Play the open map by itself.
    pub(crate) fn play_alone(&mut self) {
        if !self.playing() && self.net_lets(Go::Alone).is_some() && !self.wait_for_code() {
            self.toggle_play();
        }
    }

    pub(crate) fn begin_own_match(&mut self, m: Match) {
        self.sim_home();
        if self.playing() || self.loading.is_some() {
            return;
        }
        if self.ed.in_operation() || self.ed.dragging().is_some() {
            self.ui.status = "Finish the current edit before Play".into();
            return;
        }
        self.ed.end_bend(true);
        let home = Home::Package(m.offer.package.clone());
        self.keep_work_from(&home);
        self.write_view_filters();
        let name = self.ed.path.as_deref().and_then(Path::file_name);
        let file = name.map_or("untitled.json".into(), |n| n.to_string_lossy().into_owned());
        let map = self.ed.path.clone().unwrap_or_else(|| file.clone().into());
        let guest = Guest::of_editor(file, map, m.offer.kit.clone());
        let source = Source::Guest(m.offer.package.clone(), guest);
        self.own_match.coming = Some(m);
        self.load(source, Then::Match);
    }

    /// `ed` is played in place of the editor's map, which goes aside until
    /// Play stops. `file`: its name, and `map`: where it is.
    pub(crate) fn park(
        &mut self,
        ed: Editor,
        file: String,
        map: Option<PathBuf>,
        the_match: Option<Match>,
    ) {
        self.sim_home();
        self.editor_stream.stop(&mut self.ed.world);
        self.ui.sections.stop(&mut self.ed.world);
        let other = self.ed.path.is_none() || self.nav_unsaved();
        let nav = other.then(|| self.ed.navigation.clone());
        let ui = &mut self.ui;
        let parked = Parked {
            ed: std::mem::replace(&mut self.ed, ed),
            doc: self.net.same.doc,
            map: map.unwrap_or_else(|| file.clone().into()),
            file,
            the_match,
            nav,
            nav_filed: ui.nav.filed.clone(),
            cam: self.cam,
            fly_speed: self.fly_speed,
            views: ui.views,
            framed: ui.framed,
            camera_mode: ui.camera_mode,
            generated: ui.generated,
            made_by: self.game_code.made_by.clone(),
            stores: std::mem::take(&mut self.stores),
            sections: std::mem::take(&mut ui.sections3),
            gui_editor: std::mem::take(&mut ui.gui_editor),
            items: ui.items.take(),
            windows: std::mem::take(&mut ui.windows),
        };
        self.own_match.parked = Some(Box::new(parked));
    }

    /// The map with the kit in it is read: the editor's goes aside, and the
    /// match begins.
    pub(crate) fn own_match_read(&mut self, ed: Editor, source: &Source) -> bool {
        let (Some(the_match), Source::Guest(package, g)) = (self.own_match.coming.take(), source)
        else {
            return false;
        };
        self.park(ed, g.name().into(), Some(g.map.clone()), Some(the_match));
        self.own_match.code = Some(Home::Package(package.clone()));
        self.settle_package(source);
        self.after_load();
        self.let_go_of_code();
        self.toggle_play();
        if !self.playing() {
            // (Why is in the status line.)
            self.own_match_over();
            return false;
        }
        true
    }

    /// Whether going to `source` is still the match's own game.
    pub(crate) fn match_goes_on(&self, source: Option<&Source>) -> bool {
        let (Some(open), Some(Source::Package(p, _) | Source::Guest(p, _))) =
            (&self.package, source)
        else {
            return false;
        };
        self.own_match.parked.is_some() && Arc::ptr_eq(open, p)
    }

    /// Stop Play, to go on in `source` when that is the match's own game.
    pub(crate) fn stop_to_go_to(&mut self, source: Option<&Source>) {
        self.own_match.stays = self.match_goes_on(source);
        self.toggle_play();
        self.own_match.stays = false;
    }

    /// Stop Play, and what is aside stays there if `stays`.
    pub(crate) fn stop_and_keep(&mut self, stays: bool) {
        self.own_match.stays = stays && self.own_match.parked.is_some();
        self.toggle_play();
        self.own_match.stays = false;
    }

    /// Play has stopped: the editor is as it was before the match.
    pub(crate) fn own_match_over(&mut self) {
        if self.own_match.stays {
            return;
        }
        let Some(p) = self.own_match.parked.take() else {
            return;
        };
        (self.saves.world, self.saves.guest) = (None, None);
        self.set_package(None);
        self.ed = p.ed;
        self.after_load();
        self.net.same.doc = p.doc;
        if let Some(nav) = p.nav {
            self.ed.navigation = nav;
            self.ui.nav.filed = p.nav_filed;
        }
        (self.cam, self.fly_speed) = (p.cam, p.fly_speed);
        self.game_code.made_by = p.made_by;
        self.stores = p.stores;
        let ui = &mut self.ui;
        (ui.views, ui.framed) = (p.views, p.framed);
        ui.camera_mode = p.camera_mode;
        ui.generated = p.generated;
        ui.sections3 = p.sections;
        ui.gui_editor = p.gui_editor;
        ui.items = p.items;
        ui.windows = p.windows;
        self.let_go_of_code();
    }

    /// The editor's map, while a match is played that began on it.
    pub(crate) fn own_match_map(&self, file: &str) -> Option<Guest> {
        let p = self
            .own_match
            .parked
            .as_ref()
            .filter(|p| p.file.eq_ignore_ascii_case(file))?;
        let kit = p.the_match.as_ref()?.offer.kit.clone();
        Some(Guest::of_editor(p.file.clone(), p.map.clone(), kit))
    }

    /// That map as it is in the editor, to be read as a file is.
    pub(crate) fn editors_level(&self) -> Value {
        self.own_match
            .parked
            .as_ref()
            .map_or(&self.ed, |p| &p.ed)
            .level_data()
    }

    /// Its navigation, where the file has other: the map open now is it.
    pub(crate) fn editors_navigation(&self) -> Option<Option<Arc<Navigation>>> {
        self.saves.guest.as_ref().filter(|g| g.of_the_editor())?;
        self.own_match.parked.as_ref()?.nav.clone()
    }

    /// The match's rules, after the package's own; and its map in the list of
    /// those there are.
    pub(crate) fn say_own_match(&self, data: &mut GameData) {
        let parked = self.own_match.parked.as_ref();
        let Some(m) = parked.and_then(|p| p.the_match.as_ref()) else {
            return;
        };
        let rules = &m.offer.rules;
        let had = data
            .read(rules)
            .map(|t| String::from_utf8_lossy(&t).into_owned());
        data.say(rules, || {
            format!("{}\n{}", had.unwrap_or_default(), m.lines())
        });
    }
}

/// The setting's rows: what the map is played with, and what of it can be
/// chosen. `Some`: the setting as it is to be.
pub(crate) fn rows(ui: &mut egui::Ui, enabled: bool, said: &str, page: &Page) -> Option<String> {
    use crate::forms_ui::{combo_tip, label_cell};
    const TIP: &str = "The game this map is made for. Play then begins a match here at once, on the map as it is in the \
                       editor, and Stop brings you back to it.\n\
                       Automatic goes by the map's name, as each game in the packages folder knows it.\n\
                       Example: with Multiplayer, a map called DM_Tower is a Deathmatch and CTF_Tower is Capture the Flag.\n\
                       To play it by yourself: Play without ..., beside Play.";
    let with = page.with(said);
    let known = match page.with("") {
        With::Automatic(Some(m)) => m.said(),
        _ => "just this map".into(),
    };
    let mut shown = vec![
        format!("Automatic: {known}"),
        "Nothing, just this map".to_string(),
    ];
    shown.extend(page.offers.iter().map(|o| o.title()));
    let mut at = match &with {
        With::Automatic(_) => 0,
        With::Nothing => 1,
        With::Game(m) => {
            2 + page
                .offers
                .iter()
                .position(|o| Arc::ptr_eq(o, &m.offer))
                .unwrap_or(0)
        }
        With::Missing(title) => {
            shown.push(format!("{title} (not in the packages folder)"));
            shown.len() - 1
        }
    };
    let mut out = None;
    let labels: Vec<&str> = shown.iter().map(String::as_str).collect();
    label_cell(ui, "Play with", enabled);
    let was = at;
    let width = (ui.available_width() - 4.0).clamp(200.0, 380.0);
    if combo_tip(ui, KEY, width, &mut at, &labels, enabled, TIP) && at != was {
        out = match at {
            0 => Some(String::new()),
            1 => Some(NOTHING.into()),
            n => page
                .offers
                .get(n - 2)
                .map(|o| o.on(&page.map, &[]).setting()),
        };
    }
    let Some(m) = with.game() else { return out };
    for (i, c) in m.offer.choices.iter().enumerate() {
        ui.end_row();
        label_cell(ui, &c.label, enabled);
        let (titles, words): (Vec<String>, Vec<String>) = match &c.how {
            How::One(all) => all.iter().map(|(w, t)| (t.clone(), w.clone())).unzip(),
            How::Number(least, most) => (*least..=*most)
                .take(100)
                .map(|n| (n.to_string(), n.to_string()))
                .unzip(),
        };
        let labels: Vec<&str> = titles.iter().map(String::as_str).collect();
        let was = words.iter().position(|w| *w == m.values[i]).unwrap_or(0);
        let mut at = was;
        let width = if matches!(c.how, How::One(_)) {
            200.0
        } else {
            90.0
        };
        if combo_tip(ui, (KEY, i), width, &mut at, &labels, enabled, "") && at != was {
            let mut to = m.clone();
            to.values[i] = words[at].clone();
            out = Some(to.setting());
        }
    }
    out
}
