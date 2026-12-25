//! The macOS menu bar (Tagcast Lite, View, Controls, Window and Help) and the
//! Dock icon's menu.
//!
//! A shortcut taken by the menu bar reaches the window as the same key press
//! as before, so `App::keyboard` keeps deciding what it does: a focused text
//! field keeps ⌘← and ⌘→ for its caret and ⌘[ and ⌘], and the mini player
//! ignores the page shortcuts. Choosing an item with the pointer, or from the
//! Dock, acts on it directly.

use std::{
    cell::RefCell,
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
};

use eframe::egui::{self, Key};
use muda::{
    CheckMenuItem, ContextMenu, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
    accelerator::{Key as MenuKey, KeyAccelerator, Modifiers as MenuModifiers, NamedKey},
};
use objc2::{
    MainThreadMarker,
    rc::Retained,
    runtime::{AnyObject, Imp, Sel},
    sel,
};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSEventType, NSMenu};

use super::{
    APP_NAME, Action, App, Repeat, Stage,
    appearance::{REPOSITORY, Section},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    About,
    CheckUpdates,
    Settings,
    Back,
    Forward,
    Search,
    Sidebar,
    UpNext,
    NowPlaying,
    MiniPlayer,
    Reload,
    PlayPause,
    Next,
    Previous,
    Shuffle,
    Repeat(Repeat),
    VolumeUp,
    VolumeDown,
    Help,
    Shortcuts,
}

impl Command {
    const ALL: [Self; 22] = [
        Self::About,
        Self::CheckUpdates,
        Self::Settings,
        Self::Back,
        Self::Forward,
        Self::Search,
        Self::Sidebar,
        Self::UpNext,
        Self::NowPlaying,
        Self::MiniPlayer,
        Self::Reload,
        Self::PlayPause,
        Self::Next,
        Self::Previous,
        Self::Shuffle,
        Self::Repeat(Repeat::Off),
        Self::Repeat(Repeat::All),
        Self::Repeat(Repeat::One),
        Self::VolumeUp,
        Self::VolumeDown,
        Self::Help,
        Self::Shortcuts,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::About => "about",
            Self::CheckUpdates => "check-updates",
            Self::Settings => "settings",
            Self::Back => "back",
            Self::Forward => "forward",
            Self::Search => "search",
            Self::Sidebar => "sidebar",
            Self::UpNext => "up-next",
            Self::NowPlaying => "now-playing",
            Self::MiniPlayer => "mini-player",
            Self::Reload => "reload",
            Self::PlayPause => "play-pause",
            Self::Next => "next",
            Self::Previous => "previous",
            Self::Shuffle => "shuffle",
            Self::Repeat(Repeat::Off) => "repeat-off",
            Self::Repeat(Repeat::All) => "repeat-all",
            Self::Repeat(Repeat::One) => "repeat-one",
            Self::VolumeUp => "volume-up",
            Self::VolumeDown => "volume-down",
            Self::Help => "help",
            Self::Shortcuts => "shortcuts",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.id() == id)
    }

    /// The key press that does the same in the window; the menu shows it.
    fn key(self) -> Option<(egui::Modifiers, Key)> {
        let command = egui::Modifiers::COMMAND;
        Some(match self {
            Self::Settings => (command, Key::Comma),
            Self::Back => (command, Key::OpenBracket),
            Self::Forward => (command, Key::CloseBracket),
            Self::Search => (command, Key::K),
            Self::Sidebar => (command | egui::Modifiers::ALT, Key::S),
            Self::UpNext => (command, Key::U),
            Self::NowPlaying => (command, Key::L),
            Self::MiniPlayer => (command | egui::Modifiers::SHIFT, Key::M),
            Self::Reload => (command, Key::R),
            Self::Next => (command, Key::ArrowRight),
            Self::Previous => (command, Key::ArrowLeft),
            Self::VolumeUp => (command, Key::ArrowUp),
            Self::VolumeDown => (command, Key::ArrowDown),
            _ => return None,
        })
    }

    fn accelerator(self) -> Option<KeyAccelerator> {
        let (modifiers, key) = self.key()?;
        let mut mods = MenuModifiers::empty();
        if modifiers.command || modifiers.mac_cmd {
            mods |= MenuModifiers::META;
        }
        if modifiers.shift {
            mods |= MenuModifiers::SHIFT;
        }
        if modifiers.alt {
            mods |= MenuModifiers::ALT;
        }
        let key = match key {
            Key::ArrowRight => MenuKey::Named(NamedKey::ArrowRight),
            Key::ArrowLeft => MenuKey::Named(NamedKey::ArrowLeft),
            Key::ArrowUp => MenuKey::Named(NamedKey::ArrowUp),
            Key::ArrowDown => MenuKey::Named(NamedKey::ArrowDown),
            Key::Comma | Key::OpenBracket | Key::CloseBracket => {
                MenuKey::Character(key.symbol_or_name().to_owned())
            }
            letter => MenuKey::Character(letter.name().to_lowercase()),
        };
        Some(KeyAccelerator::new(mods, key))
    }
}

/// A key press and its release, as the window would have received them.
fn key_presses(modifiers: egui::Modifiers, key: Key) -> [egui::Event; 2] {
    // macOS reports ⌘ as both keys: a text field moves its caret to the
    // start of the line only for the Mac one.
    let modifiers = egui::Modifiers {
        mac_cmd: modifiers.command,
        ..modifiers
    };
    [true, false].map(|pressed| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers,
    })
}

/// Whether the menu item was chosen with its key equivalent, not with the
/// pointer or by moving through the open menu with the arrows and Return.
/// Every shortcut in these menus holds ⌘.
fn chosen_by_key() -> bool {
    MainThreadMarker::new()
        .and_then(|main| NSApplication::sharedApplication(main).currentEvent())
        .is_some_and(|event| {
            event.r#type() == NSEventType::KeyDown
                && event
                    .modifierFlags()
                    .contains(NSEventModifierFlags::Command)
        })
}

/// Comes before the ids of the Dock menu's items. Choosing one is never a key
/// press, whatever event AppKit happens to be handling at the time.
const DOCK: &str = "dock-";

/// The command of a chosen item and whether its key equivalent chose it.
fn chosen(id: &str, by_key: impl FnOnce() -> bool) -> Option<(Command, bool)> {
    match id.strip_prefix(DOCK) {
        Some(id) => Command::from_id(id).map(|command| (command, false)),
        None => Command::from_id(id).map(|command| (command, by_key())),
    }
}

/// A song title as a menu item shows it: shortened, and with any `&` kept,
/// which muda would otherwise take for a Windows access key.
fn item_text(title: &str) -> String {
    const MAX: usize = 60;
    let title = if title.chars().count() > MAX {
        let short: String = title.chars().take(MAX - 1).collect();
        format!("{}…", short.trim_end())
    } else {
        title.to_owned()
    };
    title.replace('&', "&&")
}

thread_local! {
    /// What the Dock shows above its own items when the icon is right-clicked.
    static DOCK_MENU: RefCell<Option<Retained<NSMenu>>> = const { RefCell::new(None) };
}

/// `applicationDockMenu:`, which AppKit asks the application delegate each
/// time the Dock menu opens, also while the window is minimized.
unsafe extern "C-unwind" fn dock_menu(
    _this: *mut AnyObject,
    _cmd: Sel,
    _sender: *mut AnyObject,
) -> *mut NSMenu {
    DOCK_MENU.with_borrow(|menu| {
        menu.as_ref().map_or(std::ptr::null_mut(), |menu| {
            Retained::as_ptr(menu).cast_mut()
        })
    })
}

/// Shows the app again after Hide and makes it the active one.
pub(super) fn unhide_app() {
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main).unhide(None);
    }
}

/// muda makes menu bars and context menus but not the Dock's, and the
/// application delegate that AppKit asks for one is winit's. Gives its class
/// the method. `false` when there is no delegate or it has its own Dock menu.
fn install_dock_menu(menu: &Menu) -> bool {
    let Some(main) = MainThreadMarker::new() else {
        return false;
    };
    let Some(delegate) = NSApplication::sharedApplication(main).delegate() else {
        return false;
    };
    // SAFETY: muda's menu is an NSMenu; retaining it keeps it for the Dock.
    let Some(ns_menu) = (unsafe { Retained::retain(menu.ns_menu().cast::<NSMenu>()) }) else {
        return false;
    };
    let object: &AnyObject = (*delegate).as_ref();
    DOCK_MENU.set(Some(ns_menu));
    // SAFETY: `dock_menu` has the signature that the type encoding describes:
    // it returns an object and takes the receiver, the selector and the sender.
    let added = unsafe {
        objc2::ffi::class_addMethod(
            std::ptr::from_ref(object.class()).cast_mut(),
            sel!(applicationDockMenu:),
            std::mem::transmute::<
                unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> *mut NSMenu,
                Imp,
            >(dock_menu),
            c"@@:@".as_ptr(),
        )
    }
    .as_bool();
    if !added {
        DOCK_MENU.set(None);
    }
    added
}

/// What the menus show, compared each frame so they change only when it does.
#[derive(Clone, PartialEq, Eq)]
pub struct State {
    /// Signed in, also while the first load has failed.
    pub signed_in: bool,
    /// Signed in with a library on screen.
    pub library: bool,
    pub lyrics: bool,
    /// Editing a playlist, which Settings may not cover.
    pub dialog: bool,
    /// Whether Back and Forward would change what the window shows.
    pub back: bool,
    pub forward: bool,
    pub track: bool,
    /// The current song's title, for the Dock menu.
    pub title: Option<String>,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub sidebar_hidden: bool,
    pub up_next: bool,
    pub now_playing: bool,
    pub mini: bool,
}

struct Items {
    about: MenuItem,
    check_updates: MenuItem,
    settings: MenuItem,
    shortcuts: MenuItem,
    back: MenuItem,
    forward: MenuItem,
    search: MenuItem,
    sidebar: MenuItem,
    up_next: CheckMenuItem,
    now_playing: CheckMenuItem,
    mini: CheckMenuItem,
    reload: MenuItem,
    play: MenuItem,
    next: MenuItem,
    previous: MenuItem,
    shuffle: CheckMenuItem,
    repeat: [(Repeat, CheckMenuItem); 3],
    dock_title: MenuItem,
    dock_play: MenuItem,
    dock_next: MenuItem,
    dock_previous: MenuItem,
}

pub struct MenuBar {
    _menu: Menu,
    _dock: Menu,
    items: Items,
    receive: Receiver<(Command, bool)>,
    /// Items chosen with the pointer since the last frame.
    chosen: Vec<Command>,
    shown: Option<State>,
}

impl MenuBar {
    /// Replaces the default application menu. `None` when the menus could not be made.
    pub fn new(ctx: &egui::Context) -> Option<Self> {
        MainThreadMarker::new()?;
        let item = |command: Command, text: &str| {
            let item = MenuItem::with_id(command.id(), text, true, None);
            if let Some(accelerator) = command.accelerator() {
                item.set_key_accelerator(Some(accelerator)).ok()?;
            }
            Some(item)
        };
        let check = |command: Command, text: &str| {
            let item = CheckMenuItem::with_id(command.id(), text, true, false, None);
            if let Some(accelerator) = command.accelerator() {
                item.set_key_accelerator(Some(accelerator)).ok()?;
            }
            Some(item)
        };
        // No key equivalents in the Dock: they belong to the menu bar.
        let dock_item = |command: Command, text: &str| {
            MenuItem::with_id(format!("{DOCK}{}", command.id()), text, false, None)
        };
        let separator = PredefinedMenuItem::separator;

        let items = Items {
            about: item(Command::About, &format!("About {APP_NAME}"))?,
            check_updates: item(Command::CheckUpdates, "Check for Updates…")?,
            settings: item(Command::Settings, "Settings…")?,
            shortcuts: item(Command::Shortcuts, "Keyboard Shortcuts")?,
            back: item(Command::Back, "Back")?,
            forward: item(Command::Forward, "Forward")?,
            search: item(Command::Search, "Search")?,
            sidebar: item(Command::Sidebar, "Hide Sidebar")?,
            up_next: check(Command::UpNext, "Up Next")?,
            now_playing: check(Command::NowPlaying, "Now Playing")?,
            mini: check(Command::MiniPlayer, "Mini Player")?,
            reload: item(Command::Reload, "Reload Library")?,
            play: item(Command::PlayPause, "Play")?,
            next: item(Command::Next, "Next")?,
            previous: item(Command::Previous, "Previous")?,
            shuffle: check(Command::Shuffle, "Shuffle")?,
            repeat: [
                (Repeat::Off, check(Command::Repeat(Repeat::Off), "Off")?),
                (Repeat::All, check(Command::Repeat(Repeat::All), "All")?),
                (Repeat::One, check(Command::Repeat(Repeat::One), "One")?),
            ],
            dock_title: MenuItem::new("Not Playing", false, None),
            dock_play: dock_item(Command::PlayPause, "Play"),
            dock_next: dock_item(Command::Next, "Next"),
            dock_previous: dock_item(Command::Previous, "Previous"),
        };

        let app = Submenu::new(APP_NAME, true);
        app.append_items(&[
            &items.about,
            &items.check_updates,
            &separator(),
            &items.settings,
            &separator(),
            &PredefinedMenuItem::services(None),
            &separator(),
            &PredefinedMenuItem::hide(Some(&format!("Hide {APP_NAME}"))),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &separator(),
            &PredefinedMenuItem::quit(Some(&format!("Quit {APP_NAME}"))),
        ])
        .ok()?;

        let view = Submenu::new("View", true);
        view.append_items(&[
            &items.back,
            &items.forward,
            &separator(),
            &items.search,
            &separator(),
            &items.sidebar,
            &items.up_next,
            &items.now_playing,
            &items.mini,
            &separator(),
            &items.reload,
            &separator(),
            &PredefinedMenuItem::fullscreen(Some("Enter Full Screen")),
        ])
        .ok()?;

        let repeat = Submenu::new("Repeat", true);
        repeat
            .append_items(&[&items.repeat[0].1, &items.repeat[1].1, &items.repeat[2].1])
            .ok()?;
        let controls = Submenu::new("Controls", true);
        controls
            .append_items(&[
                &items.play,
                &items.next,
                &items.previous,
                &separator(),
                &items.shuffle,
                &repeat,
                &separator(),
                &item(Command::VolumeUp, "Volume Up")?,
                &item(Command::VolumeDown, "Volume Down")?,
            ])
            .ok()?;

        let window = Submenu::new("Window", true);
        window
            .append_items(&[
                &PredefinedMenuItem::minimize(None),
                &PredefinedMenuItem::maximize(Some("Zoom")),
                &separator(),
                &PredefinedMenuItem::bring_all_to_front(None),
            ])
            .ok()?;

        let help = Submenu::new("Help", true);
        help.append_items(&[
            &item(Command::Help, &format!("{APP_NAME} Help"))?,
            &items.shortcuts,
        ])
        .ok()?;

        let menu = Menu::new();
        menu.append_items(&[&app, &view, &controls, &window, &help])
            .ok()?;

        // macOS adds its own items (Options, Show All Windows, Hide, Quit) below.
        let dock = Menu::new();
        dock.append_items(&[
            &items.dock_title,
            &separator(),
            &items.dock_play,
            &items.dock_next,
            &items.dock_previous,
        ])
        .ok()?;

        let (send, receive) = channel();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some(chosen) = chosen(event.id.as_ref(), chosen_by_key) {
                let _ = send.send(chosen);
                // While the window is minimized or covered this still runs
                // `App::logic`, which applies the choice.
                ctx.request_repaint();
            }
        })));
        menu.init_for_nsapp();
        window.set_as_windows_menu_for_nsapp();
        help.set_as_help_menu_for_nsapp();
        install_dock_menu(&dock);
        Some(Self {
            _menu: menu,
            _dock: dock,
            items,
            receive,
            chosen: Vec::new(),
            shown: None,
        })
    }

    /// Hands menu shortcuts to the window as key presses and keeps pointer choices for `take`.
    pub fn input(&mut self, raw: &mut egui::RawInput) {
        while let Ok((command, by_key)) = self.receive.try_recv() {
            // A check item ticks itself when chosen: show the app's state again.
            self.shown = None;
            match command.key() {
                Some((modifiers, key)) if by_key => {
                    raw.events.extend(key_presses(modifiers, key));
                }
                _ => self.chosen.push(command),
            }
        }
    }

    pub fn take(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.chosen)
    }

    pub fn show(&mut self, state: State) {
        if self.shown.as_ref() == Some(&state) {
            return;
        }
        let items = &self.items;
        let page = state.library && !state.lyrics && !state.mini;
        items.about.set_enabled(!state.dialog);
        items.check_updates.set_enabled(!state.dialog);
        items.settings.set_enabled(!state.dialog && !state.lyrics);
        items.shortcuts.set_enabled(!state.dialog);
        let history = state.library && !state.mini && !state.dialog;
        items.back.set_enabled(history && state.back);
        items.forward.set_enabled(history && state.forward);
        items.search.set_enabled(state.library && !state.lyrics);
        items.sidebar.set_enabled(page);
        items.sidebar.set_text(if state.sidebar_hidden {
            "Show Sidebar"
        } else {
            "Hide Sidebar"
        });
        items.up_next.set_enabled(page);
        items.up_next.set_checked(state.up_next);
        // In full-screen lyrics, Now Playing (⌘L) goes back to the page.
        items.now_playing.set_enabled(state.library && !state.mini);
        items
            .now_playing
            .set_checked(state.now_playing || state.lyrics);
        items
            .mini
            .set_enabled(state.library && !state.lyrics && !state.dialog);
        items.mini.set_checked(state.mini);
        items.reload.set_enabled(state.signed_in);
        let play = if state.playing { "Pause" } else { "Play" };
        for (play_item, next, previous) in [
            (&items.play, &items.next, &items.previous),
            (&items.dock_play, &items.dock_next, &items.dock_previous),
        ] {
            play_item.set_enabled(state.track);
            play_item.set_text(play);
            next.set_enabled(state.track);
            previous.set_enabled(state.track);
        }
        items.dock_title.set_text(
            state
                .title
                .as_deref()
                .map_or_else(|| "Not Playing".to_owned(), item_text),
        );
        items.shuffle.set_enabled(state.library);
        items.shuffle.set_checked(state.shuffle);
        for (repeat, item) in &items.repeat {
            item.set_enabled(state.library);
            item.set_checked(state.repeat == *repeat);
        }
        self.shown = Some(state);
    }
}

impl App {
    pub(super) fn menu_state(&self) -> State {
        let lyrics = self.now.lyrics_focused();
        let entry = self.queue.current_entry();
        let signed_in = matches!(self.stage, Stage::Ready);
        State {
            signed_in,
            library: signed_in && self.catalog.is_some(),
            lyrics,
            dialog: self.playlists.is_open(),
            // As the top bar's back button: Back leaves full-screen lyrics and Now playing first.
            back: lyrics || self.account.now_open || !self.account.history.is_empty(),
            forward: !lyrics && !self.account.forward.is_empty(),
            track: entry.is_some(),
            title: entry.map(|entry| entry.track.title.clone()),
            playing: self.now().1,
            shuffle: self.settings.shuffle,
            repeat: self.settings.repeat,
            sidebar_hidden: self.settings.sidebar_hidden,
            up_next: self.settings.queue_panel,
            now_playing: self.account.now_open,
            mini: self.mini.active(),
        }
    }

    /// What the menu items chosen with the pointer do. Their shortcuts take
    /// the keyboard's way instead, through [`MenuBar::input`].
    pub(super) fn menu_actions(&mut self, actions: &mut Vec<Action>) {
        let Some(bar) = &mut self.menu_bar else {
            return;
        };
        let chosen = bar.take();
        if chosen.is_empty() {
            return;
        }
        let state = self.menu_state();
        // A dialog over the page keeps the page as it is; playback still answers.
        let page = state.library
            && !state.lyrics
            && !state.mini
            && !self.settings_window.open
            && !state.dialog;
        // Back also leaves full-screen lyrics, as Escape does.
        let history = state.library && !state.mini && !self.settings_window.open && !state.dialog;
        // Settings shows only over the full window.
        let leave = |actions: &mut Vec<Action>| {
            if state.mini {
                actions.push(Action::ToggleMiniPlayer);
            }
            if state.lyrics {
                actions.push(Action::ToggleLyricsFocus);
            }
        };
        for command in chosen {
            match command {
                Command::About | Command::Shortcuts | Command::CheckUpdates if !state.dialog => {
                    leave(actions);
                    if command == Command::CheckUpdates {
                        actions.push(Action::OpenUpdates);
                        actions.push(Action::CheckUpdates);
                    } else {
                        let section = if command == Command::About {
                            Section::About
                        } else {
                            Section::Shortcuts
                        };
                        self.settings_window.open(section);
                        self.ctx.request_repaint();
                    }
                }
                Command::Settings if !state.dialog && !state.lyrics => {
                    leave(actions);
                    actions.push(Action::OpenSettings);
                }
                Command::Help => self.ctx.open_url(egui::OpenUrl::new_tab(REPOSITORY)),
                Command::Back if history && state.back => actions.push(Action::Back),
                Command::Forward if history && state.forward => actions.push(Action::Forward),
                Command::Search if state.library && !state.lyrics => {
                    leave(actions);
                    self.search_focus = true;
                }
                Command::Sidebar if page => actions.push(Action::ToggleSidebar),
                Command::UpNext if page => actions.push(Action::ToggleQueuePanel),
                Command::NowPlaying if state.library && state.lyrics => {
                    actions.push(Action::ToggleLyricsFocus);
                }
                Command::NowPlaying if page => actions.push(Action::ToggleNowPlaying),
                Command::MiniPlayer if state.library && !state.lyrics => {
                    actions.push(Action::ToggleMiniPlayer);
                }
                Command::Reload if state.signed_in => actions.push(Action::Reload),
                Command::PlayPause if state.track => actions.push(Action::TogglePlay),
                Command::Next if state.track => actions.push(Action::Next),
                Command::Previous if state.track => actions.push(Action::Previous),
                Command::Shuffle if state.library => {
                    actions.push(Action::SetShuffle(!self.settings.shuffle));
                }
                Command::Repeat(repeat) if state.library => self.settings.repeat = repeat,
                Command::VolumeUp if state.library => self.nudge_volume(true),
                Command::VolumeDown if state.library => self.nudge_volume(false),
                _ => {}
            }
        }
    }

    pub(super) fn show_menu_bar(&mut self) {
        let state = self.menu_state();
        if let Some(bar) = &mut self.menu_bar {
            bar.show(state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_its_own_id() {
        for command in Command::ALL {
            assert_eq!(Command::from_id(command.id()), Some(command));
        }
        assert_eq!(Command::from_id("unknown"), None);
    }

    #[test]
    fn shortcuts_are_unique_and_the_menu_can_show_them() {
        let keys: Vec<_> = Command::ALL.into_iter().filter_map(Command::key).collect();
        for (index, key) in keys.iter().enumerate() {
            assert!(!keys[..index].contains(key), "{key:?} is used twice");
        }
        for command in Command::ALL {
            assert_eq!(command.key().is_some(), command.accelerator().is_some());
        }
    }

    #[test]
    fn back_and_forward_use_the_command_brackets() {
        let meta = MenuModifiers::META;
        let character = |text: &str| MenuKey::Character(text.to_owned());
        for (command, key, text) in [
            (Command::Back, Key::OpenBracket, "["),
            (Command::Forward, Key::CloseBracket, "]"),
            (Command::Settings, Key::Comma, ","),
        ] {
            assert_eq!(command.key(), Some((egui::Modifiers::COMMAND, key)));
            assert_eq!(
                command.accelerator(),
                Some(KeyAccelerator::new(meta, character(text)))
            );
        }
        assert_eq!(
            Command::Search.accelerator(),
            Some(KeyAccelerator::new(meta, character("k")))
        );
    }

    #[test]
    fn the_menu_shortcuts_for_back_and_forward_reach_the_page_history() {
        for (command, back) in [(Command::Back, true), (Command::Forward, false)] {
            let (modifiers, key) = command.key().unwrap();
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                events: key_presses(modifiers, key).to_vec(),
                ..Default::default()
            };
            let mut action = None;
            let mut output = ctx.run_pass(input, |ctx| {
                action = ctx.input_mut(|input| super::super::history_key(input, false));
            });
            output.textures_delta.clear();
            assert!(match action {
                Some(Action::Back) => back,
                Some(Action::Forward) => !back,
                _ => false,
            });
        }
    }

    #[test]
    fn the_menu_search_shortcut_reaches_global_search() {
        let (modifiers, key) = Command::Search.key().unwrap();
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            events: key_presses(modifiers, key).to_vec(),
            ..Default::default()
        };
        let mut found = false;
        let mut output = ctx.run_pass(input, |ctx| {
            found = ctx.input_mut(super::super::search_shortcut);
        });
        output.textures_delta.clear();
        assert!(found);
    }

    #[test]
    fn dock_items_act_directly_and_never_as_a_key_press() {
        let by_key = || true;
        assert_eq!(chosen("next", by_key), Some((Command::Next, true)));
        assert_eq!(chosen("next", || false), Some((Command::Next, false)));
        for command in [Command::PlayPause, Command::Next, Command::Previous] {
            let id = format!("{DOCK}{}", command.id());
            assert_eq!(
                chosen(&id, || panic!("the Dock is no key press")),
                Some((command, false))
            );
        }
        assert_eq!(chosen("dock-unknown", by_key), None);
        assert_eq!(chosen("unknown", by_key), None);
    }

    #[test]
    fn song_titles_fit_a_menu_item() {
        assert_eq!(item_text("Simon & Garfunkel"), "Simon && Garfunkel");
        assert_eq!(item_text("Short"), "Short");
        let long = "A".repeat(80);
        let shown = item_text(&long);
        assert_eq!(shown.chars().count(), 60);
        assert!(shown.ends_with('…'));
        assert_eq!(item_text(&"é".repeat(60)), "é".repeat(60));
    }

    #[test]
    fn a_shortcut_reaches_the_window_as_a_press_and_a_release() {
        let [press, release] = key_presses(egui::Modifiers::COMMAND, Key::L);
        assert!(matches!(
            press,
            egui::Event::Key { key: Key::L, pressed: true, modifiers, .. }
                if modifiers.mac_cmd && modifiers.command
        ));
        assert!(matches!(
            release,
            egui::Event::Key {
                key: Key::L,
                pressed: false,
                ..
            }
        ));
    }
}
