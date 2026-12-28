//! The menu bar as the system's own: macOS puts it along the top of the
//! screen. The app says what its menus hold ([`Node`], from the one table in
//! `menus.rs`) after each frame; what changed is changed in the system's
//! menus, and what is chosen there comes back by its number ([`chosen`]).
//!
//! The menus show each item's keys but do not act on them: the window does,
//! as on the other systems, so a letter typed into a field stays a letter
//! and Cmd+C in one copies its text. (The application menu's own, such as
//! Cmd+Q, are the system's.)

/// One line of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Sep,
    Sub(String, Vec<Node>),
    /// `tag`: the number [`chosen`] gives back.
    Item { label: String, key: &'static str, tip: String, enabled: bool, check: Option<bool>, tag: usize },
}

impl Node {
    /// Whether `other` is the same line, whatever its tick or shade.
    fn same_line(&self, other: &Node) -> bool {
        match (self, other) {
            (Node::Sep, Node::Sep) => true,
            (Node::Sub(a, x), Node::Sub(b, y)) => a == b && same_lines(x, y),
            (Node::Item { key: k, tip: t, check: c, tag: g, .. }, Node::Item { key, tip, check, tag, .. }) => k == key && t == tip && c.is_some() == check.is_some() && g == tag,
            _ => false,
        }
    }
}

/// Whether two menus differ at most in names, ticks and shades, which an
/// open menu can take on.
pub fn same_lines(a: &[Node], b: &[Node]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same_line(b))
}

/// No line at either end of a menu, nor two together.
pub fn tidy(items: Vec<Node>) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::with_capacity(items.len());
    for n in items {
        if n != Node::Sep || out.last().is_some_and(|l| *l != Node::Sep) {
            out.push(n);
        }
    }
    if out.last() == Some(&Node::Sep) {
        out.pop();
    }
    out
}

/// A key as Python's Qt writes it ("Ctrl+Shift+S"), for the system: its
/// character, and whether Shift, Alt and Ctrl (a Mac's Command) go with it.
pub fn key_equivalent(seq: &str) -> Option<(char, [bool; 3])> {
    let mut held = [false; 3];
    let mut rest = seq;
    'mods: loop {
        for (k, m) in ["Shift+", "Alt+", "Ctrl+"].into_iter().enumerate() {
            if let Some(r) = rest.strip_prefix(m).filter(|r| !r.is_empty()) {
                (held[k], rest) = (true, r);
                continue 'mods;
            }
        }
        break;
    }
    let mut chars = rest.chars();
    let c = match (chars.next()?, chars.next()) {
        (c, None) => c.to_ascii_lowercase(),
        // NSF1FunctionKey and on.
        ('F', Some(_)) => char::from_u32(0xF703 + rest[1..].parse::<u32>().ok().filter(|n| (1..=20).contains(n))?)?,
        _ if rest == "Delete" || rest == "Del" => '\u{8}',
        _ => return None,
    };
    Some((c, held))
}

/// What the application menu's own items do (the others are the system's).
#[derive(Clone, Copy, Debug)]
pub struct AppTags {
    pub about: usize,
    pub settings: usize,
    pub quit: usize,
}

#[cfg(target_os = "macos")]
pub use mac::{chosen, install, sync};

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol, Sel};
    use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSImage, NSMenu, NSMenuItem, NSWindow};
    use objc2_foundation::NSString;
    use std::cell::RefCell;

    struct State {
        chosen: RefCell<Vec<usize>>,
        wake: Box<dyn Fn()>,
    }

    define_class!(
        // SAFETY: NSObject asks nothing of a subclass, and there is no Drop.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "FioMenuTarget"]
        #[ivars = State]
        struct Target;

        unsafe impl NSObjectProtocol for Target {}

        impl Target {
            #[unsafe(method(fioChosen:))]
            fn fio_chosen(&self, item: &NSMenuItem) {
                self.ivars().chosen.borrow_mut().push(item.tag() as usize);
                (self.ivars().wake)();
            }
        }
    );

    define_class!(
        // SAFETY: NSMenu is made to be subclassed, `performKeyEquivalent:`
        // to be overridden, and there is no Drop.
        /// The bar. The system asks it about every key before the window
        /// sees it; only the menus in here may answer. The rest show their
        /// keys, and the window's own handler has them.
        #[unsafe(super(NSMenu))]
        #[thread_kind = MainThreadOnly]
        #[name = "FioMenuBar"]
        #[ivars = RefCell<Vec<Retained<NSMenu>>>]
        struct MenuBar;

        impl MenuBar {
            #[unsafe(method(performKeyEquivalent:))]
            fn perform_key(&self, event: &NSEvent) -> bool {
                let menus = self.ivars().borrow().clone();
                menus.iter().any(|m| m.performKeyEquivalent(event))
            }
        }
    );

    impl MenuBar {
        fn new(mtm: MainThreadMarker) -> Retained<MenuBar> {
            let this = Self::alloc(mtm).set_ivars(RefCell::default());
            // SAFETY: NSMenu's designated init.
            unsafe { msg_send![super(this), initWithTitle: &*text("")] }
        }
    }

    impl Target {
        fn new(mtm: MainThreadMarker, wake: Box<dyn Fn()>) -> Retained<Target> {
            let this = Self::alloc(mtm).set_ivars(State { chosen: RefCell::default(), wake });
            // SAFETY: NSObject's init.
            unsafe { msg_send![super(this), init] }
        }
    }

    struct Bar {
        target: Retained<Target>,
        menus: Vec<(Vec<Node>, Vec<Held>, Retained<NSMenu>)>,
    }

    /// A line of a menu that is Fio's own, by itself and not by its place: the
    /// system puts lines of its own into a menu (into View: Show Tab Bar,
    /// Enter Full Screen).
    struct Held {
        item: Retained<NSMenuItem>,
        within: Vec<Held>,
    }

    thread_local! {
        static BAR: RefCell<Option<Bar>> = const { RefCell::new(None) };
    }

    fn text(s: &str) -> Retained<NSString> {
        NSString::from_str(s)
    }

    fn new_menu(mtm: MainThreadMarker, title: &str) -> Retained<NSMenu> {
        let m = NSMenu::initWithTitle(NSMenu::alloc(mtm), &text(title));
        // What can be chosen is the app's to say.
        m.setAutoenablesItems(false);
        m
    }

    fn new_item(mtm: MainThreadMarker, label: &str, action: Option<Sel>, key: &str) -> Retained<NSMenuItem> {
        let (c, held) = key_equivalent(key).map_or((String::new(), [false; 3]), |(c, h)| (c.to_string(), h));
        // SAFETY: every action given here takes the sender alone.
        let it = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &text(label), action, &text(&c)) };
        let mut flags = NSEventModifierFlags::empty();
        for (on, f) in held.into_iter().zip([NSEventModifierFlags::Shift, NSEventModifierFlags::Option, NSEventModifierFlags::Command]) {
            if on {
                flags |= f;
            }
        }
        it.setKeyEquivalentModifierMask(flags);
        it
    }

    fn hang(menu: &NSMenu, sub: &NSMenu) -> Retained<NSMenuItem> {
        let mtm = MainThreadMarker::from(menu);
        let it = new_item(mtm, &sub.title().to_string(), None, "");
        it.setSubmenu(Some(sub));
        menu.addItem(&it);
        it
    }

    /// An item of the app's own: `tag` comes back by [`chosen`].
    fn ours(target: &Target, label: &str, key: &str, tag: usize) -> Retained<NSMenuItem> {
        let it = new_item(MainThreadMarker::from(target), label, Some(sel!(fioChosen:)), key);
        // SAFETY: Target has `fioChosen:`, and `BAR` keeps it.
        unsafe { it.setTarget(Some(target)) };
        it.setTag(tag as isize);
        it
    }

    fn fill(menu: &NSMenu, target: &Target, items: &[Node]) -> Vec<Held> {
        menu.removeAllItems();
        let mtm = MainThreadMarker::from(menu);
        let mut held = Vec::with_capacity(items.len());
        for n in items {
            let mut within = Vec::new();
            let item = match n {
                Node::Sep => {
                    let it = NSMenuItem::separatorItem(mtm);
                    menu.addItem(&it);
                    it
                }
                Node::Sub(title, items) => {
                    let sub = new_menu(mtm, title);
                    within = fill(&sub, target, items);
                    hang(menu, &sub)
                }
                Node::Item { label, key, tip, tag, .. } => {
                    let it = ours(target, label, key, *tag);
                    if !tip.is_empty() {
                        it.setToolTip(Some(&text(tip)));
                    }
                    menu.addItem(&it);
                    it
                }
            };
            held.push(Held { item, within });
        }
        retick(&held, items);
        held
    }

    /// Names, ticks and shades, in place.
    fn retick(held: &[Held], items: &[Node]) {
        for (Held { item: it, within }, n) in held.iter().zip(items) {
            match n {
                Node::Sep => {}
                Node::Sub(_, items) => retick(within, items),
                Node::Item { label, enabled, check, .. } => {
                    if it.title().to_string() != *label {
                        it.setTitle(&text(label));
                    }
                    it.setEnabled(*enabled);
                    it.setState(if *check == Some(true) { NSControlStateValueOn } else { NSControlStateValueOff });
                }
            }
        }
    }

    /// Put the menu bar up, empty but for the application's and Window
    /// menus; `titles` between them. `wake` is called when something is
    /// chosen. False off the main thread.
    pub fn install(titles: &[&str], app_tags: AppTags, wake: Box<dyn Fn()>) -> bool {
        let Some(mtm) = MainThreadMarker::new() else { return false };
        let app = NSApplication::sharedApplication(mtm);
        // Fio's windows are no tabs of one: View has no Show Tab Bar.
        NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
        let target = Target::new(mtm, wake);
        let main = MenuBar::new(mtm);

        let fio = new_menu(mtm, "Fio");
        let sep = || fio.addItem(&NSMenuItem::separatorItem(mtm));
        fio.addItem(&ours(&target, "About Fio", "", app_tags.about));
        sep();
        let settings = ours(&target, "Settings…", "Ctrl+,", app_tags.settings);
        // (The system's own cog wheel; it is dark or light as the menu is.)
        let cog = NSImage::imageWithSystemSymbolName_accessibilityDescription(&text("gearshape"), None);
        settings.setImage(cog.as_deref());
        fio.addItem(&settings);
        sep();
        let services = new_menu(mtm, "Services");
        app.setServicesMenu(Some(&services));
        hang(&fio, &services);
        sep();
        fio.addItem(&new_item(mtm, "Hide Fio", Some(sel!(hide:)), "Ctrl+H"));
        fio.addItem(&new_item(mtm, "Hide Others", Some(sel!(hideOtherApplications:)), "Alt+Ctrl+H"));
        fio.addItem(&new_item(mtm, "Show All", Some(sel!(unhideAllApplications:)), ""));
        sep();
        fio.addItem(&ours(&target, "Quit Fio", "Ctrl+Q", app_tags.quit));
        hang(&main, &fio);
        main.ivars().borrow_mut().push(fio);

        let mut menus = Vec::new();
        for title in titles {
            let m = new_menu(mtm, title);
            if *title == "Help" {
                // The system's Window menu goes just before Help.
                let window = new_menu(mtm, "Window");
                window.addItem(&new_item(mtm, "Minimise", Some(sel!(performMiniaturize:)), "Ctrl+M"));
                window.addItem(&new_item(mtm, "Zoom", Some(sel!(performZoom:)), ""));
                hang(&main, &window);
                app.setWindowsMenu(Some(&window));
                main.ivars().borrow_mut().push(window);
                app.setHelpMenu(Some(&m));
            }
            hang(&main, &m);
            menus.push((Vec::new(), Vec::new(), m));
        }
        app.setMainMenu(Some(&main));
        BAR.set(Some(Bar { target, menus }));
        true
    }

    /// What the menus hold now, in `install`'s order.
    pub fn sync(now: Vec<Vec<Node>>) {
        BAR.with_borrow_mut(|bar| {
            let Some(Bar { target, menus }) = bar else { return };
            for ((was, held, menu), now) in menus.iter_mut().zip(now) {
                if *was == now {
                    continue;
                }
                if same_lines(was, &now) {
                    retick(held, &now);
                } else {
                    *held = fill(menu, target, &now);
                }
                *was = now;
            }
        });
    }

    /// What has been chosen since the last call, by tag.
    pub fn chosen() -> Vec<usize> {
        BAR.with_borrow(|b| b.as_ref().map(|b| b.target.ivars().chosen.take()).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_the_systems() {
        assert_eq!(key_equivalent("Ctrl+Shift+S"), Some(('s', [true, false, true])));
        assert_eq!(key_equivalent("H"), Some(('h', [false; 3])));
        assert_eq!(key_equivalent("Shift+6"), Some(('6', [true, false, false])));
        assert_eq!(key_equivalent("Ctrl+,"), Some((',', [false, false, true])));
        assert_eq!(key_equivalent("F3"), Some(('\u{F706}', [false; 3])));
        assert_eq!(key_equivalent(""), None);
        assert_eq!(key_equivalent("Num++"), None);
    }

    #[test]
    fn ticks_and_names_change_in_place_and_lines_do_not() {
        let item = |label: &str, on, tag| Node::Item { label: label.into(), key: "", tip: String::new(), enabled: true, check: Some(on), tag };
        assert!(same_lines(&[item("PLAY", false, 1)], &[item("STOP", true, 1)]));
        assert!(!same_lines(&[item("a", false, 1)], &[item("a", false, 2)]));
        assert!(!same_lines(&[Node::Sep], &[]));
        assert_eq!(tidy(vec![Node::Sep, item("a", false, 1), Node::Sep, Node::Sep]), [item("a", false, 1)]);
    }
}
