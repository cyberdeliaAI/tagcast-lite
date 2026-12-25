//! The desktop window: sign-in, library browser, queue and now-playing bar.

mod appearance;
mod artwork;
mod catalog;
mod discovery;
mod grid;
mod listening;
mod media;
#[cfg(target_os = "macos")]
mod menu;
mod mini;
mod mixes;
mod now;
mod picked;
mod playlist_edit;
mod queue;
mod queue_scroll;
mod radio;
mod sound;
mod theme;
mod unplayable;
mod updates;
mod views;

use std::{
    collections::HashSet,
    error::Error,
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use eframe::egui::{self, Key, Margin, RichText};
use serde::{Deserialize, Serialize};
use tagcast_player::{
    APP_NAME, CancellationToken, Failure, Result,
    account::{
        Account, Http, LibraryUpdate, Session, Track, data_dir, logout, playlist_edit::Refresh,
        tidy_data_dir, write_private_once,
    },
    audio::{self, NextTrack, Output, Phase, Player},
    transport::{MediaRequest, Quality},
};

use crate::instance::{self, Running, ShowRequest, Start};

use self::{
    artwork::Artwork,
    catalog::{
        AlbumSort, ArtistRole, ArtistSort, BrowseGroup, BrowseKind, BrowseSort, Catalog,
        SearchResults, SongSort,
    },
    queue::{Queue, Removed},
};

pub struct Options {
    pub client_id: Option<String>,
}

const APP_ID: &str = "tagcast-player";

/// Extra room at the top of the window. On macOS the content runs up behind
/// the title bar, where the window buttons sit and clicks drag the window.
const TITLE_BAR: i8 = if cfg!(target_os = "macos") { 16 } else { 0 };

/// macOS names the About, Hide and Quit items of the application menu after
/// the process, which would otherwise be the binary's file name.
#[cfg(target_os = "macos")]
fn name_process() {
    use objc2_foundation::{NSProcessInfo, NSString};
    NSProcessInfo::processInfo().setProcessName(&NSString::from_str(APP_NAME));
}

#[cfg(target_os = "macos")]
fn macos_app_bundle(exe: &Path) -> Option<&Path> {
    exe.ancestors().nth(3).filter(|app| {
        app.extension().is_some_and(|ext| ext == "app")
            && exe.ends_with("Contents/MacOS/tagcast-player")
    })
}

fn window_icon() -> egui::IconData {
    // Let macOS use the bundle's multi-resolution icon. Replacing it at runtime
    // with an NSImage makes the Dock frame the artwork a second time.
    #[cfg(target_os = "macos")]
    if std::env::current_exe().is_ok_and(|exe| macos_app_bundle(&exe).is_some()) {
        return egui::IconData::default();
    }
    eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon-256.png"))
        .expect("bundled window icon")
}

fn preferences() -> Option<PathBuf> {
    let target = data_dir()?.join("app.ron");
    let previous = [APP_ID, APP_NAME, "Tagcast Player"]
        .into_iter()
        .filter_map(eframe::storage_dir)
        .map(|dir| dir.join("app.ron"));
    Some(migrate_preferences(target, previous))
}

fn migrate_preferences(target: PathBuf, previous: impl IntoIterator<Item = PathBuf>) -> PathBuf {
    if target.exists() {
        return target;
    }
    for old in previous {
        if old != target && old.is_file() {
            return if copy_preferences(&old, &target).is_ok() {
                target
            } else {
                old
            };
        }
    }
    target
}

fn copy_preferences(from: &Path, to: &Path) -> std::io::Result<()> {
    const MAX_BYTES: u64 = 2 * 1024 * 1024;
    let mut data = Vec::new();
    File::open(from)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_BYTES {
        return Err(std::io::Error::other("Preferences file is too large"));
    }
    write_private_once(to, |file| file.write_all(&data))
}

#[cfg(test)]
mod history_tests {
    use super::*;

    /// Runs two frames with a text field, focused in the first one when
    /// `focus`, and returns what `history_key` makes of `events` in the second.
    fn history_key_after(events: Vec<egui::Event>, focus: bool) -> Option<Action> {
        let ctx = egui::Context::default();
        let mut text = String::new();
        let mut result = None;
        for frame in 0..2 {
            let input = egui::RawInput {
                events: if frame == 1 {
                    events.clone()
                } else {
                    Vec::new()
                },
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                // As `App::keyboard`: before the page draws.
                let typing = ui.ctx().egui_wants_keyboard_input();
                if frame == 1 {
                    assert_eq!(
                        typing, focus,
                        "the field has the keyboard only when focused"
                    );
                    result = ui.ctx().input_mut(|input| history_key(input, typing));
                }
                let field = ui.text_edit_singleline(&mut text);
                if focus && frame == 0 {
                    field.request_focus();
                }
            });
            output.textures_delta.clear();
        }
        result
    }

    fn press(modifiers: egui::Modifiers, key: Key) -> Vec<egui::Event> {
        vec![egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }]
    }

    #[test]
    fn command_brackets_go_back_and_forward() {
        let command = egui::Modifiers::COMMAND;
        assert!(matches!(
            history_key_after(press(command, Key::OpenBracket), false),
            Some(Action::Back)
        ));
        assert!(matches!(
            history_key_after(press(command, Key::CloseBracket), false),
            Some(Action::Forward)
        ));
        assert!(history_key_after(press(egui::Modifiers::NONE, Key::OpenBracket), false).is_none());
        assert!(history_key_after(press(command, Key::ArrowLeft), false).is_none());
    }

    #[test]
    fn a_focused_text_field_keeps_the_command_brackets() {
        let command = egui::Modifiers::COMMAND;
        assert!(history_key_after(press(command, Key::OpenBracket), true).is_none());
        assert!(history_key_after(press(command, Key::CloseBracket), true).is_none());
    }

    #[test]
    fn a_library_refresh_keeps_pages_that_still_lead_somewhere() {
        let catalog = |album: &str, playlists: &[u64]| {
            let playlists: serde_json::Map<_, _> = playlists
                .iter()
                .map(|id| {
                    let row = serde_json::json!({"name": format!("List {id}"), "tracks": [101]});
                    (id.to_string(), row)
                })
                .collect();
            let library = serde_json::json!({"library": {
                "artists": {"1": {"name": "An Artist"}},
                "albums": {album: {"name": "Album", "artist_id": 1, "tracks": [101]}},
                "tracks": {"101": {"title": "One", "artist_id": 1, "album_id": album,
                                   "track": 1, "file": "/128/a/101"}},
                "playlists": playlists,
            }});
            Catalog::new(tagcast_player::account::Library::parse(&library).unwrap())
        };
        let (old, new) = (catalog("10", &[7, 8]), catalog("20", &[6, 8]));
        let at = |catalog: &Catalog, id| Page::Playlist(catalog.playlist_index(id).unwrap());
        let refreshed = |page: Page| refreshed_page(&page, Some(&old), &new, &[]);

        assert_eq!(refreshed(at(&old, 8)), Some(at(&new, 8)));
        assert_eq!(refreshed(at(&old, 7)), None, "the playlist was removed");
        assert_eq!(refreshed(Page::Songs), Some(Page::Songs));
        let album = Page::Album(old.albums[0].id);
        assert_eq!(refreshed_page(&album, Some(&old), &old, &[]), Some(album));
        assert_eq!(refreshed(Page::Mix("Gone".into())), None);
        assert_eq!(refreshed_page(&at(&old, 8), None, &new, &[]), None);
    }

    #[test]
    fn history_keeps_the_latest_pages() {
        let mut history = Vec::new();
        for id in 0..70 {
            remember(
                &mut history,
                Visit {
                    page: Page::Album(id),
                    now_open: false,
                    picked: Default::default(),
                    search: None,
                    album_sort: None,
                },
            );
        }
        assert_eq!(history.len(), 64);
        assert!(
            history
                .first()
                .is_some_and(|visit| visit.page == Page::Album(6))
        );
        assert!(
            history
                .last()
                .is_some_and(|visit| visit.page == Page::Album(69))
        );
    }
}

#[cfg(test)]
mod preferences_tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn packaged_app_uses_the_bundle_icon_and_source_runs_use_the_png() {
        let app = Path::new("/Applications/Tagcast Lite.app");
        let binary = app.join("Contents/MacOS/tagcast-player");
        assert_eq!(macos_app_bundle(&binary), Some(app));
        assert_eq!(
            macos_app_bundle(Path::new("/tmp/target/debug/tagcast-player")),
            None
        );
        assert_eq!(
            macos_app_bundle(&app.join("Contents/Helpers/tagcast-player")),
            None
        );
    }

    #[test]
    fn existing_album_sort_preferences_get_independent_discography_defaults() {
        let settings: Settings = serde_json::from_value(serde_json::json!({
            "album_sort": "Title", "album_sort_reversed": true
        }))
        .unwrap();
        assert_eq!(settings.discography_sort, AlbumSort::Year);
        assert!(!settings.discography_reversed);
        assert_eq!(settings.album_sort, AlbumSort::Title);
        assert!(settings.album_sort_reversed);
    }

    #[test]
    fn migrates_preferences_without_replacing_existing_settings() {
        let folder = tempfile::tempdir().unwrap();
        let old = folder.path().join("old.ron");
        let target = folder.path().join("player/app.ron");
        std::fs::write(&old, b"original settings").unwrap();
        assert_eq!(migrate_preferences(target.clone(), [old.clone()]), target);
        assert_eq!(std::fs::read(&target).unwrap(), b"original settings");
        std::fs::write(&target, b"updated settings").unwrap();
        assert_eq!(migrate_preferences(target.clone(), [old.clone()]), target);
        assert_eq!(std::fs::read(&target).unwrap(), b"updated settings");
        assert_eq!(std::fs::read(&old).unwrap(), b"original settings");
    }
}

pub fn run(options: Options) -> std::result::Result<(), Box<dyn Error>> {
    #[cfg(target_os = "macos")]
    name_process();
    // The three title bar settings only act on macOS: the sidebar and page
    // run to the top edge, and the title stays out of the window.
    let viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_app_id(APP_ID)
        .with_inner_size([1200.0, 780.0])
        .with_min_inner_size(mini::FULL_MIN)
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false)
        .with_icon(window_icon());
    #[cfg(debug_assertions)]
    let fixture_preferences = std::env::var_os("TAGCAST_PLAYER_FIXTURE")
        .map(|_| tempfile::NamedTempFile::new())
        .transpose()?;
    #[cfg(debug_assertions)]
    let persistence_path = match &fixture_preferences {
        Some(file) => Some(file.path().to_owned()),
        None => preferences(),
    };
    #[cfg(not(debug_assertions))]
    let persistence_path = preferences();
    let native = eframe::NativeOptions {
        viewport,
        persistence_path,
        ..Default::default()
    };
    #[cfg(debug_assertions)]
    let shared = fixture_preferences.is_none();
    #[cfg(not(debug_assertions))]
    let shared = true;
    let mut running = match data_dir().filter(|_| shared) {
        Some(folder) => match instance::start(&folder, Duration::from_secs(10)) {
            Start::Only(running) => {
                let client_id = options.client_id.clone();
                thread::spawn(move || tidy_data_dir(&folder, client_id.as_deref()));
                running
            }
            Start::Shown => return Ok(()),
            Start::NoAnswer => return no_answer(),
        },
        None => Running::default(),
    };
    let restart = Arc::new(AtomicBool::new(false));
    let requested = Arc::clone(&restart);
    let executable = std::env::current_exe();
    eframe::run_native(
        APP_NAME,
        native,
        Box::new(|cc| Ok(Box::new(App::new(cc, options, requested, &mut running)))),
    )?;
    // The restarted app must find the lock free.
    drop(running);
    if restart.load(Ordering::Acquire) {
        let mut command = std::process::Command::new(executable?);
        command
            .args(
                std::env::args_os()
                    .skip(1)
                    .filter(|a| !a.to_string_lossy().starts_with("-psn_")),
            )
            .spawn()?;
    }
    Ok(())
}

/// Without this, starting Lite would seem to do nothing.
fn no_answer() -> std::result::Result<(), Box<dyn Error>> {
    // This window has no preferences of its own to keep.
    let unsaved = tempfile::NamedTempFile::new()?;
    let native = eframe::NativeOptions {
        persistence_path: Some(unsaved.path().to_owned()),
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_app_id(APP_ID)
            .with_inner_size([420.0, 130.0])
            .with_resizable(false)
            .with_icon(window_icon()),
        ..Default::default()
    };
    eframe::run_ui_native(APP_NAME, native, |ui, _| {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(8.0);
            ui.heading("Tagcast Lite is already running");
            ui.label("It does not respond. Quit it or restart the computer, then try again.");
            ui.add_space(8.0);
            if ui.button("Close").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    })?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Repeat {
    Off,
    All,
    One,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    /// Slider position, 0 to 1. The output gain is its square.
    volume: f32,
    sound: audio::sound::Settings,
    muted: bool,
    quality: String,
    repeat: Repeat,
    shuffle: bool,
    album_sort: AlbumSort,
    album_sort_reversed: bool,
    background_info: bool,
    shared_genres_only: bool,
    discography_sort: AlbumSort,
    discography_reversed: bool,
    artist_sort: ArtistSort,
    track_artist_sort: ArtistSort,
    gapless: bool,
    queue_panel: bool,
    automatic_updates: bool,
    /// Sort names as if a leading "The" were not there.
    ignore_the: bool,
    /// The Artists page lists album artists only, instead of everyone on a track.
    album_artists_only: bool,
    /// Cover size in the album and artist grids.
    cover_size: grid::CoverSize,
    /// Which song table columns show, and how wide they are.
    columns: views::ColumnPrefs,
    /// Look up lyrics on LRCLIB for Now playing. Off until the listener turns it on.
    lyrics: bool,
    /// The chosen audio output by name; `None` follows the system default.
    output_device: Option<String>,
    /// The sidebar is hidden, leaving the page the whole width.
    sidebar_hidden: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 0.9,
            sound: audio::sound::Settings::default(),
            muted: false,
            quality: "128".into(),
            repeat: Repeat::Off,
            shuffle: false,
            album_sort: AlbumSort::Artist,
            album_sort_reversed: false,
            background_info: false,
            shared_genres_only: false,
            discography_sort: AlbumSort::Year,
            discography_reversed: false,
            artist_sort: ArtistSort::default(),
            track_artist_sort: ArtistSort::default(),
            gapless: false,
            queue_panel: false,
            automatic_updates: true,
            ignore_the: true,
            album_artists_only: false,
            cover_size: grid::CoverSize::default(),
            columns: views::ColumnPrefs::default(),
            lyrics: false,
            output_device: None,
            sidebar_hidden: false,
        }
    }
}

/// The Up next panel's starting width.
const QUEUE_WIDTH: f32 = 320.0;

pub const QUALITIES: [Quality; 6] = [
    Quality::K128,
    Quality::K96,
    Quality::K192,
    Quality::K256,
    Quality::K320,
    Quality::Original,
];

pub fn quality_label(quality: Quality) -> &'static str {
    match quality {
        Quality::Original => "Original",
        Quality::K96 => "96 kbps",
        Quality::K128 => "128 kbps",
        Quality::K192 => "192 kbps",
        Quality::K256 => "256 kbps",
        Quality::K320 => "320 kbps",
    }
}

impl Settings {
    fn quality(&self) -> Quality {
        QUALITIES
            .into_iter()
            .find(|q| q.value() == self.quality)
            .unwrap_or(Quality::K128)
    }

    fn gain(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            self.volume.clamp(0.0, 1.0).powi(2)
        }
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub enum Page {
    /// The start page for browsing and rediscovering the library.
    #[default]
    Home,
    NewMix,
    Mix(String),
    Songs,
    Albums,
    Artists(ArtistRole),
    Album(u64),
    Artist(ArtistRole, String),
    Playlists,
    Playlist(usize),
    Queue,
    Search,
    Browse,
    BrowseAlbums(BrowseGroup),
    Background(discovery::Subject),
    Collection(Collection),
}

#[derive(Clone)]
struct Visit {
    page: Page,
    now_open: bool,
    picked: picked::Picked,
    search: Option<(String, views::SearchTab, usize)>,
    album_sort: Option<(AlbumSort, bool)>,
}

/// Where `page` leads in a refreshed library, or `None` when what it showed is
/// gone. `old` is the library it replaces, if that has the same owner.
fn refreshed_page(
    page: &Page,
    old: Option<&Catalog>,
    new: &Catalog,
    mixes: &[mixes::Mix],
) -> Option<Page> {
    let kept = match page {
        Page::NewMix => old.is_some(),
        Page::Mix(name) => old.is_some() && mixes.iter().any(|mix| &mix.name == name),
        Page::Album(id) => new.album_index.contains_key(id),
        Page::Artist(role, key) => new.artist_by_key(key, *role).is_some(),
        Page::Background(subject) => {
            old.is_some()
                && match subject {
                    discovery::Subject::Artist(name) => [ArtistRole::Album, ArtistRole::Track]
                        .into_iter()
                        .any(|role| new.artist_by_name(name, role).is_some()),
                    discovery::Subject::Album(artist, title) => new
                        .albums
                        .iter()
                        .any(|a| a.name == *title && a.artist == *artist),
                }
        }
        // Another playlist may have taken this place in the list.
        Page::Playlist(index) => {
            let playlist = old?.library.playlists.get(*index)?;
            return new.playlist_index(playlist.id).map(Page::Playlist);
        }
        _ => true,
    };
    kept.then(|| page.clone())
}

/// Adds a page to the Back or Forward history, which keep the latest 64.
fn remember(history: &mut Vec<Visit>, visit: Visit) {
    history.push(visit);
    if history.len() > 64 {
        history.remove(0);
    }
}

fn search_shortcut(input: &mut egui::InputState) -> bool {
    input.consume_key(egui::Modifiers::COMMAND, Key::F)
        || input.consume_key(egui::Modifiers::COMMAND, Key::K)
}

/// ⌘[ and ⌘] (Ctrl on Windows and Linux) go back and forward, as in a
/// browser and as the menu items of the same name. While a text field or
/// another control has the keyboard they do nothing, like ⌘← and ⌘→.
fn history_key(input: &mut egui::InputState, typing: bool) -> Option<Action> {
    if typing {
        return None;
    }
    let command = egui::Modifiers::COMMAND;
    if input.consume_key(command, Key::OpenBracket) {
        Some(Action::Back)
    } else if input.consume_key(command, Key::CloseBracket) {
        Some(Action::Forward)
    } else {
        None
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Collection {
    Favourites,
    Recent,
}

/// What a view asks for. Applied after drawing, so views only borrow what they show.
pub enum Action {
    Go(Page),
    /// Opens a top-level page from the sidebar. It starts a new history, so
    /// the back arrow only appears after following a link from there.
    Show(Page),
    SaveMix(mixes::Mix),
    RenameMix {
        from: String,
        to: String,
    },
    DeleteMix(String),
    Back,
    /// Returns to the page that `Back` left, as in a browser.
    Forward,
    /// `shuffle`: `Some(true)` for a Shuffle button, `Some(false)` for Play, `None` keeps the mode.
    Play {
        tracks: Vec<usize>,
        start: Option<usize>,
        shuffle: Option<bool>,
    },
    Enqueue {
        tracks: Vec<usize>,
        next: bool,
    },
    QueueJump(usize),
    QueueRemove(Vec<usize>),
    QueueClear,
    /// Moves an upcoming entry; `to` is its index afterwards.
    QueueMove {
        from: usize,
        to: usize,
    },
    StartArtistRadio {
        role: ArtistRole,
        key: String,
        albums: Vec<usize>,
    },
    StopArtistRadio,
    SetSleepTimer(now::SleepChoice),
    SetSound(audio::sound::Settings),
    TogglePlay,
    RetryPlayback {
        key: u64,
        from_start: bool,
    },
    /// For a report about a playback problem.
    CopyPlaybackDetails,
    Next,
    Previous,
    Seek(f64),
    SetShuffle(bool),
    CycleRepeat,
    SetQuality(Quality),
    OpenSettings,
    Reload,
    SignOut,
    ToggleFavourite(u64),
    ToggleFavouriteArtist(String),
    SetBackground(bool),
    SaveLastFmKey(String),
    SetSharedGenresOnly(bool),
    OpenDiscoverySettings,
    /// Stars or unstars a song on this computer.
    ToggleFavouriteTrack(u64),
    ToggleGapless,
    RecoverOutput,
    ToggleQueuePanel,
    ToggleMiniPlayer,
    ToggleMiniOnTop,
    OpenUpdates,
    CheckUpdates,
    SetAutomaticUpdates(bool),
    SetIgnoreThe(bool),
    SetAlbumArtistsOnly(bool),
    /// Opens or closes the Now playing view.
    ToggleNowPlaying,
    ToggleLyricsFocus,
    ToggleSidebar,
    SetLyrics(bool),
    SetReportPlays(bool),
    /// Plays through the named output, or the system default for `None`.
    SetOutputDevice(Option<String>),
    /// Looks lyrics up again; `true` for the wider search.
    FindLyrics(bool),
    /// Closes Now playing and opens the Up next panel.
    OpenUpNext,
    OpenPlaylistEdit(playlist_edit::Selection),
    PlaylistEdit(playlist_edit::Intent),
    OpenAccount,
    AskSignOut,
    DownloadUpdate,
    InstallUpdate,
}

enum Message {
    Code(String, String),
    Connected(Result<Arc<Account>>),
    PlaylistEdit(u64, playlist_edit::Reply),
    PlayReported(CancellationToken, Result<()>),
    Cache(Box<Catalog>),
    Library(Result<CatalogUpdate>),
    /// The same library, sorted again after a sorting setting changed.
    Resorted(Box<Catalog>),
    Lyrics {
        track: u64,
        result: std::result::Result<tagcast_player::lyrics::Lyrics, Failure>,
    },
}

enum CatalogUpdate {
    Current { premium: bool, username: String },
    Replaced(Box<Catalog>),
}

#[derive(Default)]
struct Browse {
    kind: BrowseKind,
    sort: BrowseSort,
    reversed: bool,
    query: String,
    rows: Option<Vec<usize>>,
    album_rows: Option<BrowseAlbumRows>,
}

struct BrowseAlbumRows {
    group: BrowseGroup,
    slots: HashSet<usize>,
    order: Option<(Arc<Vec<usize>>, Vec<usize>)>,
}

#[derive(Default)]
struct ArtistBrowser {
    query: String,
    rows: Option<Vec<usize>>,
}

#[derive(Clone)]
enum Source {
    Account(Arc<Account>),
    #[cfg(debug_assertions)]
    Fixture {
        http: Http,
        audio: Option<tagcast_player::Url>,
    },
}

enum Stage {
    SignIn {
        code: Option<(String, String)>,
        error: Option<Failure>,
        stop: CancellationToken,
        busy: bool,
    },
    Ready,
}

/// What belongs to the account that is open: where you are in its library, what
/// you searched and picked there, and what follows from listening to it. It is
/// replaced as a whole, so that nothing of it can turn up in the next account.
#[derive(Default)]
struct AccountState {
    library_error: Option<Failure>,
    radio: Option<radio::Radio>,
    sleep_timer: now::SleepTimer,
    resume_after_album: Option<u64>,
    /// The Now playing view covers the page.
    now_open: bool,
    browse: Browse,
    artist_browsers: [ArtistBrowser; 2],
    song_filter: views::SongFilter,
    songs_query: String,
    playlists_query: String,
    collection_rows: Option<(Collection, Arc<Vec<usize>>)>,
    mix_draft: mixes::Draft,
    mix_rows: Option<Arc<Vec<usize>>>,
    /// The saved mix on the page is being renamed or deleted.
    mix_edit: Option<mixes::Edit>,
    /// The random albums on Home, kept until Shuffle again or a new library.
    home_picks: Option<Vec<usize>>,
    ordered_album: bool,
    page: Page,
    history: Vec<Visit>,
    /// Pages left with Back, most recent last. Following a link clears it.
    forward: Vec<Visit>,
    query: String,
    /// What the sidebar search field shows while search results are not on screen.
    search_draft: String,
    search: Option<(String, Arc<SearchResults>)>,
    search_tab: views::SearchTab,
    /// How many songs the search Songs tab draws so far.
    search_shown: usize,
    /// The highlighted songs in the list on the page.
    picked: picked::Picked,
}

pub struct App {
    updates: updates::Updates,
    restart: Arc<AtomicBool>,
    /// Lite was started again and this window should appear.
    show_requests: Receiver<ShowRequest>,
    /// Until when the window keeps asking for the front.
    coming_forward: Option<Instant>,
    install_after_save: bool,
    fixture: bool,
    mini: mini::MiniPlayer,
    appearance: appearance::Preferences,
    /// When the system's Reduce motion setting was last read.
    motion_checked: Option<Instant>,
    settings_window: appearance::SettingsWindow,
    client_id: Option<String>,
    ctx: egui::Context,
    send: Sender<(u64, Message)>,
    receive: Receiver<(u64, Message)>,
    generation: u64,
    session: Session,
    stage: Stage,
    source: Option<Source>,
    catalog: Option<Catalog>,
    account: AccountState,
    loading: Option<CancellationToken>,
    player: Player,
    _stream: Option<cpal::Stream>,
    audio_error: Option<String>,
    queue: Queue,
    queue_scroll: queue_scroll::QueueScroll,
    /// Up next is open over the page because the window is too narrow to dock it.
    queue_overlay: bool,
    now: now::NowState,
    playlists: playlist_edit::Panel,
    /// Audio outputs to choose from in Settings.
    devices: Vec<String>,
    /// Settings was open last frame.
    settings_shown: bool,
    listening: listening::Listening,
    play_reporter: listening::PlayReporter,
    listening_owner: String,
    listening_writer: listening::Writer,
    listening_dirty: Option<Instant>,
    media: Option<media::Media>,
    media_attempted: bool,
    discovery: discovery::Panel,
    playlists_list_view: bool,
    ending_handled: bool,
    unplayable: unplayable::Unplayable,
    settings: Settings,
    search_focus: bool,
    song_sort: (SongSort, bool),
    art: Artwork,
    ibroadcast_badge: Option<egui::TextureHandle>,
    /// A requested position, shown until playback reaches it.
    seeking: Option<(f64, Instant)>,
    title: String,
    toast: Option<(String, Instant)>,
    #[cfg(target_os = "macos")]
    menu_bar: Option<menu::MenuBar>,
}

impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        options: Options,
        restart: Arc<AtomicBool>,
        running: &mut Running,
    ) -> Self {
        theme::install(&cc.egui_ctx);
        let appearance: appearance::Preferences = cc
            .storage
            .and_then(|storage| eframe::get_value(storage, "appearance"))
            .unwrap_or_default();
        appearance.apply(&cc.egui_ctx);
        let mut settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, "settings"))
            .unwrap_or_default();
        settings.sound.validate();
        let (output, stream, audio_error) =
            match Output::device_named(settings.output_device.as_deref()) {
                Ok((output, stream)) => (output, Some(stream), None),
                Err(error) => (
                    Output::new(48_000),
                    None,
                    Some(format!("No audio output is available ({error})")),
                ),
            };
        output.set_volume(settings.gain());
        output.set_sound(&settings.sound);
        let player = Player::new(output).expect("could not start the audio decoder thread");
        let ibroadcast_badge = artwork::decode(
            include_bytes!("../../assets/ibroadcast-dark-compact-powered.png"),
            339,
        )
        .map(|image| {
            cc.egui_ctx
                .load_texture("ibroadcast-badge", image, egui::TextureOptions::LINEAR)
        });
        let (send, receive) = channel();
        let mut app = Self {
            updates: updates::Updates::new(cc.storage),
            restart,
            show_requests: running.requests({
                let ctx = cc.egui_ctx.clone();
                move || ctx.request_repaint()
            }),
            coming_forward: None,
            install_after_save: false,
            fixture: false,
            mini: mini::MiniPlayer::new(cc.storage),
            appearance,
            motion_checked: Some(Instant::now()),
            settings_window: appearance::SettingsWindow::with_sound(settings.sound.clone()),
            client_id: options.client_id,
            ctx: cc.egui_ctx.clone(),
            send,
            receive,
            generation: 0,
            session: Session::default(),
            stage: Stage::Ready,
            source: None,
            catalog: None,
            account: AccountState::default(),
            loading: None,
            player,
            _stream: stream,
            audio_error,
            queue: Queue::default(),
            queue_scroll: Default::default(),
            queue_overlay: false,
            now: now::NowState::new(),
            playlists: Default::default(),
            devices: Vec::new(),
            settings_shown: false,
            listening: listening::Listening::default(),
            play_reporter: Default::default(),
            listening_owner: String::new(),
            listening_writer: listening::Writer::new(),
            listening_dirty: None,
            media: None,
            media_attempted: false,
            discovery: Default::default(),
            playlists_list_view: false,
            ending_handled: false,
            unplayable: Default::default(),
            settings,
            search_focus: false,
            song_sort: (SongSort::Artist, false),
            art: Artwork::new(cc.egui_ctx.clone()),
            ibroadcast_badge,
            seeking: None,
            title: String::new(),
            toast: None,
            #[cfg(target_os = "macos")]
            menu_bar: menu::MenuBar::new(&cc.egui_ctx),
        };
        #[cfg(debug_assertions)]
        if app.open_fixture() {
            app.fixture = true;
            return app;
        }
        app.connect();
        app
    }

    /// Development aid: `TAGCAST_PLAYER_FIXTURE=library.json` shows a saved
    /// iBroadcast library response without signing in, and
    /// `TAGCAST_PLAYER_FIXTURE_AUDIO=http://127.0.0.1:…/file.wav` plays that file for every track.
    #[cfg(debug_assertions)]
    fn open_fixture(&mut self) -> bool {
        let Some(path) = std::env::var_os("TAGCAST_PLAYER_FIXTURE") else {
            return false;
        };
        if path == "signin" {
            self.stage = Stage::SignIn {
                code: Some((
                    "https://oauth.ibroadcast.com/device".into(),
                    "TCP-4821".into(),
                )),
                error: None,
                stop: CancellationToken::new(),
                busy: true,
            };
            return true;
        }
        let library = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .and_then(|value| tagcast_player::account::Library::parse(&value).ok());
        let Some(mut library) = library else {
            self.account.library_error =
                Some(Failure::Invalid("The fixture library is unreadable"));
            self.stage = Stage::Ready;
            return true;
        };
        library.owner = "1".into();
        library.premium = true;
        library.username = "listener".into();
        if let Ok(server) = std::env::var("TAGCAST_PLAYER_FIXTURE_ART") {
            library.fixture_artwork_server(&server);
        }
        let audio = std::env::var("TAGCAST_PLAYER_FIXTURE_AUDIO")
            .ok()
            .and_then(|url| url.parse().ok());
        self.source = Http::new().ok().map(|http| Source::Fixture { http, audio });
        if self._stream.is_none() {
            // Without an audio device, drain the output in real time so playback still advances.
            let output = self.player.output.clone();
            self.audio_error = None;
            thread::spawn(move || {
                let mut block = vec![[0.0f32; 2]; (output.rate / 100) as usize];
                loop {
                    output.render_fixture(&mut block);
                    thread::sleep(Duration::from_millis(10));
                }
            });
        }
        self.catalog = Some(Catalog::with_ignore_the(library, self.settings.ignore_the));
        self.stage = Stage::Ready;
        // For previews of the search page.
        if let Ok(query) = std::env::var("TAGCAST_PLAYER_FIXTURE_QUERY") {
            self.account.query = query;
            self.account.page = Page::Search;
        }
        true
    }

    fn connect(&mut self) {
        self.session.close();
        self.session = Session::default();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let session = self.session.clone();
        let stop = CancellationToken::new();
        self.stage = Stage::SignIn {
            code: None,
            error: None,
            stop: stop.clone(),
            busy: true,
        };
        let (send, ctx, client_id) = (self.send.clone(), self.ctx.clone(), self.client_id.clone());
        thread::spawn(move || {
            let result = Http::new().and_then(|http| {
                Account::connect(http, client_id, session, &stop, |uri, code| {
                    let _ = send.send((generation, Message::Code(uri.into(), code.into())));
                    ctx.request_repaint();
                })
            });
            let _ = send.send((generation, Message::Connected(result)));
            ctx.request_repaint();
        });
    }

    fn load_library(&mut self, force: bool) {
        if self.loading.is_some() || self.playlists.saving() {
            return;
        }
        let Some(Source::Account(account)) = &self.source else {
            return;
        };
        let stop = CancellationToken::new();
        self.loading = Some(stop.clone());
        let (account, send, ctx) = (account.clone(), self.send.clone(), self.ctx.clone());
        let generation = self.generation;
        let ignore_the = self.settings.ignore_the;
        let mut stamp = self
            .catalog
            .as_ref()
            .filter(|_| !force)
            .map(|catalog| catalog.library.stamp());
        thread::spawn(move || {
            if stamp.is_none()
                && !force
                && let Some(cache) = account.cached_library()
            {
                stamp = Some(cache.stamp());
                let catalog = Catalog::with_ignore_the(cache, ignore_the);
                let _ = send.send((generation, Message::Cache(Box::new(catalog))));
                ctx.request_repaint();
            }
            let result = account.library(&stop, stamp).map(|update| match update {
                LibraryUpdate::Current { premium, username } => {
                    CatalogUpdate::Current { premium, username }
                }
                LibraryUpdate::Replaced(library) => CatalogUpdate::Replaced(Box::new(
                    Catalog::with_ignore_the(*library, ignore_the),
                )),
            });
            let _ = send.send((generation, Message::Library(result)));
            ctx.request_repaint();
        });
    }

    fn sign_out(&mut self) {
        self.leave_account();
        self.session.close();
        if let Some(stop) = self.loading.take() {
            stop.cancel();
        }
        self.catalog = None;
        self.source = None;
        if let Err(error) = logout(self.client_id.clone()) {
            self.notify(error.to_string());
        }
        self.connect();
    }

    /// Saves what the open account listened to and starts afresh for the next.
    fn leave_account(&mut self) {
        self.play_reporter.cancel();
        self.play_reporter.new_play();
        self.flush_listening();
        self.listening_owner.clear();
        self.listening = listening::Listening::default();
        self.player.stop();
        self.queue.clear();
        self.queue_scroll.resume();
        self.now.close_lyrics_focus(&self.ctx);
        self.now = now::NowState::new();
        self.playlists.reset();
        self.discovery.reset();
        self.art.clear();
        self.account = AccountState::default();
    }

    fn handle(&mut self, generation: u64, message: Message) {
        if generation != self.generation {
            return;
        }
        match message {
            Message::Code(uri, user_code) => {
                if let Stage::SignIn { code, .. } = &mut self.stage {
                    *code = Some((uri, user_code));
                }
            }
            Message::Connected(Ok(account)) => {
                self.source = Some(Source::Account(account));
                self.stage = Stage::Ready;
                self.load_library(false);
            }
            Message::Connected(Err(failure)) => {
                if let Stage::SignIn { error, busy, .. } = &mut self.stage {
                    *busy = false;
                    *error = (failure != Failure::Cancelled).then_some(failure);
                }
            }
            Message::PlaylistEdit(attempt, reply) => self.playlist_reply(attempt, reply),
            Message::PlayReported(stop, result) => {
                if !stop.is_cancelled()
                    && !self.play_reporter.warned
                    && let Err(error) = result
                    && error != Failure::Cancelled
                {
                    self.play_reporter.warned = true;
                    self.notify(format!("Could not confirm the play in iBroadcast: {error}"));
                }
            }
            Message::Cache(catalog) => self.library_ready(*catalog),
            Message::Resorted(catalog) => self.resorted(*catalog),
            Message::Lyrics { track, result } => self.now.lyrics_ready(track, result),
            Message::Library(result) => {
                self.loading = None;
                match result {
                    Ok(CatalogUpdate::Replaced(catalog)) => self.library_ready(*catalog),
                    Ok(CatalogUpdate::Current { premium, username }) => {
                        if let Some(catalog) = &mut self.catalog {
                            catalog.library.premium = premium;
                            catalog.library.username = username;
                        }
                        self.account.library_error = None;
                    }
                    Err(Failure::Cancelled) => {}
                    Err(failure) => {
                        if self.catalog.is_some() {
                            self.notify(failure.to_string());
                        }
                        self.account.library_error = Some(failure);
                    }
                }
            }
        }
    }

    /// Brings the library up to date after adding to playlists. Fetches it again
    /// only if more changed than Lite can tell from its own additions.
    fn refresh_library(&mut self, refresh: Refresh) {
        let changes = match refresh {
            Refresh::Nothing => return,
            Refresh::Playlists(changes) => changes,
            Refresh::Library => return self.load_library(true),
        };
        let (Some(Source::Account(account)), Some(catalog)) = (&self.source, &mut self.catalog)
        else {
            return;
        };
        if !catalog.apply(&changes) {
            return self.load_library(true);
        }
        // The filter on the open playlist page may match the added songs too.
        self.account.song_filter = Default::default();
        let (account, library) = (account.clone(), catalog.library.clone());
        thread::spawn(move || account.save_library(&library));
    }

    /// Sorts the library again in the background, then swaps it in.
    fn set_ignore_the(&mut self, ignore: bool) {
        if self.settings.ignore_the == ignore {
            return;
        }
        self.settings.ignore_the = ignore;
        self.resort();
    }

    /// Does nothing when the library is in the chosen order already.
    fn resort(&self) {
        let ignore = self.settings.ignore_the;
        let Some(catalog) = &self.catalog else {
            return;
        };
        if catalog.ignore_the == ignore {
            return;
        }
        let library = catalog.library.clone();
        let (send, ctx, generation) = (self.send.clone(), self.ctx.clone(), self.generation);
        thread::spawn(move || {
            let catalog = Catalog::with_ignore_the(library, ignore);
            let _ = send.send((generation, Message::Resorted(Box::new(catalog))));
            ctx.request_repaint();
        });
    }

    /// Takes a resorted catalog, keeping the page and history.
    fn resorted(&mut self, catalog: Catalog) {
        let same = self.catalog.as_ref().is_some_and(|current| {
            current.library.owner == catalog.library.owner
                && current.library.stamp() == catalog.library.stamp()
                && catalog.ignore_the == self.settings.ignore_the
        });
        if !same {
            // The library may have changed while it was being sorted.
            return self.resort();
        }
        self.account.search = None;
        self.account.collection_rows = None;
        self.account.mix_rows = None;
        self.account.home_picks = None;
        self.account.browse.rows = None;
        self.account.browse.album_rows = None;
        for browser in &mut self.account.artist_browsers {
            browser.rows = None;
        }
        self.account.song_filter = Default::default();
        self.discovery.reset();
        self.catalog = Some(catalog);
    }

    fn library_ready(&mut self, catalog: Catalog) {
        let same_owner = self
            .catalog
            .as_ref()
            .is_some_and(|old| old.library.owner == catalog.library.owner);
        if same_owner {
            self.account.radio = self
                .account
                .radio
                .take()
                .and_then(|radio| radio.keep(|id| catalog.track_index(id).is_some()));
        } else if self.catalog.is_some() {
            self.leave_account();
        }
        let new_owner = self.listening_owner != catalog.library.owner;
        if new_owner {
            if let Some(Source::Account(account)) = &self.source {
                self.playlists.activate(account, &catalog.library.owner);
            }
            self.account.mix_draft = Default::default();
            self.play_reporter.cancel();
            self.play_reporter.new_play();
            self.flush_listening();
            self.listening_owner.clone_from(&catalog.library.owner);
            self.listening = listening::Listening::load(&self.listening_owner);
            if let Some(saved) = self.listening.queue.take() {
                self.queue.restore(saved, |id| {
                    catalog
                        .track_index(id)
                        .map(|index| catalog.track(index).clone())
                });
                self.settings.shuffle = self.queue.shuffled();
            }
        }
        let old = self.catalog.as_ref().filter(|_| same_owner);
        let refreshed = |page: &Page| refreshed_page(page, old, &catalog, &self.listening.mixes);
        let page = refreshed(&self.account.page).unwrap_or(match self.account.page {
            Page::Playlist(_) => Page::Playlists,
            _ => Page::Home,
        });
        // A refresh can also follow a playlist edit, so Back must survive it.
        let [history, forward] = [&self.account.history, &self.account.forward].map(|visits| {
            visits
                .iter()
                .filter(|_| same_owner)
                .filter_map(|visit| {
                    Some(Visit {
                        page: refreshed(&visit.page)?,
                        ..visit.clone()
                    })
                })
                .collect()
        });
        self.account.page = page;
        self.account.history = history;
        self.account.forward = forward;
        self.account.search = None;
        self.account.collection_rows = None;
        self.account.mix_rows = None;
        self.account.home_picks = None;
        self.account.browse.rows = None;
        self.account.browse.album_rows = None;
        for browser in &mut self.account.artist_browsers {
            browser.rows = None;
        }
        self.account.library_error = None;
        if self.catalog.is_some() {
            self.notify(format!(
                "Library updated: {}",
                catalog::count(catalog.library.tracks.len(), "song", "songs")
            ));
        }
        self.account.song_filter = Default::default();
        self.discovery.reset();
        if let Some(entry) = self.queue.current_entry()
            && let Some(index) = catalog.track_index(entry.track.id)
        {
            self.player
                .output
                .update_replay_gain(entry.uid, catalog.track(index).replay_gain);
        }
        self.catalog = Some(catalog);
        // The setting may have changed while the library was loading.
        self.resort();
    }

    /// The playback position to show, including a seek that is still on its way.
    fn position(&self) -> f64 {
        self.seeking.map_or_else(
            || self.player.output.snapshot().position,
            |(target, _)| target,
        )
    }

    pub fn notify(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    // ---- playback ---------------------------------------------------------

    fn request(&self, track: &Arc<Track>) -> Option<MediaRequest> {
        match self.source.as_ref()? {
            Source::Account(account) => {
                let catalog = self.catalog.as_ref()?;
                let library = &catalog.library;
                let track = catalog
                    .track_index(track.id)
                    .map_or_else(|| track.clone(), |index| catalog.track(index).clone());
                Some(MediaRequest::native(
                    account.clone(),
                    track,
                    &library.owner,
                    &library.expires,
                    self.settings.quality(),
                    library.premium,
                ))
            }
            #[cfg(debug_assertions)]
            Source::Fixture { http, audio } => MediaRequest::fixture(
                http.clone(),
                audio.clone()?,
                None,
                None,
                "wav",
                self.settings.quality(),
            )
            .ok(),
        }
    }

    fn follow_gapless(&mut self) {
        let snapshot = self.player.output.snapshot();
        if snapshot.gapless_transition
            && self
                .queue
                .current_entry()
                .is_some_and(|entry| entry.uid != snapshot.track_key)
            && self
                .queue
                .next_entry()
                .is_some_and(|entry| entry.uid == snapshot.track_key)
        {
            self.queue.advance(false);
            self.seeking = None;
            self.ending_handled = false;
            self.mark_listening();
        }
    }

    fn update_gapless(&self) {
        let next = (|| {
            if !self.settings.gapless
                || !self.account.ordered_album
                || self.seeking.is_some()
                || self.settings.shuffle
                || self.settings.repeat == Repeat::One
                || self.settings.quality() != Quality::Original
            {
                return None;
            }
            let (current, next) = (self.queue.current_entry()?, self.queue.next_entry()?);
            let catalog = self.catalog.as_ref()?;
            let same_album =
                catalog.album_slot(&current.track)? == catalog.album_slot(&next.track)?;
            let flac = |track: &Track| {
                matches!(
                    track.mime.split(';').next().unwrap_or(""),
                    "audio/flac" | "audio/x-flac"
                )
            };
            if current.up_next
                || next.up_next
                || !same_album
                || !flac(&current.track)
                || !flac(&next.track)
            {
                return None;
            }
            Some(NextTrack {
                from: current.uid,
                key: next.uid,
                request: self.request(&next.track)?,
                duration: (next.track.seconds > 0.0).then_some(next.track.seconds),
            })
        })();
        self.player.plan_successor(next);
    }

    fn start_current(&mut self) {
        self.play_reporter.new_play();
        self.play_current(0.0, false);
    }

    fn resume_current(&mut self, snapshot: &audio::Snapshot, paused: bool) {
        self.report_play(snapshot);
        self.play_reporter.restart_output();
        self.play_current(snapshot.position, paused);
    }

    fn play_current(&mut self, position: f64, paused: bool) {
        self.account.resume_after_album = None;
        self.ending_handled = false;
        self.seeking = None;
        let Some((uid, track)) = self.queue.current_entry().map(|e| (e.uid, e.track.clone()))
        else {
            self.player.stop();
            return;
        };
        if let now::SleepTimer::Album(album) = self.account.sleep_timer
            && self.playback_album(&track) != album
        {
            self.account.sleep_timer = now::SleepTimer::Off;
        }
        self.extend_radio();
        match self.request(&track) {
            Some(request) => {
                let duration = (track.seconds > 0.0).then_some(track.seconds);
                self.player
                    .play_track(uid, request, position, duration, paused);
            }
            None => {
                self.player.stop();
                self.notify("This track cannot be played right now");
            }
        }
    }

    fn tracks(&self, indices: &[usize]) -> Vec<Arc<Track>> {
        self.catalog.as_ref().map_or_else(Vec::new, |c| {
            indices.iter().map(|&i| c.track(i).clone()).collect()
        })
    }

    fn start_artist_radio(&mut self, role: ArtistRole, key: &str, albums: Vec<usize>) {
        let Some(catalog) = self.catalog.as_ref() else {
            return;
        };
        let Some(credits) = catalog
            .artist_by_key(key, role)
            .and_then(|a| a.credits(role))
        else {
            return;
        };
        let own: Vec<_> = credits
            .albums
            .iter()
            .copied()
            .filter(|&i| !catalog.albums[i].tracks.is_empty())
            .collect();
        if own.is_empty() || albums.is_empty() {
            return;
        }
        let seed = own[fastrand::usize(..own.len())];
        let pools = std::iter::once(seed)
            .chain(albums)
            .filter_map(|index| catalog.albums.get(index))
            .map(|album| self.tracks(&album.tracks))
            .collect();
        let Some(mut radio) = radio::Radio::new(pools) else {
            return;
        };
        self.settings.shuffle = false;
        self.account.ordered_album = false;
        self.queue_scroll.resume();
        self.now.queue_scroll.resume();
        self.queue.replace(radio.batch(), Some(0), false);
        self.account.radio = Some(radio);
        self.start_current();
        self.mark_listening();
    }

    fn extend_radio(&mut self) {
        if self.queue.current.is_none()
            || self.queue.next_entry().is_some()
            || matches!(self.account.sleep_timer, now::SleepTimer::Album(_))
        {
            return;
        }
        if let Some(radio) = &mut self.account.radio {
            self.queue.trim_played(100);
            self.queue.add(radio.batch(), false);
            self.mark_listening();
        }
    }

    fn playback_album(&self, track: &Track) -> u64 {
        self.catalog
            .as_ref()
            .and_then(|catalog| catalog.album_of(track))
            .map_or(track.album_id, |album| album.id)
    }

    fn set_sleep_timer(&mut self, choice: now::SleepChoice) {
        self.account.sleep_timer = match (choice, self.queue.current_entry()) {
            (now::SleepChoice::Off, _) | (_, None) => now::SleepTimer::Off,
            (now::SleepChoice::Album, Some(entry)) => {
                now::SleepTimer::Album(self.playback_album(&entry.track))
            }
            (now::SleepChoice::Minutes(minutes), Some(_)) => now::SleepTimer::Timed {
                minutes,
                at: Instant::now() + Duration::from_secs(u64::from(minutes) * 60),
            },
        };
    }

    fn next(&mut self, manual: bool) {
        let after_album = matches!(self.account.sleep_timer, now::SleepTimer::Album(_));
        if !manual {
            if let now::SleepTimer::Album(album) = self.account.sleep_timer
                && self
                    .queue
                    .next_entry()
                    .is_none_or(|next| self.playback_album(&next.track) != album)
            {
                self.account.sleep_timer = now::SleepTimer::Off;
                self.account.resume_after_album = self.queue.current_entry().map(|entry| entry.uid);
                self.player.output.pause(true);
                return;
            }
            if !after_album && self.settings.repeat == Repeat::One && self.queue.current.is_some() {
                return self.start_current();
            }
        } else if after_album && self.queue.next_entry().is_none() {
            self.account.sleep_timer = now::SleepTimer::Off;
        }
        self.extend_radio();
        match self
            .queue
            .advance(!after_album && self.settings.repeat != Repeat::Off)
        {
            Some(_) => self.start_current(),
            None => self.player.stop(),
        }
    }

    /// Goes on with the next song when iBroadcast cannot deliver this one.
    fn skip_unplayable(&mut self, snapshot: &audio::Snapshot) {
        if snapshot.listened >= unplayable::PLAYS {
            self.unplayable.reset();
        }
        let Some(entry) = self.queue.current_entry() else {
            return;
        };
        if self.ending_handled
            || entry.uid != snapshot.track_key
            || !matches!(snapshot.phase, Phase::Failed(_))
        {
            return;
        }
        let title = entry.track.title.clone();
        self.ending_handled = true;
        let more = self.settings.repeat != Repeat::One
            && (self.queue.next_entry().is_some()
                || self.account.radio.is_some()
                || self.settings.repeat == Repeat::All && self.queue.items.len() > 1);
        match self.unplayable.failed(snapshot, more) {
            unplayable::Next::Stay => {}
            unplayable::Next::Skip => {
                self.notify(format!("Skipped “{title}”, which cannot be played"));
                self.next(false);
                self.mark_listening();
            }
            unplayable::Next::GiveUp => {
                self.notify("Playback stopped after three songs that cannot be played");
            }
        }
    }

    fn previous(&mut self) {
        let position = self.player.output.snapshot().position;
        // Restart the track, or go back one when it has only just started.
        if position > 3.0 || self.queue.current == Some(0) || self.queue.previous().is_some() {
            self.start_current();
        }
    }

    fn toggle_play(&mut self) {
        let snapshot = self.player.output.snapshot();
        match snapshot.phase {
            Phase::Idle | Phase::Ended => {
                if let Some(uid) = self.account.resume_after_album.take()
                    && self
                        .queue
                        .current_entry()
                        .is_some_and(|entry| entry.uid == uid)
                    && (self.queue.next_entry().is_some() || self.account.radio.is_some())
                {
                    return self.next(true);
                }
                if self.queue.current.is_none() && !self.queue.is_empty() {
                    self.queue.jump(0);
                }
                if self.queue.current.is_some() {
                    self.start_current();
                }
            }
            Phase::Failed(_) => self.resume_current(&snapshot, false),
            _ => self.player.output.pause(!snapshot.paused),
        }
    }

    fn apply(&mut self, action: Action) {
        self.follow_gapless();
        if matches!(
            action,
            Action::Play { .. }
                | Action::Enqueue { .. }
                | Action::QueueJump(_)
                | Action::QueueRemove(_)
                | Action::QueueClear
                | Action::QueueMove { .. }
                | Action::Next
                | Action::Previous
                | Action::SetShuffle(_)
        ) {
            self.mark_listening();
        }
        if matches!(
            action,
            Action::Play { .. } | Action::QueueJump(_) | Action::Next | Action::Previous
        ) {
            self.unplayable.reset();
        }
        match action {
            // Dialogs do not fit in the mini player, and an open one would keep
            // its keyboard shortcuts from working.
            Action::ToggleMiniPlayer if self.mini.active() => self.mini.toggle(&self.ctx),
            Action::ToggleMiniPlayer if self.playlists.is_open() => {}
            Action::ToggleMiniPlayer => {
                self.settings_window.open = false;
                self.mini.toggle(&self.ctx);
            }
            Action::ToggleMiniOnTop => {
                let on_top = !self.mini.on_top;
                self.mini.set_on_top(&self.ctx, on_top);
            }
            Action::Go(page) => self.go(page),
            Action::Show(page) => self.show(page),
            Action::SaveMix(mix) => {
                if self.mixes_available() && mix.name_available(&self.listening.mixes) {
                    let page = Page::Mix(mix.name.clone());
                    self.listening.mixes.push(mix);
                    self.account.mix_draft = Default::default();
                    self.mark_listening();
                    self.flush_listening();
                    self.go(page);
                }
            }
            Action::RenameMix { from, to } => self.rename_mix(&from, &to),
            Action::DeleteMix(name) => self.delete_mix(&name),
            Action::Back => self.back(),
            Action::Forward => self.forward(),
            Action::Play {
                tracks,
                start,
                shuffle,
            } => {
                self.account.radio = None;
                if let Some(shuffle) = shuffle {
                    self.settings.shuffle = shuffle;
                }
                self.account.ordered_album = !self.settings.shuffle
                    && tracks.len() > 1
                    && self.catalog.as_ref().is_some_and(|catalog| {
                        catalog
                            .album_of(catalog.track(tracks[0]))
                            .is_some_and(|album| album.tracks == tracks)
                    });
                let tracks = self.tracks(&tracks);
                self.queue_scroll.resume();
                self.now.queue_scroll.resume();
                if self
                    .queue
                    .replace(tracks, start, self.settings.shuffle)
                    .is_some()
                {
                    self.start_current();
                }
            }
            Action::Enqueue { tracks, next } => {
                let n = tracks.len();
                let was_empty = self.queue.is_empty();
                if was_empty {
                    self.queue_scroll.resume();
                    self.now.queue_scroll.resume();
                }
                let tracks = self.tracks(&tracks);
                self.queue.add(tracks, next);
                if was_empty && self.queue.jump(0).is_some() {
                    self.start_current();
                } else {
                    let what = catalog::count(n, "song", "songs");
                    self.notify(if next {
                        format!("{what} will play next")
                    } else {
                        format!("Added {what} to the queue")
                    });
                }
            }
            Action::QueueJump(index) => {
                if self.queue.jump(index).is_some() {
                    self.start_current();
                }
            }
            Action::QueueRemove(rows) => {
                if let Removed::Current = self.queue.remove(&rows) {
                    if self.queue.current.is_some() {
                        self.start_current();
                    } else {
                        self.player.stop();
                    }
                }
            }
            Action::QueueClear => {
                self.account.radio = None;
                self.queue.clear_upcoming();
            }
            Action::QueueMove { from, to } => {
                self.queue.move_upcoming(from, to);
            }
            Action::StartArtistRadio { role, key, albums } => {
                self.start_artist_radio(role, &key, albums);
            }
            Action::StopArtistRadio => self.account.radio = None,
            Action::SetSleepTimer(choice) => self.set_sleep_timer(choice),
            Action::SetSound(settings) => {
                self.player.output.set_sound(&settings);
                self.settings.sound = settings;
            }
            Action::TogglePlay => self.toggle_play(),
            Action::RetryPlayback { key, from_start } => {
                let snapshot = self.player.output.snapshot();
                if snapshot.track_key == key
                    && views::playback_interruption(&snapshot).is_some()
                    && self
                        .queue
                        .current_entry()
                        .is_some_and(|entry| entry.uid == key)
                {
                    if from_start {
                        self.report_play(&snapshot);
                        self.play_reporter.restart_output();
                        self.play_current(0.0, false);
                    } else {
                        self.resume_current(&snapshot, false);
                    }
                }
            }
            Action::CopyPlaybackDetails => {
                let snapshot = self.player.output.snapshot();
                let track = self.queue.current_entry().map(|entry| &*entry.track);
                self.ctx
                    .copy_text(views::playback_details(&snapshot, track));
                self.notify("Playback details copied");
            }
            Action::Next => self.next(true),
            Action::Previous => self.previous(),
            Action::Seek(position) => {
                self.player.seek(position);
                self.seeking = Some((position, Instant::now()));
            }
            Action::SetShuffle(on) => {
                self.settings.shuffle = on;
                self.queue.set_shuffle(on);
            }
            Action::CycleRepeat => {
                self.settings.repeat = match self.settings.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
            }
            Action::SetQuality(quality) => {
                if quality != self.settings.quality() {
                    self.settings.quality = quality.value().into();
                    // Restart the current track at the same place in the new quality.
                    let snapshot = self.player.output.snapshot();
                    if matches!(
                        snapshot.phase,
                        Phase::Playing | Phase::Buffering | Phase::Recovering
                    ) {
                        self.resume_current(&snapshot, snapshot.paused);
                    }
                    self.notify(format!("Streaming quality: {}", quality_label(quality)));
                }
            }
            Action::OpenUpdates => self.settings_window.open(appearance::Section::About),
            Action::SetAutomaticUpdates(enabled) => self.settings.automatic_updates = enabled,
            Action::SetIgnoreThe(ignore) => self.set_ignore_the(ignore),
            Action::SetAlbumArtistsOnly(only) => {
                self.settings.album_artists_only = only;
                if matches!(self.account.page, Page::Artists(_)) {
                    self.account.page = Page::Artists(self.artist_role());
                }
            }
            Action::OpenPlaylistEdit(selection) => self.open_playlist_edit(selection),
            Action::PlaylistEdit(intent) => self.playlist_intent(intent),
            Action::OpenAccount => self.settings_window.open(appearance::Section::Account),
            Action::ToggleNowPlaying => {
                if self.now.lyrics_focused() {
                    self.now.close_lyrics_focus(&self.ctx);
                } else {
                    self.account.now_open = !self.account.now_open && !self.mini.active();
                }
            }
            Action::ToggleLyricsFocus => {
                if self.now.lyrics_focused() {
                    self.now.close_lyrics_focus(&self.ctx);
                } else if self.account.now_open
                    && self.settings.lyrics
                    && !self.mini.active()
                    && self.queue.current_entry().is_some()
                {
                    self.now.open_lyrics_focus(&self.ctx);
                }
            }
            Action::ToggleSidebar => self.settings.sidebar_hidden = !self.settings.sidebar_hidden,
            Action::SetLyrics(on) => {
                self.settings.lyrics = on;
                if on {
                    self.now.lyrics = None;
                }
            }
            Action::SetOutputDevice(name) => {
                self.settings.output_device = name;
                self.recover_output();
            }
            Action::FindLyrics(wide) => self.find_lyrics(wide),
            Action::OpenUpNext => {
                self.account.now_open = false;
                self.settings.queue_panel = true;
            }
            Action::AskSignOut => self.settings_window.open_sign_out(),
            Action::CheckUpdates => self.updates.check(&self.ctx),
            Action::DownloadUpdate => self.updates.prepare(&self.ctx),
            Action::InstallUpdate => {
                if self.playlists.saving() {
                    self.install_after_save = true;
                    self.notify("The update will install after the playlist save finishes");
                } else {
                    self.updates.install(&self.ctx);
                }
            }
            Action::OpenSettings => {
                self.settings_window.open(appearance::Section::Playback);
                self.ctx.request_repaint();
            }
            Action::Reload => {
                if self.loading.is_none() {
                    self.notify("Reloading the library…");
                }
                self.load_library(true);
            }
            Action::SignOut => self.sign_out(),
            Action::OpenDiscoverySettings => {
                self.settings_window.open(appearance::Section::Discovery)
            }
            Action::SetReportPlays(enabled) => {
                if let Some(Source::Account(_)) = self.source
                    && !self.listening_owner.is_empty()
                    && self.listening.report_plays != enabled
                {
                    let snapshot = self.player.output.snapshot();
                    self.play_reporter
                        .set_enabled(snapshot.track_key, snapshot.listened);
                    self.listening.report_plays = enabled;
                    self.mark_listening();
                }
            }
            Action::SetBackground(enabled) => {
                self.settings.background_info = enabled;
                self.discovery.reset();
            }
            Action::SetSharedGenresOnly(enabled) => {
                self.settings.shared_genres_only = enabled;
                self.discovery.reset();
            }
            Action::SaveLastFmKey(key) => {
                let result = discovery::save_key(&key);
                if result.is_ok() {
                    self.discovery.reset();
                }
                self.settings_window.lastfm_saved(result, key.is_empty());
            }
            Action::ToggleFavouriteArtist(key) => {
                let artists = &mut self.listening.artists;
                if let Some(index) = artists.iter().position(|a| a == &key) {
                    artists.remove(index);
                } else if artists.len() < 10_000 {
                    artists.push(key);
                }
                self.mark_listening();
            }
            Action::ToggleFavourite(album) => {
                let count = self.listening.albums.len();
                if let Some(catalog) = &self.catalog
                    && let Some(slot) = catalog.album_index.get(&album)
                {
                    self.listening
                        .albums
                        .retain(|id| catalog.album_index.get(id) != Some(slot));
                }
                if self.listening.albums.len() == count {
                    self.listening.toggle_album(album);
                }
                self.account.collection_rows = None;
                self.mark_listening();
            }
            Action::ToggleFavouriteTrack(track) => {
                self.listening.toggle_track(track);
                self.account.collection_rows = None;
                self.mark_listening();
            }
            Action::ToggleGapless => self.settings.gapless = !self.settings.gapless,
            Action::RecoverOutput => self.recover_output(),
            Action::ToggleQueuePanel => self.settings.queue_panel = !self.settings.queue_panel,
        }
        self.update_gapless();
    }

    fn report_play(&mut self, snapshot: &audio::Snapshot) {
        if !self.listening.report_plays {
            return;
        }
        let (Some(Source::Account(account)), Some(catalog), Some(entry), Some(first_audio)) = (
            &self.source,
            &self.catalog,
            self.queue.current_entry(),
            snapshot.first_audio,
        ) else {
            return;
        };
        if entry.uid != snapshot.track_key
            || self.listening_owner != catalog.library.owner
            || catalog.track_index(entry.track.id).is_none()
        {
            return;
        }
        let Some(played_at) = self
            .play_reporter
            .sample(entry.uid, snapshot.listened, first_audio)
        else {
            return;
        };
        let (account, owner, track) = (
            account.clone(),
            catalog.library.owner.clone(),
            entry.track.id,
        );
        let (stop, ctx, send, generation) = (
            self.play_reporter.stop.clone(),
            self.ctx.clone(),
            self.send.clone(),
            self.generation,
        );
        thread::spawn(move || {
            let result = account.record_play(&stop, &owner, track, played_at);
            let _ = send.send((generation, Message::PlayReported(stop, result)));
            ctx.request_repaint();
        });
    }

    /// Remembers that the album of a song was heard, and how far.
    fn record_album(&mut self, track: u64) {
        let Some(catalog) = &self.catalog else { return };
        let album = catalog
            .track_index(track)
            .and_then(|index| catalog.album_of(catalog.track(index)));
        if let Some(album) = album {
            let songs: Vec<_> = album
                .tracks
                .iter()
                .map(|&index| catalog.track(index).id)
                .collect();
            let next = self.queue.next_entry().map(|entry| entry.track.id);
            let step = listening::Step::of(track, &songs, next);
            self.listening
                .heard_album(album.id, listening::today(), step);
        }
    }

    fn mark_listening(&mut self) {
        if !self.listening_owner.is_empty() {
            self.listening_dirty.get_or_insert_with(Instant::now);
            self.ctx.request_repaint_after(Duration::from_millis(700));
        }
    }

    fn flush_listening(&mut self) {
        if self.listening_dirty.take().is_some() && !self.listening_owner.is_empty() {
            self.listening.queue = self.queue.saved();
            self.listening_writer
                .save(&self.listening_owner, self.listening.clone());
        }
    }

    fn recover_output(&mut self) {
        let snapshot = self.player.output.snapshot();
        self.devices = audio::output_devices();
        match Output::device_named(self.settings.output_device.as_deref()) {
            Ok((output, stream)) => match Player::new(output) {
                Ok(player) => {
                    player.output.set_volume(self.settings.gain());
                    player.output.set_sound(&self.settings.sound);
                    self.player.stop();
                    let old = std::mem::replace(&mut self.player, player);
                    thread::spawn(move || drop(old));
                    self._stream = Some(stream);
                    self.audio_error = None;
                    if self.queue.current_entry().is_some() && snapshot.phase != Phase::Idle {
                        self.resume_current(&snapshot, true);
                    }
                }
                Err(error) => self.audio_error = Some(error.to_string()),
            },
            Err(error) => {
                self.audio_error = Some(format!("No audio output is available ({error})"))
            }
        }
    }

    fn handle_media(&mut self) {
        let events: Vec<_> = self
            .media
            .as_ref()
            .map(|m| m.events.try_iter().collect())
            .unwrap_or_default();
        for event in events {
            use souvlaki::{MediaControlEvent as E, SeekDirection};
            let state = self.player.output.snapshot();
            let seek = |direction, seconds: f64| {
                Action::Seek(
                    (state.position
                        + if matches!(direction, SeekDirection::Forward) {
                            seconds
                        } else {
                            -seconds
                        })
                    .max(0.0),
                )
            };
            match event {
                E::Toggle => self.apply(Action::TogglePlay),
                E::Play
                    if state.paused
                        || matches!(state.phase, Phase::Idle | Phase::Ended | Phase::Failed(_)) =>
                {
                    self.apply(Action::TogglePlay)
                }
                E::Pause => self.player.output.pause(true),
                E::Next => self.apply(Action::Next),
                E::Previous => self.apply(Action::Previous),
                E::Stop => self.player.stop(),
                E::Seek(direction) => self.apply(seek(direction, 10.0)),
                E::SeekBy(direction, offset) => self.apply(seek(direction, offset.as_secs_f64())),
                E::SetPosition(position) => self.apply(Action::Seek(position.0.as_secs_f64())),
                E::Raise => self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus),
                E::SetVolume(gain) if gain.is_finite() => {
                    self.settings.volume = gain.clamp(0.0, 1.0).sqrt() as f32;
                    self.settings.muted = false;
                    #[cfg(target_os = "linux")]
                    if let Some(media) = self.media.as_mut() {
                        media.volume(gain.clamp(0.0, 1.0));
                    }
                }
                _ => {}
            }
        }
    }

    /// Brings the window forward when Lite is started again.
    fn answer_show_requests(&mut self, ctx: &egui::Context) {
        // A window that is closing leaves the request to the new copy.
        if ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        while let Ok(request) = self.show_requests.try_recv() {
            #[cfg(target_os = "macos")]
            menu::unhide_app();
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            self.coming_forward = Some(Instant::now() + Duration::from_secs(1));
            request.confirm();
        }
        // A minimized window cannot take the focus until the system restored it.
        if let Some(until) = self.coming_forward {
            if ctx.input(|i| i.viewport().focused == Some(true)) {
                self.coming_forward = None;
            } else if Instant::now() < until {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.request_repaint_after(Duration::from_millis(100));
            } else {
                // Wayland does not let an app raise its own window.
                self.coming_forward = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                    egui::UserAttentionType::Informational,
                ));
            }
        }
    }

    /// Opens a page from the sidebar and starts a new history there.
    fn rename_mix(&mut self, from: &str, to: &str) {
        let Ok(to) = mixes::new_name(to, from, &self.listening.mixes) else {
            return;
        };
        let Some(mix) = self.listening.mixes.iter_mut().find(|m| m.name == from) else {
            return;
        };
        mix.name.clone_from(&to);
        let (old, new) = (Page::Mix(from.into()), Page::Mix(to));
        let account = &mut self.account;
        for page in std::iter::once(&mut account.page)
            .chain(account.history.iter_mut().map(|visit| &mut visit.page))
            .chain(account.forward.iter_mut().map(|visit| &mut visit.page))
        {
            if *page == old {
                page.clone_from(&new);
            }
        }
        self.mark_listening();
        self.flush_listening();
    }

    fn delete_mix(&mut self, name: &str) {
        self.listening.mixes.retain(|mix| mix.name != name);
        let gone = Page::Mix(name.into());
        self.account.history.retain(|visit| visit.page != gone);
        if self.account.page == gone {
            if self.account.history.is_empty() {
                self.show(Page::Home);
            } else {
                self.back();
            }
        }
        self.account.forward.retain(|visit| visit.page != gone);
        self.mark_listening();
        self.flush_listening();
        self.notify(format!("Deleted “{name}”"));
    }

    fn mixes_available(&self) -> bool {
        self.fixture
            || (!self.listening_owner.is_empty()
                && self
                    .catalog
                    .as_ref()
                    .is_some_and(|catalog| catalog.library.owner == self.listening_owner))
    }

    pub fn show(&mut self, page: Page) {
        self.account.mix_rows = None;
        self.account.mix_edit = None;
        self.now.close_lyrics_focus(&self.ctx);
        self.account.now_open = false;
        if self.account.page == Page::Search {
            self.account.query.clear();
        }
        self.discovery.leave();
        self.leave_picked(&page);
        self.account.page = page;
        self.account.history.clear();
        self.account.forward.clear();
    }

    pub fn go(&mut self, page: Page) {
        self.now.close_lyrics_focus(&self.ctx);
        let now_open = std::mem::take(&mut self.account.now_open);
        if page == self.account.page && !now_open {
            return;
        }
        self.account.mix_rows = None;
        self.account.mix_edit = None;
        self.discovery.leave();
        let visit = self.visit(self.account.page.clone(), now_open);
        remember(&mut self.account.history, visit);
        self.leave_picked(&page);
        self.account.page = page;
        self.account.forward.clear();
    }

    /// What stays picked when `page` opens. Rows of the Queue page are known by
    /// another number than songs elsewhere.
    fn leave_picked(&mut self, page: &Page) {
        if self.account.page == Page::Queue || *page == Page::Queue {
            self.account.picked.clear();
        } else {
            self.account.picked.leave();
        }
    }

    /// `page` as it is left now, so Back or Forward can show it the same way.
    fn visit(&self, page: Page, now_open: bool) -> Visit {
        let search = (page == Page::Search).then(|| {
            (
                self.account.query.clone(),
                self.account.search_tab,
                self.account.search_shown,
            )
        });
        let album_sort = match &page {
            Page::Albums | Page::BrowseAlbums(_) => {
                Some((self.settings.album_sort, self.settings.album_sort_reversed))
            }
            Page::Artist(..) => Some((
                self.settings.discography_sort,
                self.settings.discography_reversed,
            )),
            _ => None,
        };
        Visit {
            page,
            now_open,
            picked: self.account.picked.clone(),
            search,
            album_sort,
        }
    }

    fn restore(&mut self, visit: Visit) {
        self.account.mix_rows = None;
        self.account.mix_edit = None;
        self.discovery.leave();
        if self.account.page == Page::Search {
            self.account.query.clear();
        }
        if let Some((query, tab, shown)) = visit.search {
            self.account.query = query;
            let query = self.account.query.trim();
            if self.account.search.as_ref().is_none_or(|(q, _)| q != query)
                && let Some(catalog) = &self.catalog
            {
                self.account.search = Some((query.to_owned(), Arc::new(catalog.search(query))));
            }
            self.account.search_tab = tab;
            self.account.search_shown = shown;
        }
        if let Some((sort, reversed)) = visit.album_sort {
            if matches!(visit.page, Page::Artist(..)) {
                self.settings.discography_sort = sort;
                self.settings.discography_reversed = reversed;
            } else {
                self.settings.album_sort = sort;
                self.settings.album_sort_reversed = reversed;
            }
        }
        self.account.now_open = visit.now_open;
        self.account.picked = visit.picked;
        self.account.page = visit.page;
    }

    pub fn back(&mut self) {
        if self.now.lyrics_focused() {
            self.now.close_lyrics_focus(&self.ctx);
            return;
        }
        if std::mem::take(&mut self.account.now_open) {
            return;
        }
        if let Some(visit) = self.account.history.pop() {
            // Clearing the search field goes back as well: an empty search
            // is nothing to return to.
            let left = (self.account.page != Page::Search || !self.account.query.trim().is_empty())
                .then(|| self.visit(self.account.page.clone(), false));
            self.restore(visit);
            if let Some(left) = left {
                remember(&mut self.account.forward, left);
            }
        }
    }

    pub fn forward(&mut self) {
        if self.now.lyrics_focused() {
            return;
        }
        if let Some(visit) = self.account.forward.pop() {
            let now_open = std::mem::take(&mut self.account.now_open);
            let left = self.visit(self.account.page.clone(), now_open);
            self.restore(visit);
            remember(&mut self.account.history, left);
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let mut actions = Vec::new();
        let typing = ctx.egui_wants_keyboard_input();
        let focused = ctx.memory(|memory| memory.focused().is_some());
        // An open menu closes on Escape by itself.
        let menu_open = egui::Popup::is_any_open(ctx);
        ctx.input_mut(|input| {
            let command = egui::Modifiers::COMMAND;
            if self.now.lyrics_focused() {
                if input.consume_key(egui::Modifiers::NONE, Key::Escape)
                    || input.consume_key(command, Key::L)
                {
                    actions.push(Action::ToggleLyricsFocus);
                    return;
                }
            } else {
                if input.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::M) {
                    actions.push(Action::ToggleMiniPlayer);
                }
                if search_shortcut(input) {
                    if self.mini.active() {
                        actions.push(Action::ToggleMiniPlayer);
                    }
                    self.search_focus = true;
                }
                if !self.mini.active() && input.consume_key(command, Key::U) {
                    actions.push(Action::ToggleQueuePanel);
                }
                if !self.mini.active() && input.consume_key(command, Key::L) {
                    actions.push(Action::ToggleNowPlaying);
                }
                if !self.mini.active() && input.consume_key(command | egui::Modifiers::ALT, Key::S)
                {
                    actions.push(Action::ToggleSidebar);
                }
                if input.consume_key(command, Key::Comma) {
                    if self.mini.active() {
                        actions.push(Action::ToggleMiniPlayer);
                    }
                    actions.push(Action::OpenSettings);
                }
                if !self.mini.active() && input.pointer.button_pressed(egui::PointerButton::Extra1)
                {
                    actions.push(Action::Back);
                }
                if !self.mini.active() && input.pointer.button_pressed(egui::PointerButton::Extra2)
                {
                    actions.push(Action::Forward);
                }
            }
            if !self.mini.active()
                && let Some(action) = history_key(input, typing)
            {
                actions.push(action);
            }
            if typing {
                return;
            }
            // With a control focused from the keyboard, Space presses it and
            // the plain arrows move focus; otherwise they play and seek.
            if !focused && input.consume_key(egui::Modifiers::NONE, Key::Space) {
                actions.push(Action::TogglePlay);
            }
            if input.consume_key(command, Key::ArrowRight) {
                actions.push(Action::Next);
            }
            if input.consume_key(command, Key::ArrowLeft) {
                actions.push(Action::Previous);
            }
            let position = self.position();
            if !focused && input.consume_key(egui::Modifiers::NONE, Key::ArrowRight) {
                actions.push(Action::Seek(position + 10.0));
            }
            if !focused && input.consume_key(egui::Modifiers::NONE, Key::ArrowLeft) {
                actions.push(Action::Seek((position - 10.0).max(0.0)));
            }
            if input.consume_key(command, Key::ArrowUp) {
                self.nudge_volume(true);
            }
            if input.consume_key(command, Key::ArrowDown) {
                self.nudge_volume(false);
            }
            if !menu_open && input.consume_key(egui::Modifiers::NONE, Key::Escape) {
                if self.mini.active() {
                    actions.push(Action::ToggleMiniPlayer);
                } else if self.account.now_open {
                    actions.push(Action::ToggleNowPlaying);
                } else if self.queue_overlay {
                    // Up next covers the page on a narrow window: close it first.
                    actions.push(Action::ToggleQueuePanel);
                } else if self.account.picked.several().is_some() {
                    self.account.picked.clear();
                } else {
                    actions.push(Action::Back);
                }
            }
            if input.consume_key(command, Key::A) {
                self.account.picked.pick_all();
            }
            if input.consume_key(command, Key::R) {
                actions.push(Action::Reload);
            }
        });
        actions
    }

    /// One step of the volume shortcuts; turning it up also unmutes.
    fn nudge_volume(&mut self, up: bool) {
        if up {
            self.settings.volume = (self.settings.volume + 0.05).min(1.0);
            self.settings.muted = false;
        } else {
            self.settings.volume = (self.settings.volume - 0.05).max(0.0);
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.play_reporter.cancel();
        self.flush_listening();
        if let Some(stop) = self.loading.take() {
            stop.cancel();
        }
        if let Stage::SignIn { stop, .. } = &self.stage {
            stop.cancel();
        }
        self.session.close();
    }
}

impl eframe::App for App {
    #[cfg(target_os = "macos")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(bar) = &mut self.menu_bar {
            bar.input(raw_input);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Reduce motion set to System follows the Mac's setting, also when it
        // changes while Lite runs; asking once a second is plenty.
        if self
            .motion_checked
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(1))
        {
            self.motion_checked = Some(Instant::now());
            self.appearance.apply_motion(ctx);
        }
        if self
            .updates
            .poll(ctx, self.settings.automatic_updates && !self.fixture)
        {
            self.restart.store(true, Ordering::Release);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if self.updates.quit_download.is_cancelled()
            && self.updates.phase != updates::Phase::Downloading
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if ctx.input(|i| i.viewport().close_requested()) {
            if self.updates.phase == updates::Phase::Downloading {
                self.updates.quit_download.cancel();
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else if self.updates.phase == updates::Phase::Installing {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        self.answer_show_requests(ctx);
        while let Ok((generation, message)) = self.receive.try_recv() {
            self.handle(generation, message);
        }
        if self.install_after_save && !self.playlists.saving() {
            self.install_after_save = false;
            self.updates.install(ctx);
        }
        if !self.media_attempted && matches!(self.stage, Stage::Ready) {
            #[cfg(debug_assertions)]
            if matches!(self.source, Some(Source::Fixture { .. })) {
                self.media_attempted = true;
            }
        }
        if !self.media_attempted && matches!(self.stage, Stage::Ready) {
            self.media = media::Media::new(_frame, ctx.clone());
            self.media_attempted = true;
        }
        self.follow_gapless();
        self.handle_media();
        self.update_gapless();
        if let Some(since) = self.listening_dirty {
            let left = Duration::from_millis(700).saturating_sub(since.elapsed());
            if left.is_zero() {
                self.flush_listening();
            } else {
                ctx.request_repaint_after(left);
            }
        }
        if let now::SleepTimer::Timed { at, .. } = self.account.sleep_timer {
            let left = at.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.account.sleep_timer = now::SleepTimer::Off;
                self.player.output.pause(true);
            } else {
                ctx.request_repaint_after(left);
            }
        }
        let snapshot = self.player.output.snapshot();
        theme::set_playback_levels(
            ctx,
            (snapshot.phase == Phase::Playing && !snapshot.paused)
                .then_some(snapshot.playback_levels),
        );
        if snapshot.device_error && self.audio_error.is_none() {
            self.audio_error = Some("The audio output changed or became unavailable".into());
        }
        self.report_play(&snapshot);
        if snapshot.listened >= 10.0
            && let Some(id) = self
                .queue
                .current_entry()
                .filter(|entry| entry.uid == snapshot.track_key)
                .map(|entry| entry.track.id)
            && self.listening.record(id)
        {
            self.mark_listening();
            self.account.collection_rows = None;
            self.record_album(id);
        }
        if let Some(media) = &mut self.media {
            let entry = self.queue.current_entry();
            let art = entry.and_then(|entry| {
                self.catalog.as_ref().and_then(|catalog| {
                    catalog
                        .album_of(&entry.track)
                        .and_then(|album| catalog.library.artwork_url(album.artwork, 300))
                })
            });
            media.update(entry, &snapshot, art);
        }
        if snapshot.phase == Phase::Ended && !snapshot.paused && !self.ending_handled {
            self.ending_handled = true;
            self.unplayable.reset();
            self.next(false);
            self.mark_listening();
        }
        self.skip_unplayable(&snapshot);
        if let Some((target, at)) = self.seeking
            && (at.elapsed() > Duration::from_secs(4)
                || snapshot.note.is_some()
                || matches!(snapshot.phase, Phase::Playing if (snapshot.position - target).abs() < 1.5)
                || matches!(snapshot.phase, Phase::Failed(_) | Phase::Idle))
        {
            self.seeking = None;
        }
        let title = match self.queue.current_entry() {
            Some(entry) if snapshot.phase != Phase::Idle => format!(
                "{} · {}",
                entry.track.title,
                catalog::artist_label(&entry.track.artist)
            ),
            _ => APP_NAME.to_owned(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        self.player.output.set_volume(self.settings.gain());
        match snapshot.phase {
            Phase::Buffering | Phase::Recovering => {
                ctx.request_repaint_after(Duration::from_millis(100))
            }
            Phase::Playing if !snapshot.paused => {
                ctx.request_repaint_after(Duration::from_millis(100))
            }
            Phase::Playing => ctx.request_repaint_after(Duration::from_millis(500)),
            _ => {}
        }
        if let Some((_, at)) = &self.toast {
            let left = Duration::from_secs(4).saturating_sub(at.elapsed());
            if left.is_zero() {
                self.toast = None;
            } else {
                ctx.request_repaint_after(left);
            }
        }
        if let Stage::SignIn { busy: true, .. } = self.stage {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        // Here rather than in `ui`, which does not run while the window is
        // minimized or covered: Pause and Next in the menu bar still answer.
        #[cfg(target_os = "macos")]
        {
            let mut actions = Vec::new();
            self.menu_actions(&mut actions);
            for action in actions {
                self.apply(action);
            }
            self.show_menu_bar();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        let colors = theme::colors(&ctx);
        self.mini.update(&ctx);
        self.art.begin_frame();
        if let Stage::SignIn { .. } = self.stage {
            if let Some(action) = self.sign_in(ui) {
                match action {
                    SignInAction::Start => self.connect(),
                    SignInAction::Settings => {
                        self.settings_window.open(appearance::Section::Appearance)
                    }
                    SignInAction::Reset => {
                        self.session.close();
                        if let Err(error) = logout(self.client_id.clone()) {
                            self.notify(error.to_string());
                        }
                        self.connect();
                    }
                    SignInAction::Cancel => {
                        self.session.close();
                        self.generation = self.generation.wrapping_add(1);
                        if let Stage::SignIn {
                            stop, busy, code, ..
                        } = &mut self.stage
                        {
                            stop.cancel();
                            *busy = false;
                            *code = None;
                        }
                    }
                }
            }
            let mut actions = Vec::new();
            self.show_settings(&ctx, &mut actions);
            for action in actions {
                self.apply(action);
            }
            return;
        }
        let fullscreen = ctx.input(|input| input.viewport().fullscreen);
        if self.now.observe_fullscreen(fullscreen) {
            // An OS fullscreen exit and its Escape key can arrive in the same frame.
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Escape));
        }
        self.account.picked.next_frame();
        let mut actions = if self.settings_window.open || self.playlists.is_open() {
            Vec::new()
        } else {
            self.keyboard(&ctx)
        };
        // A full-screen window has no title bar to keep clear of.
        let top = if fullscreen == Some(true) {
            0
        } else {
            TITLE_BAR
        };
        if self.now.lyrics_focused() {
            egui::CentralPanel::default()
                .frame(theme::panel(
                    colors.bg,
                    Margin {
                        left: 28,
                        right: 28,
                        top: top + 16,
                        bottom: 18,
                    },
                ))
                .show(ui, |ui| {
                    self.playback_recovery(ui, &mut actions);
                    self.fullscreen_lyrics(ui, &mut actions);
                });
            self.toast(&ctx);
            for action in actions {
                self.apply(action);
            }
            return;
        }
        if self.mini.active() {
            egui::CentralPanel::default()
                .frame(theme::panel(
                    colors.bar,
                    Margin {
                        left: 14,
                        right: 12,
                        top: 8 + top,
                        bottom: 10,
                    },
                ))
                .show(ui, |ui| self.compact_player(ui, &mut actions));
            self.toast(&ctx);
            for action in actions {
                self.apply(action);
            }
            return;
        }
        egui::Panel::bottom("now-playing")
            .exact_size(86.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(theme::panel(colors.bar, Margin::symmetric(16, 10)))
            .show(ui, |ui| self.now_playing(ui, &mut actions));
        if !self.settings.sidebar_hidden {
            egui::Panel::left("sidebar")
                .default_size(236.0)
                .size_range(204.0..=380.0)
                .resizable(true)
                .show_separator_line(false)
                .frame(theme::panel(
                    colors.sidebar,
                    Margin {
                        left: 12,
                        right: 12,
                        top: 14 + top,
                        bottom: 8,
                    },
                ))
                .show(ui, |ui| self.sidebar(ui, &mut actions));
        }
        // Up next sits beside the page while the page keeps a useful width,
        // and covers the page's right side on a narrow window.
        let queue_frame = theme::panel(
            colors.sidebar,
            Margin {
                left: 14,
                right: 14,
                top: 14 + top,
                bottom: 14,
            },
        );
        let show_queue =
            self.settings.queue_panel && self.account.page != Page::Queue && !self.account.now_open;
        let docked = show_queue && ui.available_width() >= QUEUE_WIDTH + 640.0;
        self.queue_overlay = show_queue && !docked;
        if docked {
            egui::Panel::right("queue-preview")
                .default_size(QUEUE_WIDTH)
                .size_range(280.0..=440.0)
                .resizable(true)
                .frame(queue_frame)
                .show(ui, |ui| self.queue_preview(ui, &mut actions));
        }
        // The toolbar runs across the page, beside the sidebar; with the
        // sidebar hidden on macOS it starts after the window buttons.
        let background = if self.account.now_open {
            self.now_tint()
        } else {
            colors.bg
        };
        let lights = cfg!(target_os = "macos") && self.settings.sidebar_hidden && top > 0;
        egui::Panel::top("toolbar")
            .exact_size(if self.settings.sidebar_hidden {
                views::TOOLBAR_WITH_SEARCH
            } else {
                views::TOOLBAR
            })
            .resizable(false)
            .show_separator_line(false)
            .frame(theme::panel(
                background,
                Margin {
                    left: if lights {
                        views::WINDOW_BUTTONS as i8
                    } else {
                        views::TOOLBAR_START as i8
                    },
                    right: 18,
                    top: 0,
                    bottom: 0,
                },
            ))
            .show(ui, |ui| self.toolbar(ui, &mut actions));
        let page = if self.account.now_open {
            egui::CentralPanel::default()
                .frame(theme::panel(
                    background,
                    Margin {
                        left: 32,
                        right: 32,
                        top: 10,
                        bottom: 24,
                    },
                ))
                .show(ui, |ui| {
                    self.playback_recovery(ui, &mut actions);
                    self.now_view(ui, &mut actions);
                })
        } else {
            egui::CentralPanel::default()
                .frame(theme::panel(
                    colors.bg,
                    Margin {
                        left: views::PAGE_GUTTER as i8,
                        right: 18,
                        top: 10,
                        bottom: 0,
                    },
                ))
                .show(ui, |ui| {
                    self.playback_recovery(ui, &mut actions);
                    self.main(ui, &mut actions);
                })
        }
        .response
        .rect;
        if self.queue_overlay {
            let width = QUEUE_WIDTH.min(page.width() - 24.0).max(240.0);
            let rect =
                egui::Rect::from_min_max(egui::pos2(page.right() - width, page.top()), page.max);
            egui::Area::new(egui::Id::unique("queue-overlay"))
                .order(egui::Order::Middle)
                .fixed_pos(rect.min)
                .show(&ctx, |ui| {
                    queue_frame
                        .shadow(egui::Shadow {
                            offset: [-6, 0],
                            blur: 24,
                            spread: 0,
                            color: egui::Color32::from_black_alpha(90),
                        })
                        .show(ui, |ui| {
                            let margin = queue_frame.total_margin().sum();
                            ui.set_min_size(rect.size() - margin);
                            ui.set_max_size(rect.size() - margin);
                            self.queue_preview(ui, &mut actions);
                        });
                });
        }
        if self.account.picked.changed() {
            ctx.request_repaint();
        }
        self.toast(&ctx);
        self.show_settings(&ctx, &mut actions);
        if let Some(catalog) = &self.catalog {
            self.playlists
                .show(&ctx, catalog, self.loading.is_some(), &mut actions);
        }
        for action in actions {
            self.apply(action);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        mini::store_window(
            storage,
            self.mini.library_window,
            self.now.lyrics_fullscreen(),
        );
        eframe::set_value(storage, "mini-on-top", &self.mini.on_top);
        eframe::set_value(storage, "update-cache", &self.updates.cache);
        eframe::set_value(storage, "settings", &self.settings);
        eframe::set_value(storage, "appearance", &self.appearance);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
}

enum SignInAction {
    Start,
    Settings,
    Cancel,
    Reset,
}

impl App {
    /// Which artists the Artists page lists.
    pub(super) fn artist_role(&self) -> ArtistRole {
        if self.settings.album_artists_only {
            ArtistRole::Album
        } else {
            ArtistRole::Track
        }
    }

    fn show_settings(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        // The list of outputs is read when Settings opens.
        if self.settings_window.open && !self.settings_shown {
            self.devices = audio::output_devices();
        }
        self.settings_shown = self.settings_window.open;
        let state = appearance::SettingsState {
            updates: Some(&self.updates),
            automatic_updates: self.settings.automatic_updates,
            ignore_the: self.settings.ignore_the,
            quality: self.settings.quality(),
            premium: self
                .catalog
                .as_ref()
                .is_some_and(|catalog| catalog.library.premium),
            gapless: self.settings.gapless,
            report_plays: self.listening.report_plays,
            can_report_plays: matches!(self.source, Some(Source::Account(_)))
                && !self.listening_owner.is_empty(),
            background_info: self.settings.background_info,
            shared_genres_only: self.settings.shared_genres_only,
            lyrics: self.settings.lyrics,
            signed_in: self.source.is_some(),
            playlist_edits: self.playlists.enabled(),
            loading: self.loading.is_some(),
            library_error: self.account.library_error.as_ref(),
            library: self.catalog.as_ref().map(|catalog| {
                [
                    catalog.library.tracks.len(),
                    catalog.albums.len(),
                    catalog.playlist_count,
                ]
            }),
            output: self.player.output.device_name.as_deref(),
            audio_error: self.audio_error.as_deref(),
            devices: &self.devices,
            chosen_output: self.settings.output_device.as_deref(),
        };
        self.settings_window
            .show(ctx, &mut self.appearance, state, actions);
    }

    fn show_ibroadcast_badge(&self, ui: &mut egui::Ui, width: f32) {
        if let Some(badge) = &self.ibroadcast_badge {
            let size = badge.size_vec2();
            let image = egui::Image::new(badge)
                .fit_to_exact_size(egui::vec2(width, width * size.y / size.x))
                .alt_text("Powered by iBroadcast");
            if ui.visuals().dark_mode {
                ui.add(image);
            } else {
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(16, 20, 30))
                    .inner_margin(2)
                    .corner_radius(4)
                    .show(ui, |ui| ui.add(image));
            }
        }
    }

    fn sign_in(&mut self, ui: &mut egui::Ui) -> Option<SignInAction> {
        let colors = theme::colors(ui.ctx());
        let Stage::SignIn {
            code, error, busy, ..
        } = &self.stage
        else {
            return None;
        };
        let mut action = None;
        egui::CentralPanel::default()
            .frame(theme::panel(colors.bg, 0))
            .show(ui, |ui| {
                let card = egui::vec2(420.0, 458.0);
                let rect = egui::Rect::from_center_size(ui.max_rect().center(), card);
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    egui::Frame::new()
                        .fill(colors.surface)
                        .corner_radius(14)
                        .inner_margin(28)
                        .stroke(egui::Stroke::new(1.0, colors.line))
                        .show(ui, |ui| {
                            ui.set_width(card.x - 56.0);
                            ui.vertical_centered(|ui| {
                                theme::brand_mark(ui, 64.0, colors);
                                ui.add_space(6.0);
                                ui.label(RichText::new(APP_NAME).font(theme::strong(theme::Size::HEADING)).color(colors.text));
                                ui.label(RichText::new("An independent player for your iBroadcast library").color(colors.muted));
                                ui.add_space(4.0);
                                self.show_ibroadcast_badge(ui, 128.0);
                                ui.add_space(18.0);
                                match (code, busy) {
                                    (Some((uri, user_code)), true) => {
                                        ui.label(RichText::new("Approve Tagcast Lite in iBroadcast. Confirm this code, or enter it if asked.").color(colors.muted));
                                        ui.add_space(6.0);
                                        ui.label(RichText::new(user_code).font(theme::strong(theme::Size::DISPLAY)).color(colors.play));
                                        ui.add_space(12.0);
                                        ui.horizontal(|ui| {
                                            let width = 2.0 * 150.0 + 8.0;
                                            ui.add_space((ui.available_width() - width).max(0.0) / 2.0);
                                            if theme::pill(ui, None, "Open iBroadcast", true).clicked() {
                                                ui.ctx().open_url(egui::OpenUrl::new_tab(uri));
                                            }
                                            if theme::pill(ui, None, "Copy code", false).clicked() {
                                                ui.ctx().copy_text(user_code.clone());
                                            }
                                        });
                                        ui.add_space(14.0);
                                        ui.horizontal(|ui| {
                                            ui.add_space((ui.available_width() - 190.0).max(0.0) / 2.0);
                                            ui.spinner();
                                            ui.label(RichText::new("Waiting for approval…").color(colors.muted));
                                        });
                                        ui.add_space(6.0);
                                        if ui.link("Cancel").clicked() {
                                            action = Some(SignInAction::Cancel);
                                        }
                                    }
                                    (None, true) => {
                                        ui.add_space(30.0);
                                        ui.spinner();
                                        ui.label(RichText::new("Connecting to iBroadcast…").color(colors.muted));
                                    }
                                    (_, false) => {
                                        if let Some(error) = error {
                                            let error = error.to_string();
                                            ui.label(RichText::new(error).color(colors.error));
                                            ui.add_space(10.0);
                                        } else {
                                            ui.label(RichText::new("Sign in to browse your library and add songs to playlists.").color(colors.muted));
                                            ui.add_space(10.0);
                                        }
                                        if theme::pill(ui, None, "Sign in with iBroadcast", true).clicked() {
                                            action = Some(SignInAction::Start);
                                        }
                                        // A stored sign-in that cannot be used; a network problem needs no reset.
                                        if error.as_ref().is_some_and(|e| !e.temporary()) {
                                            ui.add_space(8.0);
                                            if ui.link(RichText::new("Forget the stored sign-in and start over").color(colors.muted)).clicked() {
                                                action = Some(SignInAction::Reset);
                                            }
                                        }
                                    }
                                }
                                ui.add_space(4.0);
                                if ui.link("Appearance settings").clicked() {
                                    action = Some(SignInAction::Settings);
                                }
                            });
                        });
                });
            });
        action
    }

    fn toast(&mut self, ctx: &egui::Context) {
        let colors = theme::colors(ctx);
        let Some((text, at)) = &self.toast else {
            return;
        };
        // The last 0.4 seconds fade it out, unless motion is reduced.
        let fade = if theme::reduced_motion(ctx) {
            1.0
        } else {
            (4.0 - at.elapsed().as_secs_f32()).clamp(0.0, 0.4) / 0.4
        };
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("toast"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, [-18.0, -(86.0 + 18.0)])
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_max_width(screen.width() * 0.4);
                egui::Frame::new()
                    .fill(colors.surface_hi.gamma_multiply(fade))
                    .corner_radius(10)
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.label(RichText::new(text).color(colors.text.gamma_multiply(fade)));
                    });
            });
    }
}
