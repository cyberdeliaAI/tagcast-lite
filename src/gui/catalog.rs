//! Albums, artists and sort orders derived from the iBroadcast library.

use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use tagcast_player::account::{
    Library, SEARCH_PART, Track, fold, playlist_edit::PlaylistChanges, sort_key,
};

use super::grid::SectionKey;

pub struct Album {
    pub id: u64,
    pub name: String,
    pub artist: String,
    pub year: u32,
    pub artwork: u64,
    pub tracks: Vec<usize>,
    pub discs: Vec<DiscSection>,
    pub seconds: f64,
    pub search: String,
    genre_indices: Vec<usize>,
    tag_indices: Vec<usize>,
    sort_artist: String,
    sort_name: String,
    added: u64,
    rating: u8,
}

pub struct DiscSection {
    pub start: usize,
    pub number: u64,
    pub encoded: bool,
}

impl Album {
    fn new(id: u64, name: &str, year: u32, added: u64, rating: u8) -> Self {
        Self {
            id,
            name: if name.trim().is_empty() {
                "Unknown album".into()
            } else {
                name.to_owned()
            },
            artist: String::new(),
            year,
            artwork: 0,
            tracks: Vec::new(),
            discs: Vec::new(),
            seconds: 0.0,
            search: String::new(),
            genre_indices: Vec::new(),
            tag_indices: Vec::new(),
            sort_artist: String::new(),
            sort_name: String::new(),
            added,
            rating,
        }
    }

    /// The heading this album goes under when the grid is sorted by `sort`.
    /// Sorts without a natural grouping have no headings.
    pub fn section(&self, sort: AlbumSort) -> Option<SectionKey> {
        match sort {
            AlbumSort::Year => Some(SectionKey::Year(self.year)),
            AlbumSort::Artist => Some(SectionKey::letter(&self.sort_artist)),
            AlbumSort::Title => Some(SectionKey::letter(&self.sort_name)),
            AlbumSort::Added | AlbumSort::Rating | AlbumSort::Random => None,
        }
    }

    /// The latest upload date of the album's songs, like "2024-03-12".
    /// The upload date to read, such as "2 Oct 2026".
    pub fn added_label(&self) -> Option<String> {
        added_label(self.added)
    }

    /// The iBroadcast album rating, 1 to 5, or 0 when unrated.
    pub fn rating(&self) -> u8 {
        self.rating
    }

    pub fn sort_detail(&self, sort: AlbumSort) -> Option<String> {
        match sort {
            AlbumSort::Added => self.added_label().map(|date| format!("Added {date}")),
            AlbumSort::Rating if self.rating > 0 => Some(format!("Rating {}/5", self.rating)),
            _ => None,
        }
    }
}

pub struct Artist {
    pub name: String,
    pub key: String,
    credits: [ArtistCredits; 2],
    pub search: String,
}

#[derive(Default)]
pub struct ArtistCredits {
    pub albums: Vec<usize>,
    pub tracks: Vec<usize>,
    pub artwork: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtistRole {
    Album,
    Track,
}

impl ArtistRole {
    pub const ALL: [Self; 2] = [Self::Album, Self::Track];

    pub fn singular(self) -> &'static str {
        match self {
            Self::Album => "Album artist",
            Self::Track => "Track artist",
        }
    }
}

impl Artist {
    pub fn credits(&self, role: ArtistRole) -> Option<&ArtistCredits> {
        let credits = &self.credits[role as usize];
        (!credits.albums.is_empty()).then_some(credits)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ArtistSort {
    #[default]
    Name,
    ReverseName,
    Random,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub enum AlbumSort {
    Artist,
    Title,
    #[serde(alias = "Newest")]
    Year,
    Added,
    Rating,
    Random,
}

impl AlbumSort {
    pub fn descending(self, reversed: bool) -> bool {
        matches!(self, Self::Year | Self::Added | Self::Rating) ^ reversed
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Artist => "Artist",
            Self::Title => "Title",
            Self::Year => "Year",
            Self::Added => "Added",
            Self::Rating => "Rating",
            Self::Random => "Random",
        }
    }
}

/// Words that mark a trailing part of a title as an edition rather than the
/// song's name, as in "(2010 Remaster)", "[Mono]" or " - Radio Edit".
const EDITION_WORDS: &[&str] = &[
    "acoustic",
    "anniversary",
    "bonus",
    "deluxe",
    "demo",
    "edit",
    "edition",
    "extended",
    "instrumental",
    "live",
    "mix",
    "mono",
    "remaster",
    "remastered",
    "remix",
    "single",
    "stereo",
    "take",
    "unplugged",
    "version",
];

fn edition_words(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric())
        .any(|word| EDITION_WORDS.contains(&word.to_lowercase().as_str()))
}

/// Where an edition suffix starts in a title, including the space before it.
/// Trailing groups in brackets count, and so does a last " - " part. The
/// title itself always keeps some text.
pub fn edition_start(title: &str) -> Option<usize> {
    let mut start = None;
    let mut rest = title.trim_end();
    loop {
        let close = match rest.chars().last() {
            Some(')') => '(',
            Some(']') => '[',
            _ => break,
        };
        let Some(open) = rest.rfind(close) else { break };
        if !edition_words(&rest[open..]) || rest[..open].trim().is_empty() {
            break;
        }
        rest = rest[..open].trim_end();
        start = Some(rest.len());
    }
    if start.is_none()
        && let Some(dash) = rest.rfind(" - ")
        && edition_words(&rest[dash..])
        && !rest[..dash].trim().is_empty()
    {
        start = Some(dash);
    }
    start
}

/// An edition suffix as plain words: " (2010 Remaster)" becomes "2010 Remaster".
fn edition_note(suffix: &str) -> String {
    let suffix = suffix.trim().trim_start_matches('-');
    suffix
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']'))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn sort_albums(albums: &[Album], order: &mut [usize], sort: AlbumSort, reversed: bool) {
    let descending = sort.descending(reversed);
    if sort == AlbumSort::Random {
        fastrand::shuffle(order);
    } else {
        order.sort_unstable_by(|&a, &b| {
            let (a, b) = (&albums[a], &albums[b]);
            let primary = match sort {
                AlbumSort::Artist => directed(a.sort_artist.cmp(&b.sort_artist), descending),
                AlbumSort::Title => directed(a.sort_name.cmp(&b.sort_name), descending),
                AlbumSort::Year => compare_known(a.year, b.year, descending),
                AlbumSort::Added => compare_known(a.added, b.added, descending),
                AlbumSort::Rating => compare_known(a.rating, b.rating, descending),
                AlbumSort::Random => unreachable!(),
            };
            let tie = if sort == AlbumSort::Title {
                a.sort_artist.cmp(&b.sort_artist)
            } else {
                a.sort_name.cmp(&b.sort_name)
            };
            primary.then(tie).then_with(|| a.id.cmp(&b.id))
        });
    }
}

pub fn added_date(added: u64) -> Option<String> {
    (added > 0).then(|| {
        let date = added / 1_000_000;
        format!(
            "{:04}-{:02}-{:02}",
            date / 10_000,
            date / 100 % 100,
            date % 100
        )
    })
}

/// Like [`added_date`], with the month as a word: "2 Oct 2026".
pub fn added_label(added: u64) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let date = added / 1_000_000;
    let month = (date / 100 % 100) as usize;
    (added > 0 && (1..=12).contains(&month))
        .then(|| format!("{} {} {}", date % 100, MONTHS[month - 1], date / 10_000))
}

fn compare_known<T: Ord + Default + PartialEq>(a: T, b: T, descending: bool) -> Ordering {
    (a == T::default())
        .cmp(&(b == T::default()))
        .then_with(|| directed(a.cmp(&b), descending))
}

fn directed(order: Ordering, descending: bool) -> Ordering {
    if descending { order.reverse() } else { order }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum BrowseKind {
    #[default]
    Genres,
    Tags,
    Years,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum BrowseGroup {
    Compilations,
    Genre(String),
    Tag(String),
    Year(u32),
}

impl BrowseKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Genres => "Genres",
            Self::Tags => "Tags",
            Self::Years => "Years",
        }
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum BrowseSort {
    #[default]
    Tracks,
    Albums,
    /// By name, or by year for years.
    Name,
}

impl BrowseSort {
    /// Counts and years start with the most and the newest, like album sorting.
    pub fn descending(self, years: bool, reversed: bool) -> bool {
        let natural = match self {
            Self::Tracks | Self::Albums => true,
            Self::Name => years,
        };
        natural ^ reversed
    }
}

pub struct GroupSummary {
    pub name: String,
    pub albums: usize,
    pub tracks: usize,
    year: u32,
    search: String,
}

impl GroupSummary {
    fn new(name: String, albums: usize, tracks: usize, year: u32) -> Self {
        Self {
            search: fold(&name),
            name,
            albums,
            tracks,
            year,
        }
    }

    pub fn order(groups: &[Self], query: &str, sort: BrowseSort, descending: bool) -> Vec<usize> {
        let folded = fold(query);
        let words: Vec<_> = folded.split_whitespace().collect();
        let mut order: Vec<_> = groups
            .iter()
            .enumerate()
            .filter_map(|(i, group)| {
                words
                    .iter()
                    .all(|word| group.search.contains(word))
                    .then_some(i)
            })
            .collect();
        order.sort_unstable_by(|&left, &right| {
            let (a, b) = (&groups[left], &groups[right]);
            let count = |group: &Self| match sort {
                BrowseSort::Tracks => group.tracks,
                BrowseSort::Albums => group.albums,
                BrowseSort::Name => 0,
            };
            let by_count = if descending {
                count(b).cmp(&count(a))
            } else {
                count(a).cmp(&count(b))
            };
            // Equal counts keep their names in order either way.
            let by_name = (a.year, &a.search, &a.name).cmp(&(b.year, &b.search, &b.name));
            by_count.then(if sort == BrowseSort::Name && descending {
                by_name.reverse()
            } else {
                by_name
            })
        });
        order
    }

    pub fn year(&self) -> u32 {
        self.year
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SongSort {
    Artist,
    Title,
    Album,
    Year,
    Added,
    Time,
}

pub struct PlaylistDetail {
    index: usize,
    pub tracks: Vec<usize>,
    pub seconds: f64,
    pub covers: Vec<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DiscographyAlbums {
    pub albums: Vec<usize>,
    pub album_artist_count: usize,
}

struct DiscographyOrder {
    artist: usize,
    sort: AlbumSort,
    reversed: bool,
    albums: Arc<DiscographyAlbums>,
}

pub struct HomeRecommendation {
    pub seed: usize,
    pub albums: Vec<usize>,
}

struct CachedHomeRecommendation {
    recent: Vec<usize>,
    recommendation: Option<Arc<HomeRecommendation>>,
}

struct FilteredSongs {
    sort: SongSort,
    descending: bool,
    query: String,
    tracks: Arc<Vec<usize>>,
    seconds: f64,
}

pub struct Catalog {
    pub library: Library,
    pub by_id: HashMap<u64, usize>,
    playlists_by_id: HashMap<u64, usize>,
    pub playlist_count: usize,
    open_playlist: Option<Arc<PlaylistDetail>>,
    playlist_stats: HashMap<usize, (usize, f64)>,
    groups: HashMap<BrowseKind, Vec<GroupSummary>>,
    pub albums: Vec<Album>,
    pub album_index: HashMap<u64, usize>,
    compilation_slots: HashSet<usize>,
    set_by_track: HashMap<u64, usize>,
    genre_labels: Vec<String>,
    tag_labels: Vec<String>,
    pub artists: Vec<Artist>,
    artist_index: HashMap<String, usize>,
    artist_counts: [usize; 2],
    pub total_seconds: f64,
    discography: Option<DiscographyOrder>,
    home_recommendation: Option<CachedHomeRecommendation>,
    album_orders: HashMap<(AlbumSort, bool), Arc<Vec<usize>>>,
    song_orders: HashMap<(SongSort, bool), Arc<Vec<usize>>>,
    filtered_songs: Option<FilteredSongs>,
    /// Names sort as if a leading "The" were not there.
    pub ignore_the: bool,
}

pub const UNKNOWN_ARTIST: &str = "Unknown artist";

pub fn artist_label(name: &str) -> &str {
    if name.trim().is_empty() {
        UNKNOWN_ARTIST
    } else {
        name
    }
}

impl Catalog {
    #[cfg(test)]
    pub fn new(library: Library) -> Self {
        Self::with_ignore_the(library, true)
    }

    pub fn with_ignore_the(library: Library, ignore_the: bool) -> Self {
        let by_id: HashMap<_, _> = library
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id, i))
            .collect();

        let mut albums = Vec::new();
        let mut album_index = HashMap::new();
        let mut set_by_track = HashMap::new();
        let mut aliases = HashMap::<u64, Option<usize>>::new();
        for (&id, set) in &library.album_sets {
            let slot = albums.len();
            let mut album = Album::new(id, &set.name, set.year, set.added, set.rating);
            album.artist.clone_from(&set.artist);
            for disc in &set.discs {
                let start = album.tracks.len();
                for &track_id in &disc.tracks {
                    let Some(&index) = by_id.get(&track_id) else {
                        continue;
                    };
                    if set_by_track.contains_key(&track_id) {
                        continue;
                    }
                    let track = &library.tracks[index];
                    album.tracks.push(index);
                    album.seconds += track.seconds;
                    set_by_track.insert(track_id, slot);
                    let alias = aliases.entry(track.album_id).or_insert(Some(slot));
                    if *alias != Some(slot) {
                        *alias = None;
                    }
                }
                if album.tracks.len() > start {
                    album.discs.push(DiscSection {
                        start,
                        number: disc.number,
                        encoded: disc.encoded,
                    });
                }
            }
            if !album.tracks.is_empty() {
                album_index.insert(id, slot);
                albums.push(album);
            }
        }

        // Tracks outside a projected set keep their original album. Only use
        // a source ID as an alias when all of its tracks resolve to one set.
        for (index, track) in library.tracks.iter().enumerate() {
            if set_by_track.contains_key(&track.id) {
                continue;
            }
            aliases.remove(&track.album_id);
            let slot = *album_index.entry(track.album_id).or_insert_with(|| {
                let meta = library.album_metadata.get(&track.album_id);
                albums.push(Album::new(
                    track.album_id,
                    &track.album,
                    0,
                    meta.map_or(0, |meta| meta.added),
                    meta.map_or(0, |meta| meta.rating),
                ));
                albums.len() - 1
            });
            let album = &mut albums[slot];
            album.tracks.push(index);
            album.seconds += track.seconds;
            album.year = album.year.max(track.year);
        }
        for id in &library.favourite_albums {
            if let Some(&index) = album_index.get(id)
                && albums[index].discs.is_empty()
            {
                albums[index].rating = 5;
            }
        }
        for (source, slot) in aliases {
            if let Some(slot) = slot {
                album_index.entry(source).or_insert(slot);
            }
        }
        let mut compilation_slots = HashSet::new();
        for (slot, album) in albums.iter_mut().enumerate() {
            let tracks = &library.tracks;
            if album.discs.is_empty() {
                album
                    .tracks
                    .sort_by_key(|&i| (tracks[i].disc, tracks[i].number, tracks[i].id));
                let first = &tracks[album.tracks[0]];
                album.artist = if !first.album_artist.trim().is_empty() {
                    first.album_artist.clone()
                } else if album
                    .tracks
                    .iter()
                    .all(|&i| fold(&tracks[i].artist) == fold(&first.artist))
                {
                    artist_label(&first.artist).to_owned()
                } else {
                    "Various Artists".into()
                };
                album.artwork = album
                    .tracks
                    .iter()
                    .map(|&i| &tracks[i])
                    .filter(|t| t.artwork > 0)
                    .min_by_key(|t| (if t.number == 0 { u64::MAX } else { t.number }, t.id))
                    .map_or(0, |t| t.artwork);
            } else {
                album.artwork = album
                    .tracks
                    .iter()
                    .map(|&i| tracks[i].artwork)
                    .find(|&art| art > 0)
                    .unwrap_or(0);
            }
            if let Some(&id) = library
                .album_artist_ids
                .get(&album.id)
                .and_then(|ids| ids.first())
            {
                album.artist = library.artist_name(id).to_owned();
                if album.artist.trim().eq_ignore_ascii_case("Various Artists") {
                    compilation_slots.insert(slot);
                }
            }
            album.sort_artist = sort_key(&album.artist, ignore_the);
            album.sort_name = sort_key(&album.name, ignore_the);
            album.search = fold(&format!("{} {} {}", album.name, album.artist, album.year));
        }

        // One name and portrait, with independent credits for both views.
        let mut artists: Vec<Artist> = Vec::new();
        let mut artist_index: HashMap<String, usize> = HashMap::new();
        let mut add =
            |name: &str, role: ArtistRole, tracks: &[usize], album: usize, artwork: u64| {
                let name = artist_label(name);
                let key = fold(name.trim());
                let slot = *artist_index.entry(key.clone()).or_insert_with(|| {
                    artists.push(Artist {
                        name: name.trim().to_owned(),
                        key: key.clone(),
                        credits: Default::default(),
                        search: key,
                    });
                    artists.len() - 1
                });
                let credits = &mut artists[slot].credits[role as usize];
                let first_for_album = credits.albums.last() != Some(&album);
                if first_for_album {
                    credits.albums.push(album);
                    if credits.artwork == 0 {
                        credits.artwork = artwork;
                    }
                }
                if role == ArtistRole::Album {
                    if first_for_album {
                        credits.tracks.extend_from_slice(tracks);
                    }
                } else if credits.tracks.last() != tracks.first() {
                    credits.tracks.extend_from_slice(tracks);
                }
            };
        for (slot, album) in albums.iter().enumerate() {
            add(
                &album.artist,
                ArtistRole::Album,
                &album.tracks,
                slot,
                album.artwork,
            );
            if let Some(ids) = library.album_artist_ids.get(&album.id) {
                for &id in ids.iter().skip(1) {
                    add(
                        library.artist_name(id),
                        ArtistRole::Album,
                        &album.tracks,
                        slot,
                        album.artwork,
                    );
                }
            }
            for &index in &album.tracks {
                let track = &library.tracks[index];
                let track_row = std::slice::from_ref(&index);
                add(
                    &track.artist,
                    ArtistRole::Track,
                    track_row,
                    slot,
                    album.artwork,
                );
                if let Some(ids) = library.extra_performer_ids.get(&track.id) {
                    for &id in ids {
                        add(
                            library.artist_name(id),
                            ArtistRole::Track,
                            track_row,
                            slot,
                            album.artwork,
                        );
                    }
                }
            }
        }
        artists.sort_by_cached_key(|a| sort_key(&a.name, ignore_the));
        let artist_index = artists
            .iter()
            .enumerate()
            .map(|(i, a)| (a.key.clone(), i))
            .collect();
        let mut artist_counts = [0; 2];
        for artist in &mut artists {
            for (role, credits) in artist.credits.iter_mut().enumerate() {
                if !credits.albums.is_empty() {
                    artist_counts[role] += 1;
                }
                credits.albums.sort_by(|&a, &b| {
                    let (a, b) = (&albums[a], &albums[b]);
                    b.year
                        .cmp(&a.year)
                        .then_with(|| a.sort_name.cmp(&b.sort_name))
                });
            }
        }
        let total_seconds = library.tracks.iter().map(|t| t.seconds).sum();

        let mut playlists_by_id = HashMap::with_capacity(library.playlists.len());
        let mut playlist_count = 0;
        for (index, list) in library.playlists.iter().enumerate() {
            playlists_by_id.insert(list.id, index);
            playlist_count += usize::from(!list.folder);
        }
        let mut catalog = Self {
            tag_labels: library.tags.keys().cloned().collect(),
            genre_labels: library.genres.keys().cloned().collect(),
            library,
            by_id,
            playlists_by_id,
            playlist_count,
            open_playlist: None,
            playlist_stats: HashMap::new(),
            groups: HashMap::new(),
            albums,
            album_index,
            compilation_slots,
            set_by_track,
            artists,
            artist_index,
            artist_counts,
            total_seconds,
            discography: None,
            home_recommendation: None,
            album_orders: HashMap::new(),
            song_orders: HashMap::new(),
            filtered_songs: None,
            ignore_the,
        };
        catalog.index_album_labels();
        catalog
    }

    fn index_album_labels(&mut self) {
        for (tags, groups) in [(false, &self.library.genres), (true, &self.library.tags)] {
            for (label, ids) in groups.values().enumerate() {
                for &id in ids {
                    let Some(slot) = self
                        .track_index(id)
                        .and_then(|i| self.album_slot(self.track(i)))
                    else {
                        continue;
                    };
                    let album = &mut self.albums[slot];
                    let indices = if tags {
                        &mut album.tag_indices
                    } else {
                        &mut album.genre_indices
                    };
                    if indices.last() != Some(&label) {
                        indices.push(label);
                    }
                }
            }
        }
    }

    pub fn match_song_positions(&self, tracks: &[usize], query: &str) -> Vec<usize> {
        let query = fold(query.trim());
        let words: Vec<_> = query.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        tracks
            .iter()
            .enumerate()
            .filter_map(|(pos, &i)| {
                let text = &self.track(i).search;
                words.iter().all(|word| text.contains(word)).then_some(pos)
            })
            .collect()
    }

    pub fn album_tags(&self, index: usize) -> impl Iterator<Item = &str> {
        self.albums[index]
            .tag_indices
            .iter()
            .map(|&i| self.tag_labels[i].as_str())
    }

    pub fn favourite_artist_slots(&self, keys: &[String]) -> Vec<usize> {
        let mut slots: Vec<_> = keys
            .iter()
            .filter_map(|key| self.artist_index.get(key).copied())
            .filter(|&i| self.artists[i].credits(ArtistRole::Album).is_some())
            .collect();
        slots.sort_unstable();
        slots.dedup();
        slots
    }

    pub fn local_discovery(&self, key: &str, role: ArtistRole) -> Vec<(usize, String)> {
        let Some(credits) = self.artist_by_key(key, role).and_then(|a| a.credits(role)) else {
            return vec![];
        };
        let own: HashSet<_> = [ArtistRole::Album, ArtistRole::Track]
            .into_iter()
            .filter_map(|r| self.artist_by_key(key, r)?.credits(r))
            .flat_map(|c| c.albums.iter().copied())
            .collect();
        let genres: HashSet<_> = credits
            .albums
            .iter()
            .flat_map(|&i| self.albums[i].genre_indices.iter().copied())
            .collect();
        self.albums_with_shared_genres(&genres, |index, _| !own.contains(&index))
    }

    fn albums_with_shared_genres(
        &self,
        genres: &HashSet<usize>,
        include: impl Fn(usize, &Album) -> bool,
    ) -> Vec<(usize, String)> {
        let mut matches: Vec<_> = self
            .albums
            .iter()
            .enumerate()
            .filter(|(i, album)| include(*i, album))
            .filter_map(|(i, a)| {
                let shared = a
                    .genre_indices
                    .iter()
                    .filter(|g| genres.contains(g))
                    .count();
                (shared > 0).then_some((
                    std::cmp::Reverse(shared),
                    std::cmp::Reverse(a.rating),
                    &a.sort_name,
                    a.id,
                    i,
                ))
            })
            .collect();
        matches.sort_unstable();
        let mut artists = HashSet::new();
        matches
            .into_iter()
            .filter(|&(_, _, _, _, i)| artists.insert(&self.albums[i].sort_artist))
            .take(12)
            .map(|(_, _, _, _, i)| {
                let labels: Vec<_> = self.albums[i]
                    .genre_indices
                    .iter()
                    .filter(|g| genres.contains(g))
                    .take(3)
                    .map(|&g| self.genre_labels[g].as_str())
                    .collect();
                (i, format!("Shared genres: {}", labels.join(" · ")))
            })
            .collect()
    }

    pub fn similar_artist_albums(
        &self,
        key: &str,
        role: ArtistRole,
        names: &[String],
    ) -> Vec<(usize, String)> {
        let Some(credits) = self.artist_by_key(key, role).and_then(|a| a.credits(role)) else {
            return vec![];
        };
        let mut seen: HashSet<_> = credits.albums.iter().copied().collect();
        names
            .iter()
            .filter_map(|name| {
                let artist = self.artist_by_name(name, ArtistRole::Album)?;
                if artist.key == key {
                    return None;
                }
                let albums = &artist.credits(ArtistRole::Album)?.albums;
                let index = *albums.iter().find(|i| !seen.contains(*i))?;
                seen.insert(index);
                Some((index, format!("Similar artist · {}", artist.name)))
            })
            .take(12)
            .collect()
    }

    /// The edition note every song on an album shares, like "2010 Remaster".
    pub fn album_edition(&self, index: usize) -> Option<String> {
        let mut shared: Option<String> = None;
        for &track in &self.albums[index].tracks {
            let title = &self.track(track).title;
            let note = edition_note(&title[edition_start(title)?..]);
            match &shared {
                None => shared = Some(note),
                Some(seen) if seen.eq_ignore_ascii_case(&note) => {}
                Some(_) => return None,
            }
        }
        shared.filter(|note| !note.is_empty())
    }

    /// The file types of an album's songs, as stored in iBroadcast.
    pub fn album_types(&self, index: usize) -> Vec<&str> {
        let mut types: Vec<&str> = Vec::new();
        for &track in &self.albums[index].tracks {
            let mime = self.track(track).mime.as_str();
            if !mime.is_empty() && !types.contains(&mime) {
                types.push(mime);
            }
        }
        types
    }

    pub fn album_genres(&self, index: usize) -> impl ExactSizeIterator<Item = &str> {
        self.albums[index]
            .genre_indices
            .iter()
            .map(|&genre| self.genre_labels[genre].as_str())
    }

    pub fn playlist_index(&self, id: u64) -> Option<usize> {
        self.playlists_by_id.get(&id).copied()
    }

    /// Takes over playlist changes, or returns false when they belong to another
    /// copy of the library.
    pub fn apply(&mut self, changes: &PlaylistChanges) -> bool {
        if !self.library.apply(changes) {
            return false;
        }
        for (id, _) in &changes.playlists {
            if let Some(index) = self.playlist_index(*id) {
                self.playlist_stats.remove(&index);
            }
        }
        self.open_playlist = None;
        true
    }

    pub fn groups(&mut self, kind: BrowseKind) -> &[GroupSummary] {
        let album_index = &self.album_index;
        let set_by_track = &self.set_by_track;
        let catalog_albums = &self.albums;
        let slot = |track: &Track| {
            set_by_track
                .get(&track.id)
                .or_else(|| album_index.get(&track.album_id))
                .copied()
        };
        self.groups.entry(kind).or_insert_with(|| {
            if kind == BrowseKind::Years {
                let mut years = BTreeMap::<u32, (usize, HashSet<usize>)>::new();
                for track in &self.library.tracks {
                    let Some(album) = slot(track) else { continue };
                    let year = if track.year > 0 {
                        track.year
                    } else {
                        catalog_albums[album].year
                    };
                    if year == 0 {
                        continue;
                    }
                    let (tracks, albums) = years.entry(year).or_default();
                    *tracks += 1;
                    albums.insert(album);
                }
                return years
                    .into_iter()
                    .map(|(year, (tracks, albums))| {
                        GroupSummary::new(year.to_string(), albums.len(), tracks, year)
                    })
                    .collect();
            }
            let groups = if kind == BrowseKind::Genres {
                &self.library.genres
            } else {
                &self.library.tags
            };
            let mut tracks = HashSet::new();
            let mut albums = HashSet::new();
            groups
                .iter()
                .filter_map(|(name, ids)| {
                    tracks.clear();
                    albums.clear();
                    for id in ids {
                        if let Some(&index) = self.by_id.get(id) {
                            tracks.insert(id);
                            albums.extend(slot(&self.library.tracks[index]));
                        }
                    }
                    (!tracks.is_empty())
                        .then(|| GroupSummary::new(name.clone(), albums.len(), tracks.len(), 0))
                })
                .collect()
        })
    }

    pub fn compilation_count(&self) -> usize {
        self.compilation_slots.len()
    }

    pub fn group_album_slots(&self, group: &BrowseGroup) -> HashSet<usize> {
        let ids = match group {
            BrowseGroup::Compilations => return self.compilation_slots.clone(),
            BrowseGroup::Genre(label) => self.library.genres.get(label),
            BrowseGroup::Tag(label) => self.library.tags.get(label),
            BrowseGroup::Year(year) => {
                return self
                    .library
                    .tracks
                    .iter()
                    .filter_map(|track| {
                        let album = self.album_slot(track)?;
                        let release_year = if track.year > 0 {
                            track.year
                        } else {
                            self.albums[album].year
                        };
                        (release_year == *year).then_some(album)
                    })
                    .collect();
            }
        };
        ids.into_iter()
            .flatten()
            .filter_map(|&id| {
                self.track_index(id)
                    .and_then(|index| self.album_slot(self.track(index)))
            })
            .collect()
    }

    pub fn track_index(&self, id: u64) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    pub fn track(&self, index: usize) -> &Arc<Track> {
        &self.library.tracks[index]
    }

    pub fn album_of(&self, track: &Track) -> Option<&Album> {
        self.album_slot(track).map(|i| &self.albums[i])
    }

    pub fn album_slot(&self, track: &Track) -> Option<usize> {
        self.set_by_track
            .get(&track.id)
            .or_else(|| self.album_index.get(&track.album_id))
            .copied()
    }

    pub fn artist_by_name(&self, name: &str, role: ArtistRole) -> Option<&Artist> {
        self.artist_by_key(&fold(artist_label(name).trim()), role)
    }

    pub fn artist_by_key(&self, key: &str, role: ArtistRole) -> Option<&Artist> {
        let artist = &self.artists[*self.artist_index.get(key)?];
        artist.credits(role).map(|_| artist)
    }

    pub fn artist_count(&self, role: ArtistRole) -> usize {
        self.artist_counts[role as usize]
    }

    /// Count playable entries on demand without building a playlist's cover mosaic.
    pub fn playlist_stats(&mut self, index: usize) -> (usize, f64) {
        let playlist = &self.library.playlists[index];
        *self.playlist_stats.entry(index).or_insert_with(|| {
            playlist
                .tracks
                .iter()
                .filter_map(|id| self.by_id.get(id))
                .fold((0, 0.0), |(count, seconds), &row| {
                    (count + 1, seconds + self.library.tracks[row].seconds)
                })
        })
    }

    /// Resolve only the open playlist. Replacing the library also drops this cache.
    pub fn playlist_detail(&mut self, index: usize) -> Option<Arc<PlaylistDetail>> {
        if let Some(detail) = &self.open_playlist
            && detail.index == index
        {
            return Some(Arc::clone(detail));
        }
        let playlist = self.library.playlists.get(index)?;
        if playlist.folder {
            return None;
        }
        let mut detail = PlaylistDetail {
            index,
            tracks: Vec::with_capacity(playlist.tracks.len()),
            seconds: 0.0,
            covers: Vec::with_capacity(4),
        };
        for &id in &playlist.tracks {
            let Some(row) = self.track_index(id) else {
                continue;
            };
            let track = self.track(row);
            detail.tracks.push(row);
            detail.seconds += track.seconds;
            if detail.covers.len() < 4
                && let Some(album) = self.album_of(track)
                && album.artwork != 0
                && !detail.covers.contains(&album.artwork)
            {
                detail.covers.push(album.artwork);
            }
        }
        let detail = Arc::new(detail);
        self.open_playlist = Some(Arc::clone(&detail));
        Some(detail)
    }

    pub fn reshuffle_albums(&mut self) {
        let previous = self.album_orders.remove(&(AlbumSort::Random, false));
        let mut order: Vec<_> = (0..self.albums.len()).collect();
        fastrand::shuffle(&mut order);
        if order.len() > 1 && previous.as_deref() == Some(&order) {
            order.swap(0, 1);
        }
        self.album_orders
            .insert((AlbumSort::Random, false), Arc::new(order));
    }

    pub fn album_order(&mut self, sort: AlbumSort, reversed: bool) -> Arc<Vec<usize>> {
        let albums = &self.albums;
        self.album_orders
            .entry((sort, reversed))
            .or_insert_with(|| {
                let mut order: Vec<usize> = (0..albums.len()).collect();
                sort_albums(albums, &mut order, sort, reversed);
                Arc::new(order)
            })
            .clone()
    }

    /// The albums of recently played songs, most recent first, each once.
    /// Songs no longer in the library are skipped.
    pub fn recent_albums(&self, recent: &[u64], limit: usize) -> Vec<usize> {
        let mut albums = Vec::new();
        for &id in recent {
            if albums.len() == limit {
                break;
            }
            let slot = self
                .track_index(id)
                .and_then(|index| self.album_slot(self.track(index)));
            if let Some(slot) = slot
                && !albums.contains(&slot)
            {
                albums.push(slot);
            }
        }
        albums
    }

    /// Cache Home's local suggestions for the current recent albums.
    pub fn home_recommendation(
        &mut self,
        recent: &[usize],
        refresh: bool,
    ) -> Option<Arc<HomeRecommendation>> {
        let previous = self
            .home_recommendation
            .as_ref()
            .filter(|cache| cache.recent == recent);
        if !refresh && let Some(cache) = previous {
            return cache.recommendation.clone();
        }
        let previous = previous.and_then(|cache| cache.recommendation.as_deref());
        let start = previous
            .and_then(|row| recent.iter().position(|&slot| slot == row.seed))
            .map_or(0, |index| index + 1);
        let recommendation = recent
            .iter()
            .cycle()
            .skip(start)
            .take(recent.len())
            .find_map(|&seed| {
                let album = &self.albums[seed];
                let genres = album.genre_indices.iter().copied().collect();
                if album.genre_indices.is_empty() {
                    return None;
                }
                let mut albums: Vec<_> = self
                    .albums_with_shared_genres(&genres, |index, candidate| {
                        !recent.contains(&index) && candidate.sort_artist != album.sort_artist
                    })
                    .into_iter()
                    .map(|(index, _)| index)
                    .collect();
                if let Some(previous) = previous.filter(|row| row.seed == seed)
                    && let Some(first) = albums
                        .iter()
                        .position(|index| Some(index) == previous.albums.first())
                {
                    let next = (first + 1) % albums.len();
                    albums.rotate_left(next);
                }
                (!albums.is_empty()).then_some(Arc::new(HomeRecommendation { seed, albums }))
            });
        self.home_recommendation = Some(CachedHomeRecommendation {
            recent: recent.to_vec(),
            recommendation: recommendation.clone(),
        });
        recommendation
    }

    pub fn five_star_albums(&mut self, limit: usize) -> Vec<usize> {
        self.album_order(AlbumSort::Rating, false)
            .iter()
            .copied()
            .take_while(|&index| self.albums[index].rating() == 5)
            .take(limit)
            .collect()
    }

    /// The newest uploads first. Albums without an upload date are left out.
    pub fn recently_added(&mut self, limit: usize) -> Vec<usize> {
        let order = self.album_order(AlbumSort::Added, false);
        order
            .iter()
            .copied()
            .take_while(|&index| self.albums[index].added > 0)
            .take(limit)
            .collect()
    }

    /// Up to `count` different albums in random order.
    pub fn random_albums(&self, count: usize) -> Vec<usize> {
        let mut picks = fastrand::choose_multiple(0..self.albums.len(), count);
        fastrand::shuffle(&mut picks);
        picks
    }

    /// Cache the open discography. Album credits take precedence over song credits.
    pub fn discography_order(
        &mut self,
        key: &str,
        sort: AlbumSort,
        reversed: bool,
        reshuffle: bool,
    ) -> Option<Arc<DiscographyAlbums>> {
        let artist = *self.artist_index.get(key)?;
        let previous = self
            .discography
            .as_ref()
            .filter(|order| (order.artist, order.sort, order.reversed) == (artist, sort, reversed));
        if let Some(previous) = previous
            && !reshuffle
        {
            return Some(previous.albums.clone());
        }

        let credits = &self.artists[artist].credits;
        let mut albums = credits[ArtistRole::Album as usize].albums.clone();
        let album_artist_count = albums.len();
        let own: HashSet<_> = albums.iter().copied().collect();
        albums.extend(
            credits[ArtistRole::Track as usize]
                .albums
                .iter()
                .copied()
                .filter(|album| !own.contains(album)),
        );
        let (credited, appearances) = albums.split_at_mut(album_artist_count);
        sort_albums(&self.albums, credited, sort, reversed);
        sort_albums(&self.albums, appearances, sort, reversed);
        if sort == AlbumSort::Random && previous.is_some_and(|p| p.albums.albums == albums) {
            let start = if album_artist_count >= 2 {
                0
            } else {
                album_artist_count
            };
            if albums.len() - start >= 2 {
                albums.swap(start, start + 1);
            }
        }

        let albums = Arc::new(DiscographyAlbums {
            albums,
            album_artist_count,
        });
        self.discography = Some(DiscographyOrder {
            artist,
            sort,
            reversed,
            albums: albums.clone(),
        });
        Some(albums)
    }

    /// Credits are built one displayed album at a time in disc and track order.
    /// Move whole blocks so a guest appearance only queues the credited songs.
    pub fn artist_album_tracks(&self, credits: &ArtistCredits, shuffle: bool) -> Vec<usize> {
        let album = |track: usize| {
            self.album_slot(self.track(track))
                .expect("catalogued artist track")
        };
        let mut blocks: Vec<_> = credits
            .tracks
            .chunk_by(|&a, &b| album(a) == album(b))
            .collect();
        if shuffle {
            fastrand::shuffle(&mut blocks);
        } else {
            blocks.sort_by_key(|block| {
                let album = &self.albums[album(block[0])];
                (album.year == 0, album.year, &album.sort_name, album.id)
            });
        }
        blocks.concat()
    }

    pub fn song_order(&mut self, sort: SongSort, descending: bool) -> Arc<Vec<usize>> {
        if let Some(order) = self.song_orders.get(&(sort, descending)) {
            return order.clone();
        }
        let tracks = &self.library.tracks;
        let the = self.ignore_the;
        let mut order: Vec<usize> = (0..tracks.len()).collect();
        match sort {
            // Starting from the library's own artist, album, disc and track
            // order keeps the sort cheap when little moves.
            SongSort::Artist => order.sort_by_cached_key(|&i| {
                let t = &tracks[i];
                (sort_key(&t.artist, the), sort_key(&t.album, the))
            }),
            SongSort::Title => order.sort_by_cached_key(|&i| sort_key(&tracks[i].title, the)),
            SongSort::Album => order.sort_by_cached_key(|&i| {
                let t = &tracks[i];
                (sort_key(&t.album, the), t.disc, t.number)
            }),
            SongSort::Year => order.sort_by_key(|&i| tracks[i].year),
            SongSort::Added => {
                order.sort_by(|&a, &b| compare_known(tracks[a].added, tracks[b].added, descending))
            }
            SongSort::Time => {
                order.sort_by(|&a, &b| tracks[a].seconds.total_cmp(&tracks[b].seconds))
            }
        }
        if descending && sort != SongSort::Added {
            order.reverse();
        }
        let order = Arc::new(order);
        self.song_orders.insert((sort, descending), order.clone());
        order
    }

    pub fn filtered_song_order(
        &mut self,
        sort: SongSort,
        descending: bool,
        query: &str,
    ) -> (Arc<Vec<usize>>, f64) {
        let query = query.trim();
        if query.is_empty() {
            self.filtered_songs = None;
            return (self.song_order(sort, descending), self.total_seconds);
        }
        if let Some(result) = &self.filtered_songs
            && (result.sort, result.descending, result.query.as_str()) == (sort, descending, query)
        {
            return (result.tracks.clone(), result.seconds);
        }

        let order = self.song_order(sort, descending);
        let tracks: Arc<Vec<_>> = Arc::new(
            self.match_song_positions(&order, query)
                .into_iter()
                .map(|position| order[position])
                .collect(),
        );
        let seconds = tracks.iter().map(|&row| self.track(row).seconds).sum();
        self.filtered_songs = Some(FilteredSongs {
            sort,
            descending,
            query: query.to_owned(),
            tracks: tracks.clone(),
            seconds,
        });
        (tracks, seconds)
    }

    pub fn artist_order(
        &self,
        role: ArtistRole,
        query: &str,
        sort: ArtistSort,
        previous: Option<&[usize]>,
    ) -> Vec<usize> {
        let query = fold(query);
        let words: Vec<_> = query.split_whitespace().collect();
        let mut order: Vec<_> = self
            .artists
            .iter()
            .enumerate()
            .filter_map(|(i, artist)| {
                (artist.credits(role).is_some()
                    && words.iter().all(|word| artist.search.contains(word)))
                .then_some(i)
            })
            .collect();
        match sort {
            ArtistSort::Name => {}
            ArtistSort::ReverseName => order.reverse(),
            ArtistSort::Random => {
                fastrand::shuffle(&mut order);
                if order.len() > 1 && previous == Some(order.as_slice()) {
                    order.swap(0, 1);
                }
            }
        }
        order
    }

    pub fn search(&self, query: &str) -> SearchResults {
        let words: Vec<String> = fold(query.trim())
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        if words.is_empty() {
            return SearchResults::default();
        }
        let matches = |text: &str| words.iter().all(|w| text.contains(w.as_str()));
        let mut artists: Vec<usize> = (0..self.artists.len())
            .filter(|&i| matches(&self.artists[i].search))
            .collect();
        artists.sort_by_key(|&i| {
            std::cmp::Reverse(
                self.artists[i]
                    .credits
                    .iter()
                    .map(|credits| credits.tracks.len())
                    .max()
                    .unwrap_or(0),
            )
        });
        let albums: Vec<usize> = (0..self.albums.len())
            .filter(|&i| matches(&self.albums[i].search))
            .collect();
        // Songs whose title or artist match come first, then album matches,
        // then songs found only through the album artist.
        let mut tiers: [Vec<usize>; 3] = Default::default();
        for (index, track) in self.library.tracks.iter().enumerate() {
            if !matches(&track.search) {
                continue;
            }
            let mut parts = track.search.split(SEARCH_PART);
            let named = parts.next().unwrap_or_default();
            let album = parts.next().unwrap_or_default();
            let tier = if matches(named) {
                0
            } else if words
                .iter()
                .all(|w| named.contains(w.as_str()) || album.contains(w.as_str()))
            {
                1
            } else {
                2
            };
            tiers[tier].push(index);
        }
        let via_album_artist = tiers[0].len() + tiers[1].len();
        let [mut tracks, second, third] = tiers;
        tracks.extend(second);
        tracks.extend(third);
        let playlists = self
            .library
            .playlists
            .iter()
            .enumerate()
            .filter(|(_, playlist)| !playlist.folder && matches(&fold(&playlist.title)))
            .map(|(index, _)| index)
            .collect();
        let exact = fold(query.trim());
        let top = artists
            .iter()
            .find(|&&i| fold(&self.artists[i].name) == exact)
            .map(|&i| TopResult::Artist(i))
            .or_else(|| {
                albums
                    .iter()
                    .find(|&&i| fold(&self.albums[i].name) == exact)
                    .map(|&i| TopResult::Album(i))
            })
            .or_else(|| artists.first().map(|&i| TopResult::Artist(i)))
            .or_else(|| albums.first().map(|&i| TopResult::Album(i)))
            .or_else(|| tracks.first().map(|&i| TopResult::Song(i)));
        // With an artist on top, that artist's own songs lead the songs,
        // ahead of other artists' titles that only contain the words.
        if let Some(TopResult::Artist(artist)) = top {
            let own: HashSet<usize> = self.artists[artist]
                .credits
                .iter()
                .flat_map(|credits| credits.tracks.iter().copied())
                .collect();
            tracks[..via_album_artist].sort_by_key(|track| !own.contains(track));
        }
        SearchResults {
            artists,
            albums,
            tracks,
            via_album_artist,
            playlists,
            top,
        }
    }
}

/// The best single match for a search.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TopResult {
    Artist(usize),
    Album(usize),
    Song(usize),
}

/// The Songs tab draws this many more songs each time its end comes into view.
pub const SEARCH_SONGS: usize = 500;

#[derive(Default)]
pub struct SearchResults {
    pub artists: Vec<usize>,
    pub albums: Vec<usize>,
    /// Every matching song, best matches first.
    pub tracks: Vec<usize>,
    /// Songs from this position on match only through their album artist.
    pub via_album_artist: usize,
    pub playlists: Vec<usize>,
    pub top: Option<TopResult>,
}

pub fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A total length: "43 min", "6 hr 52 min", "2 days 7 hr" or "837 days".
pub fn format_length(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round() as u64;
    let hours = minutes / 60;
    if minutes < 60 {
        format!("{minutes} min")
    } else if hours < 48 {
        format!("{hours} hr {} min", minutes % 60)
    } else {
        let days = (minutes as f64 / 1440.0).round() as usize;
        if days < 10 {
            format!("{} days {} hr", hours / 24, hours % 24)
        } else {
            count(days, "day", "days")
        }
    }
}

pub fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{} {many}", group_digits(n))
    }
}

pub(super) fn group_digits(n: usize) -> String {
    let text = n.to_string();
    let mut out = String::new();
    for (i, ch) in text.chars().enumerate() {
        if i > 0 && (text.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn edition_suffixes_are_found_and_titles_keep_their_brackets() {
        fn suffix(title: &str) -> Option<&str> {
            edition_start(title).map(|at| &title[at..])
        }
        assert_eq!(suffix("Heroes (2017 Remaster)"), Some(" (2017 Remaster)"));
        assert_eq!(
            suffix("Song [Mono] (Remastered 2009)"),
            Some(" [Mono] (Remastered 2009)")
        );
        assert_eq!(suffix("Song - Radio Edit"), Some(" - Radio Edit"));
        assert_eq!(suffix("Song (feat. Someone)"), None);
        assert_eq!(suffix("(I Can't Get No) Satisfaction"), None);
        assert_eq!(suffix("Part 1 - The Beginning"), None);
        assert_eq!(suffix("(Live)"), None, "a title is never only a suffix");
        assert_eq!(suffix("Plain"), None);
        assert_eq!(edition_note(" (2010 Remaster)"), "2010 Remaster");
        assert_eq!(
            edition_note(" [Mono] (Remastered 2009)"),
            "Mono Remastered 2009"
        );
        assert_eq!(edition_note(" - Radio Edit"), "Radio Edit");
    }

    use super::*;

    #[test]
    fn long_totals_read_in_hours_then_days() {
        let hours = |h: f64| h * 3600.0;
        assert_eq!(format_length(43.0 * 60.0), "43 min");
        assert_eq!(format_length(hours(6.0) + 52.0 * 60.0), "6 hr 52 min");
        assert_eq!(format_length(hours(55.0)), "2 days 7 hr");
        assert_eq!(format_length(hours(20_086.4)), "837 days");
        assert_eq!(format_length(hours(24.0 * 1_234.0)), "1,234 days");
    }
    use serde_json::json;

    fn two_discs() -> serde_json::Value {
        json!({
            "library": {
                "artists": {"1": {"name":"An Artist"}},
                "albums": {
                    "10": {"name":"One Album", "artist_id":1, "year":1998, "disc":1,
                           "rating":4, "tracks":[101,102], "artists_additional":[{"artist_id":2}]},
                    "20": {"name":"one album", "artist_id":1, "year":1998, "disc":2,
                           "rating":5, "tracks":[201,202], "artists_additional":[{"artist_id":2}]}
                },
                "tracks": {
                    "101": {"title":"One", "artist_id":1, "album_id":10, "track":1, "file":"/128/a/101",
                            "uploaded_on":"2020-06-01", "uploaded_time":"12:30:00", "genre":"Rock"},
                    "102": {"title":"Two", "artist_id":1, "album_id":10, "track":2, "file":"/128/a/102",
                            "uploaded_on":"2020-06-01", "artwork_id":12},
                    "201": {"title":"Three", "artist_id":1, "album_id":20, "track":1, "file":"/128/a/201",
                            "uploaded_on":"2020-06-01", "artwork_id":21, "genre":"Rock",
                            "genres_additional":["Soul"]},
                    "202": {"title":"Four", "artist_id":1, "album_id":20, "track":2, "file":"/128/a/202",
                            "uploaded_on":"2020-06-01"}
                },
                "tags": {"1":{"name":"Both", "tracks":[101,202]}}
            }
        })
    }

    fn track_ids(catalog: &Catalog, album: &Album) -> Vec<u64> {
        album
            .tracks
            .iter()
            .map(|&index| catalog.track(index).id)
            .collect()
    }

    #[test]
    fn artist_playback_keeps_discs_together_and_respects_track_credits() {
        let mut raw = two_discs();
        let data = &mut raw["library"];
        data["artists"]["3"] = json!({"name":"Guest"});
        data["albums"]["30"] =
            json!({"name":"Earlier", "year":1990, "artist_id":1, "tracks":[301]});
        data["tracks"]["301"] = json!({"title":"Duet", "artist_id":3, "album_id":30,
                                      "track":1, "file":"/128/a/301"});
        // The guest sings one song on each disc and one on the earlier release.
        for id in ["102", "201"] {
            data["tracks"][id]["artist_id"] = json!(3);
        }
        let catalog = Catalog::new(Library::parse(&raw).unwrap());
        for (role, artist, set) in [
            (ArtistRole::Album, "An Artist", vec![101, 102, 201, 202]),
            (ArtistRole::Track, "Guest", vec![102, 201]),
        ] {
            let credits = catalog
                .artist_by_name(artist, role)
                .unwrap()
                .credits(role)
                .unwrap();
            let ids = |shuffle| {
                catalog
                    .artist_album_tracks(credits, shuffle)
                    .into_iter()
                    .map(|i| catalog.track(i).id)
                    .collect::<Vec<_>>()
            };
            let earlier_first = [&[301][..], &set].concat();
            let set_first = [&set[..], &[301]].concat();
            assert_eq!(ids(false), earlier_first);
            for _ in 0..16 {
                let queue = ids(true);
                assert!(queue == earlier_first || queue == set_first, "{queue:?}");
            }
        }
    }

    #[test]
    fn discography_sorts_the_open_artist_independently_of_the_albums_grid() {
        let mut raw = two_discs();
        raw["library"]["albums"]["30"] = json!({"name":"A first album", "year":1980,
            "rating":5, "artist_id":1, "tracks":[301]});
        raw["library"]["tracks"]["301"] = json!({"title":"New upload", "album_id":30, "artist_id":1,
            "uploaded_on":"2025-01-02", "file":"/128/a/301"});
        raw["library"]["artists"]["9"] = json!({"name":"Other artist"});
        raw["library"]["albums"]["90"] = json!({"name":"Elsewhere", "artist_id":9, "tracks":[901]});
        raw["library"]["tracks"]["901"] =
            json!({"title":"Other song", "album_id":90, "artist_id":9, "file":"/128/a/901"});
        let mut catalog = Catalog::new(Library::parse(&raw).unwrap());
        let global = catalog.album_order(AlbumSort::Random, false);
        let key = "an artist";
        for (sort, first) in [
            (AlbumSort::Title, 30),
            (AlbumSort::Year, 10),
            (AlbumSort::Added, 30),
            (AlbumSort::Rating, 30),
        ] {
            let forward = catalog.discography_order(key, sort, false, false).unwrap();
            let reverse = catalog.discography_order(key, sort, true, false).unwrap();
            assert_eq!(forward.album_artist_count, 2);
            assert_eq!(forward.albums.len(), 2);
            assert_eq!(catalog.albums[forward.albums[0]].id, first);
            assert_eq!(forward.albums[0], reverse.albums[1]);
        }
        let first = catalog
            .discography_order(key, AlbumSort::Random, false, false)
            .unwrap();
        let same = catalog
            .discography_order(key, AlbumSort::Random, false, false)
            .unwrap();
        assert!(Arc::ptr_eq(&first, &same));
        let next = catalog
            .discography_order(key, AlbumSort::Random, false, true)
            .unwrap();
        assert_ne!(first, next);
        assert!(Arc::ptr_eq(
            &global,
            &catalog.album_order(AlbumSort::Random, false)
        ));
        let other = catalog
            .discography_order("other artist", AlbumSort::Year, false, false)
            .unwrap();
        assert_eq!(other.albums, [catalog.album_index[&90]]);
    }

    #[test]
    fn library_count_excludes_playlist_folders_but_keeps_them_navigable() {
        let mut data = two_discs();
        data["library"]["playlists"] = json!({
            "11": {"name": "Mix", "tracks": [101]},
            "12": {"name": "Folder", "type": "folder", "tracks": [11]}
        });
        let catalog = Catalog::new(Library::parse(&data).unwrap());
        assert_eq!(catalog.playlist_count, 1);
        assert!(catalog.playlist_index(12).is_some());
    }

    #[test]
    fn playlist_cover_selection_is_lazy_bounded_and_follows_the_resolved_album() {
        let mut data = two_discs();
        // Both discs have different track artwork but share the album's cover (12).
        for (id, artwork) in [(31, 0), (32, 12), (33, 33), (34, 34), (35, 35), (36, 36)] {
            data["library"]["albums"][id.to_string()] = json!({"name": id.to_string()});
            data["library"]["tracks"][id.to_string()] = json!({
                "title": id.to_string(), "album_id": id, "artwork_id": artwork,
                "file": format!("/128/{id}"), "length": 10
            });
        }
        data["library"]["playlists"] = json!({
            "1": {"name": "Mix", "tracks": [99, 31, 201, 32, 101, 33, 33, 34, 35, 36]},
            "2": {"name": "No art", "tracks": [31]},
            "3": {"name": "Folder", "type": "folder", "tracks": [1, 2]}
        });
        let mut catalog = Catalog::new(Library::parse(&data).unwrap());
        let mix = catalog.playlist_index(1).unwrap();
        let no_art = catalog.playlist_index(2).unwrap();
        let folder = catalog.playlist_index(3).unwrap();
        assert!(catalog.open_playlist.is_none());
        assert!(catalog.playlist_detail(folder).is_none());
        assert_eq!(catalog.playlist_stats(mix), (9, 70.0));
        assert!(catalog.open_playlist.is_none());
        let detail = catalog.playlist_detail(mix).unwrap();
        assert_eq!(detail.covers, [12, 33, 34, 35]);
        let ids: Vec<_> = detail.tracks.iter().map(|&i| catalog.track(i).id).collect();
        assert_eq!(ids, [31, 201, 32, 101, 33, 33, 34, 35, 36]);
        assert_eq!(detail.seconds, 70.0);
        assert!(Arc::ptr_eq(&detail, &catalog.playlist_detail(mix).unwrap()));
        assert!(catalog.playlist_detail(no_art).unwrap().covers.is_empty());
        assert_eq!(Arc::strong_count(&detail), 1);
    }

    #[test]
    fn an_added_song_shows_in_the_playlist_and_its_totals() {
        let mut data = two_discs();
        data["library"]["playlists"] = json!({
            "1": {"name": "Mix", "tracks": [101]},
            "2": {"name": "Other", "tracks": [101]},
        });
        data["library"]["tracks"]["201"]["length"] = json!(10);
        let mut catalog = Catalog::new(Library::parse(&data).unwrap());
        let [mix, other] = [1, 2].map(|id| catalog.playlist_index(id).unwrap());
        assert_eq!(catalog.playlist_stats(mix), (1, 0.0));
        assert_eq!(catalog.playlist_stats(other), (1, 0.0));
        assert_eq!(catalog.playlist_detail(mix).unwrap().tracks.len(), 1);

        assert!(catalog.apply(&PlaylistChanges {
            from: catalog.library.stamp(),
            to: catalog.library.stamp(),
            playlists: vec![(1, vec![101, 201])],
        }));
        assert_eq!(catalog.playlist_stats(mix), (2, 10.0));
        assert_eq!(catalog.playlist_stats(other), (1, 0.0));
        let detail = catalog.playlist_detail(mix).unwrap();
        let ids: Vec<_> = detail.tracks.iter().map(|&i| catalog.track(i).id).collect();
        assert_eq!(ids, [101, 201]);
    }

    #[test]
    fn local_discs_share_album_navigation_counts_art_and_ordered_queue() {
        let mut catalog = Catalog::new(Library::parse(&two_discs()).unwrap());
        assert_eq!(catalog.albums.len(), 1);
        assert_eq!(catalog.album_index[&10], catalog.album_index[&20]);
        let album = &catalog.albums[0];
        assert_eq!(
            (album.id, album.artwork, album.rating, album.year),
            (10, 12, 4, 1998)
        );
        assert_eq!(
            album
                .discs
                .iter()
                .map(|d| (d.number, d.start))
                .collect::<Vec<_>>(),
            [(1, 0), (2, 2)]
        );
        assert_eq!(track_ids(&catalog, album), [101, 102, 201, 202]);
        let mut queue = crate::gui::queue::Queue::default();
        queue.replace(
            album
                .tracks
                .iter()
                .map(|&i| catalog.track(i).clone())
                .collect(),
            Some(0),
            false,
        );
        assert_eq!(
            queue
                .items
                .iter()
                .map(|entry| entry.track.id)
                .collect::<Vec<_>>(),
            [101, 102, 201, 202]
        );
        let before = catalog.track(catalog.track_index(102).unwrap());
        let after = catalog.track(catalog.track_index(201).unwrap());
        assert_ne!(before.album_id, after.album_id);
        assert_eq!(catalog.album_slot(before), catalog.album_slot(after));
        assert_eq!(
            catalog.album_genres(0).collect::<Vec<_>>(),
            ["Rock", "Soul"]
        );
        assert_eq!(catalog.search("one album").albums.len(), 1);
        for kind in [BrowseKind::Genres, BrowseKind::Tags, BrowseKind::Years] {
            assert_eq!(catalog.groups(kind)[0].albums, 1);
        }
        assert_eq!(
            catalog.group_album_slots(&BrowseGroup::Tag("Both".into())),
            HashSet::from([0])
        );
    }

    #[test]
    fn local_grouping_keeps_conflicting_editions_and_duplicate_disc_numbers_separate() {
        for (field, value) in [
            ("year", json!(2001)),
            ("disc", json!(1)),
            ("artist_id", json!(345)),
            ("artists_additional", json!([{"artist_id":50}])),
        ] {
            let mut raw = two_discs();
            raw["library"]["albums"]["20"][field] = value;
            assert_eq!(
                Catalog::new(Library::parse(&raw).unwrap()).albums.len(),
                2,
                "{field}"
            );
        }
        let mut raw = two_discs();
        raw["library"]["tracks"]["202"]["uploaded_on"] = json!("2020-06-02");
        assert_eq!(Catalog::new(Library::parse(&raw).unwrap()).albums.len(), 2);
    }

    #[test]
    fn compilations_use_the_primary_album_credit_and_count_combined_discs_once() {
        let mut raw = two_discs();
        raw["combine_sets"] = json!(true);
        let library = &mut raw["library"];
        library["artists"]["2"] = json!({"name":"A Guest"});
        library["artists"]["3"] = json!({"name":"Various Artists"});
        library["albums"]["90"] = json!({
            "name":"Various Artists Box", "artist_id":0, "tracks":[101,102,201,202],
        });
        library["albums"]["30"] = json!({"name":"Label Sampler", "artist_id":3});
        library["albums"]["40"] = json!({
            "name":"Guest Appearances", "artist_id":1, "artists_additional":[{"artist_id":3}],
        });
        library["albums"]["50"] = json!({"name":"Missing Album Artist"});
        for (id, album, artist) in [(301, 30, 2), (401, 40, 2), (501, 50, 1), (502, 50, 2)] {
            library["tracks"][id.to_string()] = json!({
                "title":"Song", "artist_id":artist, "album_id":album, "file":format!("/128/a/{id}"),
            });
        }
        let catalog = Catalog::new(Library::parse(&raw).unwrap());
        assert_eq!(catalog.compilation_count(), 2);
        assert_eq!(
            catalog.group_album_slots(&BrowseGroup::Compilations),
            HashSet::from([catalog.album_index[&30], catalog.album_index[&90]])
        );
        assert_eq!(catalog.album_index[&20], catalog.album_index[&90]);
        assert_eq!(
            catalog.albums[catalog.album_index[&50]].artist,
            "Various Artists"
        );
    }

    #[test]
    fn native_container_keeps_one_cover_with_or_without_source_rows() {
        for keep_sources in [true, false] {
            let mut raw = two_discs();
            raw["combine_sets"] = json!(true);
            raw["library"]["albums"]["90"] = json!({
                "name":"Combined album", "artist_id":1, "year":1998,
                "rating":3, "tracks":[201,202,101,102],
            });
            if !keep_sources {
                let albums = raw["library"]["albums"].as_object_mut().unwrap();
                albums.remove("10");
                albums.remove("20");
                for (id, position) in [
                    ("101", "1-01"),
                    ("102", "1-02"),
                    ("201", "2-01"),
                    ("202", "2-02"),
                ] {
                    raw["library"]["tracks"][id]["track"] = json!(position);
                }
            }
            let library = Library::parse(&raw).unwrap();
            let mut library: Library =
                serde_json::from_value(serde_json::to_value(library).unwrap()).unwrap();
            library.prepare();
            let mut catalog = Catalog::new(library);
            assert_eq!(catalog.albums.len(), 1);
            let album = &catalog.albums[0];
            assert_eq!(
                (album.id, album.name.as_str(), album.rating),
                (90, "Combined album", 3)
            );
            assert_eq!(
                album
                    .discs
                    .iter()
                    .map(|d| (d.number, d.start))
                    .collect::<Vec<_>>(),
                [(1, 0), (2, 2)]
            );
            assert_eq!(track_ids(&catalog, album), [101, 102, 201, 202]);
            assert_eq!(catalog.album_index[&20], 0);
            assert_eq!(
                catalog.album_genres(0).collect::<Vec<_>>(),
                ["Rock", "Soul"]
            );
            assert_eq!(
                catalog.group_album_slots(&BrowseGroup::Genre("Soul".into())),
                HashSet::from([0])
            );
            assert_eq!(catalog.groups(BrowseKind::Years)[0].tracks, 4);
        }
    }

    #[test]
    fn numeric_positions_require_complete_blocks_and_the_native_setting() {
        let mut raw = two_discs();
        raw["library"]["albums"] = json!({
            "90":{"name":"Combined album", "artist_id":1, "tracks":[202,101,201,102], "year":1998}
        });
        for id in ["101", "102", "201", "202"] {
            raw["library"]["tracks"][id]["album_id"] = json!(90);
            raw["library"]["tracks"][id]["track"] = json!(id.parse::<u64>().unwrap());
        }
        let parse = |value: &serde_json::Value| Catalog::new(Library::parse(value).unwrap());
        assert!(parse(&raw).albums[0].discs.is_empty());
        raw["combine_sets"] = json!(true);
        let catalog = parse(&raw);
        let album = &catalog.albums[0];
        assert_eq!(album.discs.len(), 2);
        assert!(album.discs.iter().all(|d| d.encoded));
        assert_eq!(track_ids(&catalog, album), [101, 102, 201, 202]);
        assert_eq!(catalog.track(album.tracks[2]).number, 201);
        for invalid in [json!(203), json!(201), json!("202")] {
            raw["library"]["tracks"]["202"]["track"] = invalid;
            assert!(parse(&raw).albums[0].discs.is_empty());
        }
    }

    #[test]
    fn native_containers_with_ambiguous_membership_preserve_all_source_tracks() {
        let mut raw = two_discs();
        raw["combine_sets"] = json!(true);
        raw["library"]["albums"]["90"] = json!({"name":"Parent", "tracks":[101,102,201,202]});
        raw["library"]["albums"]["91"] = json!({"name":"Other parent", "tracks":[201]});
        let catalog = Catalog::new(Library::parse(&raw).unwrap());
        assert_eq!(catalog.albums.len(), 2);
        assert_eq!(
            catalog
                .albums
                .iter()
                .map(|album| album.tracks.len())
                .sum::<usize>(),
            4
        );
    }

    fn sample() -> Catalog {
        let library = Library::parse(&json!({
            "library": {
                "artists": {"map": {"name": 0}, "1": ["The Cure"], "2": ["Björk"], "3": ["Guest"]},
                "albums": {"map": {"name": 0, "artist_id": 1, "year": 2, "rating": 3},
                           "10": ["Disintegration", 1, 1989, 3], "20": ["Debut", 2, 1993, 5]},
                "tracks": {
                    "map": {"title": 0, "artist_id": 1, "album_id": 2, "file": 3, "track": 4, "artwork_id": 5, "length": 6, "genre": 7, "genres_additional": 8, "uploaded_on": 9},
                    "1": ["Plainsong", 1, 10, "/128/a/1", 1, 0, 312, "Rock", ["Rock", "Pop;Rock"], "2018-04-01"],
                    "2": ["Pictures of You", 1, 10, "/128/a/2", 2, 55, 448, "Rock", [], "2022-04-01"],
                    "3": ["Human Behaviour", 2, 20, "/128/a/3", 1, 66, 252, "Pop", ["Rock"], "2019-10-01"],
                    "4": ["Venus as a Boy", 3, 20, "/128/a/4", 3, 0, 281, "Électro Pop", [], "2019-10-01"]
                },
                "tags": {"1": {"name": "Favorites", "tracks": [1, 1, 3, 999]}}
            }
        }))
        .unwrap();
        Catalog::new(library)
    }

    #[test]
    fn home_recommends_related_unplayed_albums_and_uses_native_ratings() {
        let mut catalog = sample();
        let cure = catalog.album_index[&10];
        let bjork = catalog.album_index[&20];
        let recommendation = catalog.home_recommendation(&[cure], false).unwrap();
        assert_eq!(recommendation.seed, cure);
        assert_eq!(recommendation.albums, [bjork]);
        let cached = catalog.home_recommendation(&[cure], false).unwrap();
        assert!(Arc::ptr_eq(&recommendation, &cached));
        assert!(catalog.home_recommendation(&[cure, bjork], false).is_none());
        assert_eq!(catalog.five_star_albums(12), [bjork]);
    }

    #[test]
    fn playlist_search_returns_positions_including_repeated_occurrences() {
        let c = sample();
        let indices: Vec<_> = [1, 4, 2, 4, 3].map(|id| c.track_index(id).unwrap()).into();
        assert_eq!(c.match_song_positions(&indices, "  bjork   VENUS "), [1, 3]);
        assert_eq!(c.match_song_positions(&indices, "disintegration"), [0, 2]);
        assert!(
            c.match_song_positions(&indices, "nothing like this")
                .is_empty()
        );
    }

    #[test]
    fn filtered_song_order_keeps_sorting_and_uses_matching_durations() {
        let mut catalog = sample();
        let (oldest, duration) = catalog.filtered_song_order(SongSort::Added, false, "cure");
        let (newest, _) = catalog.filtered_song_order(SongSort::Added, true, "cure");
        let ids = |rows: &[usize]| {
            rows.iter()
                .map(|&row| catalog.track(row).id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&oldest), [1, 2]);
        assert_eq!(ids(&newest), [2, 1]);
        assert_eq!(duration, 760.0);

        let (empty, duration) = catalog.filtered_song_order(SongSort::Added, true, "no match");
        assert!(empty.is_empty());
        assert_eq!(duration, 0.0);
        let (all, duration) = catalog.filtered_song_order(SongSort::Added, true, " ");
        assert_eq!(all.len(), 4);
        assert_eq!(duration, catalog.total_seconds);
    }

    #[test]
    fn album_chips_resolve_merged_disc_tags_to_the_existing_browse_group() {
        let c = Catalog::new(Library::parse(&two_discs()).unwrap());
        let index = c.album_index[&10];
        assert_eq!(c.album_tags(index).collect::<Vec<_>>(), ["Both"]);
        assert!(
            c.group_album_slots(&BrowseGroup::Tag("Both".into()))
                .contains(&index)
        );
        assert!(
            c.group_album_slots(&BrowseGroup::Year(1998))
                .contains(&index)
        );
    }

    #[test]
    fn favourites_and_discovery_use_album_credits_and_existing_albums() {
        let c = sample();
        let role = ArtistRole::Album;
        let favs = ["guest", "bjork", "missing", "bjork"].map(String::from);
        let slots = c.favourite_artist_slots(&favs);
        assert_eq!(slots.len(), 1);
        assert_eq!(c.artists[slots[0]].name, "Björk");
        let debut = c.album_index[&20];
        let found = c.local_discovery("the cure", role);
        assert_eq!(found, [(debut, "Shared genres: Rock".to_owned())]);
        let remote = ["The Cure", "Björk", "Guest", "Bj", "unknown"].map(String::from);
        assert_eq!(
            c.similar_artist_albums("the cure", role, &remote),
            [(debut, "Similar artist · Björk".to_owned())]
        );
    }

    #[test]
    fn groups_albums_with_cover_year_and_album_artist() {
        let catalog = sample();
        assert_eq!(catalog.albums.len(), 2);
        let cure = &catalog.albums[catalog.album_index[&10]];
        assert_eq!(cure.artist, "The Cure");
        assert_eq!((cure.year, cure.artwork, cure.tracks.len()), (1989, 55, 2));
        let debut = &catalog.albums[catalog.album_index[&20]];
        assert_eq!(debut.artist, "Björk");
        assert_eq!(format_time(cure.seconds), "12:40");
    }

    #[test]
    fn artists_include_guests_and_ignore_a_leading_the_when_sorting() {
        let mut catalog = sample();
        let names: Vec<&str> = catalog.artists.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Björk", "The Cure", "Guest"]);
        let guest = catalog.artist_by_name("guest", ArtistRole::Track).unwrap();
        assert_eq!(guest.credits(ArtistRole::Track).unwrap().albums.len(), 1);
        assert!(catalog.artist_by_name("guest", ArtistRole::Album).is_none());
        let by_title = catalog.song_order(SongSort::Title, false);
        assert_eq!(catalog.track(by_title[0]).title, "Human Behaviour");
        let newest = catalog.album_order(AlbumSort::Year, false);
        assert_eq!(catalog.albums[newest[0]].name, "Debut");
    }

    #[test]
    fn song_upload_order_uses_time_and_places_unknown_dates_last_in_both_directions() {
        let raw = serde_json::json!({"library": {
            "artists": {},
            "albums": {},
            "tracks": {
                "10": {"title":"Morning", "file":"/128/fixture/10", "year":2024,
                       "uploaded_on":"2025-01-03", "uploaded_time":"08:15:00"},
                "20": {"title":"No date", "file":"/128/fixture/20", "year":2026},
                "30": {"title":"Evening", "file":"/128/fixture/30", "year":1980,
                       "uploaded_on":"2025-01-03", "uploaded_time":"20:15:00"},
                "40": {"title":"Invalid date", "file":"/128/fixture/40",
                       "uploaded_on":"2025-02-29"}
            }
        }});
        let mut catalog = Catalog::new(Library::parse(&raw).unwrap());
        for (descending, expected) in [(true, [30, 10]), (false, [10, 30])] {
            let order = catalog.song_order(SongSort::Added, descending);
            let ids: Vec<_> = order.iter().map(|&index| catalog.track(index).id).collect();
            assert_eq!(ids[..2], expected);
            assert!(
                order[2..]
                    .iter()
                    .all(|&index| catalog.track(index).added == 0)
            );
        }

        let old_track = catalog.track(catalog.track_index(10).unwrap());
        assert_eq!(added_date(old_track.added).as_deref(), Some("2025-01-03"));
        assert_eq!(added_label(old_track.added).as_deref(), Some("3 Jan 2025"));
        assert_eq!(added_label(0), None);
        let mut cached = serde_json::to_value(old_track).unwrap();
        cached.as_object_mut().unwrap().remove("added");
        assert_eq!(serde_json::from_value::<Track>(cached).unwrap().added, 0);
    }

    #[test]
    fn home_shelves_list_played_and_added_albums_once_and_pick_distinct_albums() {
        let mut catalog = sample();
        let (cure, bjork) = (catalog.album_index[&10], catalog.album_index[&20]);
        // Most recent first, each album once, unknown songs skipped.
        assert_eq!(catalog.recent_albums(&[3, 999, 1, 4, 2], 10), [bjork, cure]);
        assert_eq!(catalog.recent_albums(&[2, 3], 1), [cure]);
        assert!(catalog.recent_albums(&[], 10).is_empty());

        // Disintegration has the newest upload (2022), Debut 2019.
        assert_eq!(catalog.recently_added(10), [cure, bjork]);
        assert_eq!(catalog.recently_added(1), [cure]);

        let mut undated = json!({"library": {
            "artists": {}, "albums": {"10": {"name": "No date"}},
            "tracks": {"1": {"title": "Song", "album_id": 10, "file": "/128/a/1"}}
        }});
        assert!(
            Catalog::new(Library::parse(&undated).unwrap())
                .recently_added(10)
                .is_empty()
        );
        undated["library"]["tracks"]["1"]["uploaded_on"] = json!("2024-05-06");
        assert_eq!(
            Catalog::new(Library::parse(&undated).unwrap()).recently_added(10),
            [0]
        );

        for _ in 0..20 {
            let mut picks = catalog.random_albums(10);
            picks.sort_unstable();
            assert_eq!(picks, [0, 1]);
        }
        assert_eq!(catalog.random_albums(1).len(), 1);
        assert!(catalog.random_albums(0).is_empty());
    }

    #[test]
    fn album_sort_keeps_release_year_distinct_from_upload_and_reverses() {
        let mut catalog = sample();
        for (sort, first) in [
            (AlbumSort::Artist, 20),
            (AlbumSort::Title, 20),
            (AlbumSort::Year, 20),
            (AlbumSort::Added, 10),
            (AlbumSort::Rating, 20),
        ] {
            let forward = catalog.album_order(sort, false);
            let reverse = catalog.album_order(sort, true);
            assert_eq!(catalog.albums[forward[0]].id, first);
            assert_eq!(forward[0], reverse[1]);
        }
        let cure = &catalog.albums[catalog.album_index[&10]];
        assert_eq!(
            cure.sort_detail(AlbumSort::Added).as_deref(),
            Some("Added 1 Apr 2022")
        );
        assert_eq!(
            cure.sort_detail(AlbumSort::Rating).as_deref(),
            Some("Rating 3/5")
        );
        let mut missing_year = sample();
        let index = missing_year.album_index[&20];
        missing_year.albums[index].year = 0;
        for reversed in [true, false] {
            assert_eq!(
                missing_year.album_order(AlbumSort::Year, reversed)[1],
                index
            );
        }
        let old: AlbumSort = serde_json::from_str("\"Newest\"").unwrap();
        assert_eq!(old, AlbumSort::Year);
        assert!(old.descending(false));
    }

    #[test]
    fn random_album_order_stays_put_until_explicit_reshuffle() {
        let mut catalog = sample();
        let first = catalog.album_order(AlbumSort::Random, false);
        assert!(Arc::ptr_eq(
            &first,
            &catalog.album_order(AlbumSort::Random, false)
        ));
        catalog.reshuffle_albums();
        let next = catalog.album_order(AlbumSort::Random, false);
        assert_ne!(first, next);
        assert_eq!(
            next.iter().copied().collect::<HashSet<_>>(),
            HashSet::from([0, 1])
        );
    }

    #[test]
    fn browse_cards_count_distinct_active_members_and_preserve_labels() {
        let mut catalog = sample();
        let genres = catalog.groups(BrowseKind::Genres);
        let by_tracks = GroupSummary::order(genres, "", BrowseSort::Tracks, true);
        let rock = &genres[by_tracks[0]];
        assert_eq!(
            (rock.name.as_str(), rock.albums, rock.tracks),
            ("Rock", 2, 3)
        );
        assert!(genres.iter().any(|group| group.name == "Pop;Rock"));
        let matched = GroupSummary::order(genres, "electro pop", BrowseSort::Name, false);
        assert_eq!(matched.len(), 1);
        assert_eq!(genres[matched[0]].name, "Électro Pop");
        // Reversed counts still list equal counts by name.
        let fewest = GroupSummary::order(genres, "", BrowseSort::Tracks, false);
        assert_eq!(genres[*fewest.last().unwrap()].name, "Rock");
        let counts: Vec<_> = fewest.iter().map(|&i| genres[i].tracks).collect();
        assert!(counts.is_sorted());
        for pair in fewest.windows(2) {
            let (a, b) = (&genres[pair[0]], &genres[pair[1]]);
            if a.tracks == b.tracks {
                assert!(a.search <= b.search);
            }
        }
        let tag = &catalog.groups(BrowseKind::Tags)[0];
        assert_eq!((tag.albums, tag.tracks), (2, 2));
        let years = catalog.groups(BrowseKind::Years);
        let by_year = GroupSummary::order(years, "", BrowseSort::Name, true);
        let latest = &years[by_year[0]];
        assert_eq!((latest.year(), latest.albums, latest.tracks), (1993, 1, 2));
        assert!(!BrowseSort::Tracks.descending(false, true));
        assert!(BrowseSort::Name.descending(true, false));
        assert!(!BrowseSort::Name.descending(false, false));
    }

    #[test]
    fn browse_groups_resolve_to_unique_albums_and_open_the_complete_album() {
        let catalog = sample();
        let cure = catalog.album_index[&10];
        let debut = catalog.album_index[&20];
        assert_eq!(
            catalog.album_genres(cure).collect::<Vec<_>>(),
            ["Pop;Rock", "Rock"]
        );
        assert_eq!(
            catalog.group_album_slots(&BrowseGroup::Genre("Pop;Rock".into())),
            HashSet::from([cure]),
        );
        assert_eq!(catalog.albums[cure].tracks.len(), 2);
        assert_eq!(
            catalog.group_album_slots(&BrowseGroup::Tag("Favorites".into())),
            HashSet::from([cure, debut]),
        );
        assert_eq!(
            catalog.group_album_slots(&BrowseGroup::Year(1993)),
            HashSet::from([debut])
        );
        assert!(
            catalog
                .group_album_slots(&BrowseGroup::Tag("missing".into()))
                .is_empty()
        );
    }

    #[test]
    fn search_matches_every_word_without_accents() {
        let catalog = sample();
        // The album artist is searchable too.
        let results = catalog.search("bjork venus");
        assert_eq!(results.tracks.len(), 1);
        assert_eq!(
            results.via_album_artist, 0,
            "found through the album artist"
        );
        let results = catalog.search("bjork");
        assert_eq!(
            results.via_album_artist, 1,
            "Human Behaviour is Björk's own"
        );
        assert_eq!(results.top, Some(TopResult::Artist(results.artists[0])));
        let results = catalog.search("bjork human");
        assert_eq!(results.tracks.len(), 1);
        assert_eq!(catalog.search("debut").albums.len(), 1);
        assert_eq!(count(12345, "song", "songs"), "12,345 songs");
    }

    #[test]
    fn an_artist_on_top_leads_the_songs_with_its_own() {
        let catalog = Catalog::new(
            Library::parse(&json!({"library": {
                "artists": {"map": {"name": 0}, "1": ["Morphine"], "2": ["The Cure"]},
                "albums": {"map": {"name": 0, "artist_id": 1}, "10": ["Yes", 1], "20": ["Wish", 2]},
                "tracks": {
                    "map": {"title": 0, "artist_id": 1, "album_id": 2, "file": 3},
                    "1": ["Cure for Pain", 1, 10, "/128/a/1"],
                    "2": ["Friday I'm in Love", 2, 20, "/128/a/2"],
                    "3": ["High", 2, 20, "/128/a/3"]
                }
            }}))
            .unwrap(),
        );
        let results = catalog.search("the cure");
        assert!(matches!(results.top, Some(TopResult::Artist(_))));
        let titles: Vec<_> = results
            .tracks
            .iter()
            .map(|&i| catalog.track(i).title.as_str())
            .collect();
        assert_eq!(titles, ["Friday I'm in Love", "High"]);
        let results = catalog.search("cure");
        let titles: Vec<_> = results
            .tracks
            .iter()
            .map(|&i| catalog.track(i).title.as_str())
            .collect();
        assert_eq!(titles, ["Friday I'm in Love", "High", "Cure for Pain"]);
    }

    #[test]
    fn artists_filter_and_sort_in_both_directions_or_reshuffle_current_results() {
        let catalog = sample();
        let role = ArtistRole::Track;
        let ascending = catalog.artist_order(role, "", ArtistSort::Name, None);
        let descending = catalog.artist_order(role, "", ArtistSort::ReverseName, None);
        assert!(ascending.iter().eq(descending.iter().rev()));
        assert_eq!(catalog.artists[ascending[0]].name, "Björk");
        assert_eq!(
            catalog.artist_order(role, " Bjork ", ArtistSort::Name, None),
            [ascending[0]]
        );
        let order = catalog.artist_order(role, "e", ArtistSort::Random, None);
        assert_eq!(order.len(), 2);
        let reshuffled = catalog.artist_order(role, "e", ArtistSort::Random, Some(&order));
        assert!(order.iter().eq(reshuffled.iter().rev()));
        assert!(
            catalog
                .artist_order(role, "no such artist", ArtistSort::Random, None)
                .is_empty()
        );
    }

    #[test]
    fn album_and_track_artists_keep_independent_memberships_and_performer_roles() {
        let library = Library::parse(&json!({
            "library": {
                "artists": {"map": {"name": 0}, "1": ["Both roles"], "2": ["Singer"],
                            "3": ["Band credit"], "4": ["A composer"], "5": ["Album collaborator"]},
                "albums": {
                    "map": {"name": 0, "artist_id": 1, "artists_additional": 2},
                    "10": ["Credited album", 1, [[5, "", "artist"]]],
                    "20": ["Guest appearance", 2, []],
                    "30": ["Compilation", 0, []]
                },
                "tracks": {
                    "map": {"title": 0, "artist_id": 1, "album_id": 2, "file": 3, "artists_additional": 4,
                            "artists_additional_map": {"type": 0, "artist_id": 1}},
                    "1": ["Album song", 2, 10, "/128/a/1", []],
                    "2": ["Collaboration", 2, 20, "/128/a/2",
                            [["artist", 1], ["band", 3], ["artist", 1], ["composer", 4]]],
                    "3": ["Other song", 2, 20, "/128/a/3", []],
                    "4": ["Compilation song", 2, 30, "/128/a/4", []]
                }
            }
        })).unwrap();
        let mut library: Library =
            serde_json::from_value(serde_json::to_value(library).unwrap()).unwrap();
        library.prepare();
        let mut catalog = Catalog::new(library);
        let discography = catalog
            .discography_order("both roles", AlbumSort::Title, false, false)
            .unwrap();
        assert_eq!(discography.album_artist_count, 1);
        assert_eq!(
            discography.albums,
            [catalog.album_index[&10], catalog.album_index[&20]]
        );
        let guest = catalog
            .discography_order("band credit", AlbumSort::Title, false, false)
            .unwrap();
        assert_eq!(guest.album_artist_count, 0);
        assert_eq!(guest.albums, [catalog.album_index[&20]]);
        let artist = catalog
            .artist_by_name("Both roles", ArtistRole::Album)
            .unwrap();
        let albums = artist.credits(ArtistRole::Album).unwrap();
        let tracks = artist.credits(ArtistRole::Track).unwrap();
        assert_eq!(albums.albums, [catalog.album_index[&10]]);
        assert_eq!(tracks.albums, [catalog.album_index[&20]]);
        assert_eq!(
            albums
                .tracks
                .iter()
                .map(|&index| catalog.track(index).id)
                .collect::<Vec<_>>(),
            [1]
        );
        assert_eq!(
            tracks
                .tracks
                .iter()
                .map(|&index| catalog.track(index).id)
                .collect::<Vec<_>>(),
            [2]
        );
        assert_eq!(catalog.artist_count(ArtistRole::Album), 4);
        assert_eq!(catalog.artist_count(ArtistRole::Track), 3);
        assert!(
            catalog
                .artist_by_name("Album collaborator", ArtistRole::Album)
                .is_some()
        );
        assert!(
            catalog
                .artist_by_name("Album collaborator", ArtistRole::Track)
                .is_none()
        );
        assert!(
            catalog
                .artist_by_name("Band credit", ArtistRole::Track)
                .is_some()
        );
        assert!(
            catalog
                .artist_by_name("Band credit", ArtistRole::Album)
                .is_none()
        );
        assert!(
            catalog
                .artist_by_name("A composer", ArtistRole::Track)
                .is_none()
        );
        assert!(
            catalog
                .artist_by_name("Various Artists", ArtistRole::Album)
                .is_some()
        );
    }
}
