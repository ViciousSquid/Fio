//! macOS: the system's menu bar, driven as the system drives it. On the main
//! thread (`harness = false`), where its menus live; nothing elsewhere.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use fio_app::native_menu::{chosen, install, sync, AppTags, Node};
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem};
    use objc2_foundation::{NSPoint, NSString};
    use std::{cell::Cell, rc::Rc};

    let mtm = MainThreadMarker::new().expect("the main thread");
    let woken = Rc::new(Cell::new(0));
    let w = woken.clone();
    assert!(install(&["Edit", "Help"], AppTags { about: 90, settings: 91, quit: 92 }, Box::new(move || w.set(w.get() + 1))));
    let item = |label: &str, key, enabled, check, tag| Node::Item { label: label.into(), key, tip: "tip".into(), enabled, check, tag };
    let edit = |undo, on| vec![item("Undo", "Ctrl+Z", undo, None, 1), item("Hide", "H", true, None, 2), Node::Sep, Node::Sub("More".into(), vec![item("Links", "Ctrl+L", true, Some(on), 3)])];
    sync(vec![edit(true, false), vec![item("Keys...", "", true, None, 4)]]);

    let main = NSApplication::sharedApplication(mtm).mainMenu().expect("a menu bar");
    let titles: Vec<String> = (0..main.numberOfItems()).map(|i| main.itemAtIndex(i).unwrap().title().to_string()).collect();
    assert_eq!(titles, ["Fio", "Edit", "Window", "Help"]);
    let menu = |i: isize| main.itemAtIndex(i).unwrap().submenu().unwrap();
    let press = |menu: &NSMenu, key: &str, held| {
        let key = NSString::from_str(key);
        let ev = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown,
            NSPoint::new(0.0, 0.0),
            held,
            0.0,
            0,
            None,
            &key,
            &key,
            false,
            0,
        )
        .expect("a key event");
        menu.performKeyEquivalent(&ev)
    };

    let settings = menu(0).itemAtIndex(2).unwrap();
    assert!(settings.tag() == 91 && settings.image().is_some(), "Settings has its cog wheel");

    // The window keeps its keys; the application menu has its own.
    let cmd = NSEventModifierFlags::Command;
    assert!(!press(&main, "z", cmd), "Cmd+Z is the window's");
    assert!(!press(&main, "h", NSEventModifierFlags::empty()), "a letter is the window's");
    assert!(!press(&main, "l", cmd), "in a submenu too");
    assert!(chosen().is_empty());
    assert!(press(&main, "q", cmd), "Cmd+Q is the application's");
    assert_eq!(chosen(), [92]);
    assert_eq!(woken.get(), 1);

    // Chosen with the mouse.
    menu(1).performActionForItemAtIndex(1);
    let more = menu(1).itemAtIndex(3).unwrap().submenu().unwrap();
    more.performActionForItemAtIndex(0);
    assert_eq!(chosen(), [2, 3]);

    // Shades and ticks change in place.
    let undo = menu(1).itemAtIndex(0).unwrap();
    assert!(undo.isEnabled() && more.itemAtIndex(0).unwrap().state() == 0);
    sync(vec![edit(false, true), vec![item("Keys...", "", true, None, 4)]]);
    assert!(!undo.isEnabled() && more.itemAtIndex(0).unwrap().state() == 1);
    // The system may put lines of its own at the top (into View: Show Tab
    // Bar, Show All Tabs): Fio's keep their own names and ticks.
    menu(1).insertItem_atIndex(&NSMenuItem::separatorItem(mtm), 0);
    let theirs = NSMenuItem::new(mtm);
    theirs.setTitle(&NSString::from_str("Show Tab Bar"));
    menu(1).insertItem_atIndex(&theirs, 0);
    sync(vec![edit(true, false), vec![item("Keys...", "", true, None, 4)]]);
    let now: Vec<String> = (0..menu(1).numberOfItems()).map(|i| menu(1).itemAtIndex(i).unwrap().title().to_string()).collect();
    assert_eq!((now[0].as_str(), now[2].as_str(), now[3].as_str(), now[5].as_str()), ("Show Tab Bar", "Undo", "Hide", "More"));
    assert!(undo.isEnabled() && more.itemAtIndex(0).unwrap().state() == 0);
    // Lines that change are laid out again.
    sync(vec![vec![item("Redo", "", true, None, 5)], Vec::new()]);
    assert_eq!((menu(1).numberOfItems(), menu(3).numberOfItems()), (1, 0));
    println!("macos_menu: ok");
}
