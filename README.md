<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/banner-dark.svg">
    <img src="assets/banner-light.svg" width="840" alt="Tagcast Lite: Just press play. Put on a favourite album, queue the next one and follow the lyrics.">
  </picture>
</p>

<p align="center"><b>Lightweight desktop player for iBroadcast.</b></p>
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/ibroadcast-dark-compact-powered.svg">
    <img src="assets/ibroadcast-light-compact-powered.svg" width="220" alt="Powered by iBroadcast">
  </picture><br>
  <small>Independent app by Cyberdelia</small>
</p>
<p align="center">
  <a href="https://github.com/cyberdeliaAI/tagcast-lite/actions/workflows/build.yml"><img src="https://github.com/cyberdeliaAI/tagcast-lite/actions/workflows/build.yml/badge.svg" alt="Native builds"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2e7d4f" alt="MIT license"></a>
</p>

Tagcast Lite brings your [iBroadcast](https://www.ibroadcast.com/) music library,
queue and playback controls together in one native player. Downloads
include the player and audio decoders. First-time sign-in opens in your browser.

## Download and install

Choose a package from the [latest GitHub release](https://github.com/cyberdeliaAI/tagcast-lite/releases/latest).
The release includes SHA-256 checksums for the four archives. See the [changelog](CHANGELOG.md) for what’s new.

| Platform | Requirements | Install and open |
| --- | --- | --- |
| macOS | Apple Silicon or Intel, macOS 11 or later. Release builds are tested on macOS 15. | Extract the matching ZIP, move **Tagcast Lite.app** to Applications, and open it. Both builds are Developer ID signed and notarized by Apple. |
| Windows | 64-bit Windows on x64 with the [Microsoft Visual C++ v14 Redistributable (x64)](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist). | Extract the ZIP and open `tagcast-player.exe`. The executable is unsigned, so Windows may show a SmartScreen prompt. |
| Linux | x86-64 with glibc 2.39 or later, a graphical desktop with OpenGL, and the ALSA, D-Bus, OpenSSL 3, and XKB runtime libraries. Ubuntu 24.04 is the release build and test environment. | Extract the TAR.GZ and run `./tagcast-player` from the extracted directory. |

### Homebrew on macOS

With [Homebrew](https://brew.sh/) installed, run:

```sh
brew install --cask cyberdeliaAI/apps/tagcast-lite
```

Homebrew selects the matching Mac download and verifies its checksum. Open
**Tagcast Lite** from Applications. If you installed the app manually, quit it and
move it aside before installing through Homebrew. To update, quit the app and run:

```sh
brew upgrade --cask cyberdeliaAI/apps/tagcast-lite
```

The cask is maintained in the [Cyberdelia Homebrew tap](https://github.com/cyberdeliaAI/homebrew-apps).

## Screenshots

Screenshots from Tagcast Lite v0.7.0.

![Home with recently played and recently added albums, library counts and playback controls](docs/screenshots/v0.7.0/home.webp)

### Now playing

![Now playing with album artwork, the play queue, synced lyrics and the Expand lyrics button](docs/screenshots/v0.7.0/now-playing.webp)

### Playlists

![Searchable playlist grid with cover art, song counts, playing times and a Grid or List switch](docs/screenshots/v0.7.0/playlists.webp)

<details>
<summary>More screenshots</summary>

### Expanded lyrics

![Expanded lyrics with the current line highlighted, a Follow switch and playback controls](docs/screenshots/v0.7.0/expanded-lyrics.webp)

### Albums

![Album grid in random order with large cover art](docs/screenshots/v0.7.0/albums.webp)

### Browse by genre

![Searchable genre cards sorted by album count](docs/screenshots/v0.7.0/genres.webp)

### Browse by year

![Release years grouped by decade, with collection counts and decade shortcuts](docs/screenshots/v0.7.0/years.webp)

### Artists

![Artist grid with round portraits and the Amber theme](docs/screenshots/v0.7.0/artists.webp)

### Artist discography

![Joe Cocker’s artist page with albums sorted by year and playback actions](docs/screenshots/v0.7.0/artist-albums.webp)

### Artist biography

![About tab on Joe Cocker’s artist page](docs/screenshots/v0.7.0/artist-about.webp)

### Album actions

![Album menu on ABC’s artist page with playback, queue and favourites actions](docs/screenshots/v0.7.0/artist-album-menu.webp)

</details>

## Using it

Click **Sign in with iBroadcast**, then **Open iBroadcast** to approve Tagcast Lite
in your browser. Compare the code shown in Lite with the one in your browser, or enter
it if iBroadcast asks. The player requests library and account read access and
library write access for adding songs to playlists. After that it opens straight into your
library from a verified, account-bound local copy and checks iBroadcast for changes in the background. Older sign-ins are bound to their account after their first successful status response.

When upgrading from 0.3.6 or earlier, sign in once to authorize Tagcast Lite's
own iBroadcast registration. Use the same iBroadcast account to access your
locally saved favourites, queue and listening history.

- **Home** shows recently played and recently added albums, five-star albums and random
  picks. **Recommended albums** uses genres shared with a recently played album, based on your
  own library. **Refresh** finds a different selection. Open genres or release years from your
  recent listening, or choose **Show all** for the listening history or newest uploads.
  **Continue listening** offers albums you left halfway in the last 30 days, and its play
  button goes on with the song where you stopped. **Not heard in a while** brings back
  albums you last heard 30 days ago or longer. Both appear once there is something in them.
  Right-click an album for the queue commands.
- **Local mixes:** choose **New mix** on Home or Browse to combine a genre, release years
  and a minimum iBroadcast album rating. Saved mixes appear on Home for the signed-in
  account. Opening one finds songs in the current library and leaves the queue in place.
  Use **More** on the page of a mix to rename or delete it.
- **Sidebar:** Listen (Home, Now playing, Favourites, Recently played, Browse, Playlists)
  sits above Library (Songs, Albums, Compilations, Artists). **Compilations** shows albums
  with **Various Artists** as their album artist. Drag the sidebar's edge to resize it,
  or hide it with the sidebar button at its top (⌥⌘S). A chevron at the bottom
  shows when more items are below. Browse by genre, tag or year.
  Search finds artists, albums, songs and playlists as you type; ⌘K jumps to it.
- **Search:** the All tab shows the top result, the best four songs, the
  artists with their roles, a row of albums and matching playlists; Show all
  opens the matching tab. Songs whose title or artist match come first; songs
  found only through their album artist come last and say so. The Songs tab
  draws more songs as you scroll. **Play** and **Shuffle** use up to the first
  1,000 matches and show how many songs are included.
- **Playlists:** search playlists by name and view them in a grid or a list. The overview
  shows custom covers, song counts and durations. Open a playlist to see its iBroadcast
  description when available. If it has no usable custom cover, Lite shows up to four
  different album covers in track order. The search inside a playlist filters by song title,
  artist or album. Playing a match starts at that occurrence in the original playlist.
- **Artists:** everyone credited on a song. Turn on **Only album artists** to list album
  credits instead. Search the artist grid, click Name again to reverse the order or
  click Random to reshuffle. Artist portraits come from iBroadcast where available.
  Open an artist and switch between **Albums**, **Songs**, **About** and **Similar**.
  **Albums** shows releases credited to the album artist under **As album artist**,
  followed by **Appears on** for other releases with their credited songs. Both
  sections start with the newest releases and remember the selected sort by title,
  year, date added, rating or random order. **Shuffle** mixes songs. **Shuffle albums** mixes whole
  albums and keeps their disc and track order. On narrow windows, find it under
  **More**, alongside **Play in release order**. On a track artist page these
  playback commands include only the songs credited to that artist. Search within the
  **Songs** tab, or star an album artist to find them under **Favourites → Artists**.
  Artist favourites are saved on this computer for your iBroadcast account.
- **Albums:** click a cover to open it. Hover a cover and click its
  play button to play it right away.
  Click the release year, a genre or a #tag to see the other albums in that group. Beside
  the songs, a Details card lists the release year, an edition note all songs
  share (such as "2010 Remaster"), the file format, length, upload date and
  rating, with more albums by the same artist below it. On a narrow window
  they move under the songs.
  Multi-disc sets have one cover and a
  section for each disc. Play follows disc and track order. Lite uses combined
  sets returned by iBroadcast and can group matching separate discs locally.
  The Albums sort buttons switch between
  artist, title, release year, date added, iBroadcast rating and random order.
  The button next to them reverses the order, or reshuffles. Sorting by artist
  or title adds a heading per letter, and by year a heading per year, with a
  jump index of letters or decades on the right. S, M and L set the cover size
  for albums and artists. Date Added and Rating show the values below the covers.
- **Browse:** Genres, Tags and Years have searchable cards with album and
  track counts. Years sorted by year fall into decades, and each year has a
  bar for its number of albums. Open a card to browse or play the matching albums.
- **Songs:** filter by title, artist or album. Play, Shuffle and queue commands use the
  filtered list while a search is active. Double-click to play from that song.
  Hover a song for its play
  button, a star for Favourites and ⋯ for Play next, Add to queue, Go to album
  and Go to artist; right-click gives the same menu. Edition notes such as
  "(2010 Remaster)" are dimmed. On the song that is playing, the button pauses and
  resumes. With the keyboard, Tab moves between songs, Enter plays the focused song
  and ⋯ opens its menu. Click a column header in Songs to sort, drag the
  edge between two columns to resize them, and choose **⋯** or right-click the header
  to show or hide Artist, Album, Year and Date Added. Songs hides Year and then Date
  Added as the table narrows, and restores them as space allows. Pin Date Added in the
  column menu to keep it visible on narrow lists. Date Added sorts by iBroadcast’s song
  upload date, starts with the newest uploads and keeps unknown dates at the bottom.
- **Several songs at once:** on any page with a song list, ⌘-click a song to select or
  deselect it, Shift-click to select everything up to it, or press ⌘A for the whole list
  (Ctrl on Windows and Linux). Shift with ↑ or ↓ selects from the song you clicked or
  reached with Tab. A bar under the list then offers Play, Play next, Add to queue
  and **Add to playlist…**, and so does right-clicking one of the selected songs. The
  songs keep the order of the list, and songs that a search in the list hides are left out.
  A song that is in a playlist twice counts once. On the **Queue** page, Remove from queue
  takes the place of Play. Esc or ✕ clears the selection, and so does opening another
  page. In **Up next** and **Now playing** you work with one song at a time.
- **Play and Shuffle** on an album, artist or playlist page replace the queue.
  The ⋯ button next to them adds everything to the queue instead.
- **Now-playing bar:** shuffle, previous, play/pause, next and repeat (off,
  all, one). Click or drag the position bar to seek, or focus it or the volume bar
  and use the arrow keys. Click the title or artist
  to open the album or artist. The star adds the song to Favourites on this
  computer; songs that are favourites in iBroadcast show a filled star. The
  format pill shows what is playing, such as FLAC 16/44.1, and opens the
  streaming quality menu. It shortens to the format or bitrate in a smaller window
  and gives way in a very narrow one. System media controls receive track details and the
  playback clock.
- **Up next:** the queue button (⌘U) opens a panel with the song playing and the
  songs after it. Drag a song to move it, hover it to remove it, or choose
  **Clear**. On a narrow window the panel covers the page; Esc closes it.
  **Open full queue** shows the whole queue, including what already played.
- **Listening:** the queue is restored per account and waits for Play. Of a queue
  longer than 10,000 songs, Lite saves the part around the current song. The
  player records tracks locally after ten seconds of output. Mark local album
  favourites on the album page and local song favourites in the player bar.
- **Toolbar:** Back sits at the top of the page, level with the window buttons
  on macOS. On a detail page, the link above the title takes you back to the playlist,
  artist, search results or other view you opened it from. While a song plays, the button beside it opens Now playing.
  The search field moves to the toolbar when the sidebar is hidden.
- **Now playing:** choose **Now playing** in the sidebar, click the cover in the player bar or press ⌘L for a
  view of the current song, its cover and album details. Lyrics sit beside the
  song on a wide window and beneath it on a narrow one. The full play queue
  follows, with the current song highlighted. Double-click a row to play it.
  Esc, the player bar cover or **Back to library** closes the view.
- **Add to playlist:** use the note with a plus beside Shuffle in the player bar or **More → Add to playlist…**
  in **Now playing**, or right-click a song on any page with a song list. Select several
  songs to add them together, to one or more playlists. On an album page or
  album tile, including inside **Browse → Genres**, use **More → Add to playlist…** to add
  the whole album to one existing iBroadcast playlist. Lite appends missing songs in the
  order of the list or, for an album, in disc and track order. The playlist is up to date
  right away. Lite downloads the library again only if something else in it changed or
  iBroadcast did not confirm the addition.
  The iBroadcast sign-in asks for library write access to add songs to playlists.
  Lite remembers the permission with your sign-in. If you already signed in with read access,
  approve playlist editing once when prompted. Turn playlist editing off in **Settings → Account**.
- **Quality:** 128 kbps is the default. With Premium, the format pill and
  **Settings → Playback** offer 96, 192, 256 and 320 kbps and Original. A change restarts the current
  track at the same position. If the stream stops and cannot resume, choose **Try again**
  to reopen the current position or **From the beginning** to start the same song over.
  **Copy playback details** copies technical details for a bug report, without the song
  or your account.
- **Shortened names:** hover a title, artist or album that ends in … to read all of it.

Volume, quality, shuffle, repeat, album and artist sort, and the window size are remembered.
Lite reopens with the library window, also if you quit from the mini player or full-screen lyrics.

In **Queue**, the current song stays in view until you scroll. Choose **Jump to current**
to follow playback again.

### Settings

Click the gear at the bottom of the sidebar to open Settings. Your account button
next to it opens Account, Settings and Sign out.
In **Now playing**, **Sleep timer** pauses playback after 15, 30 or 60 minutes,
or when the current album ends. The queue stays available.

The **Sound** controls in **Settings → Playback** include a ten-band equalizer,
six built-in presets, AutoEQ text import and ReplayGain volume levelling based on
your library metadata. Sound settings are saved on this computer.

Under **Playback** you can choose the streaming quality, turn gapless playback
on or off, turn on lyrics for Now playing, and pick the audio
output: the system default or a specific device. **Reconnect** opens it again,
for example after plugging in headphones. Open **Account** to see your plan
and library counts, reload the library with **Reload**, or **Sign out**.

From an artist page, open the **Similar** tab to find albums by other artists in your library
with shared genres. Open a recommendation by its cover or title, play the album, or
choose **Play next** or **Add to queue**. Similar uses **Shared genres** by default.
Saving a Last.fm API key in **Settings → Discovery** enables **Last.fm Pro** as the default
source for Similar. Opening that tab sends the artist name to Last.fm and shows albums you own
by similar artists. With a saved key, you can choose **Shared genres** or **Last.fm Pro**
in Discovery settings. Removing the key switches Similar to **Shared genres**. The key
stays on this computer when you sign out, until you remove it.
Choose **Start artist radio** on this
tab to mix a random album by the artist with the recommendations. Lite replenishes
the queue as you listen and reshuffles after every song has played. **Turn off radio**
in **Now playing** keeps your queue and stops adding songs.

For biographies and album notes, enable **Background from TheAudioDB** in
**Settings → Discovery**. Open the **About** tab on an artist page or **About this
album** beneath the album details. Lite looks up the artist name and, for an album,
the full title. If there is no English album description, Lite can try once more
without a recognised remaster suffix, still requiring a single artist and title
match. Successful lookups are cached locally for 30 days and missing entries for one day.

Choose **Appearance** to switch between Dark, Light and System and pick a colour
theme from the preview tiles. Every theme has a light and a dark version; Mode
picks which one shows. The original Lite style, Tagcast's six built-in palettes,
and the eleven themes from the Tagcast theme pack are included. Choose
**Duplicate** to make your own copy. The editor groups Surfaces and Text &
accent, shows each colour's hex value to type or copy, and warns when text has
less than 4.5:1 contrast. Edit the light and dark versions, then choose **Save
and apply**. **Copy as JSON** and **Import…** share themes as text. Theme
settings are stored locally. See the [theme attributions](assets/themes/ATTRIBUTION.txt).

Click the mini player icon beside the queue in the player bar for a compact window with
cover art, track title, artist and playback controls. Click **Return to library** or press
**Esc** to return to the same page while the music continues.

### Updating

Open **Settings → About → Updates** to check for a stable release. Automatic checks use
GitHub once a day and can be turned off. A dot on the settings gear opens the available
update. Select **Download update** to prepare it while music plays, then **Install and
restart** when you are ready to interrupt playback. Closing the app discards a staged
direct download. Homebrew manages its own download cache. Update checks and downloads use
the proxy settings of your system.

On macOS, a standalone bundle verifies the release archive, the Tagcast Lite Developer ID
and the notarized app before swapping bundles. A Homebrew installation uses its existing
cask to refresh, fetch and upgrade from within Settings. The tap must offer the same
version and SHA-256 as the GitHub release. For the Windows and Linux portable packages,
the updater verifies the GitHub asset digest and replaces the player executable in its
writable installation folder. Source checkouts can use Git to update.

### Keyboard

| Key | Action |
| --- | --- |
| Space | Play or pause |
| ⌘⇧M | Switch between the library and mini player |
| ← / → | Seek 10 seconds |
| ⌘← / ⌘→ | Previous or next track |
| ⌘↑ / ⌘↓ | Volume |
| ⌘K or ⌘F | Search |
| ⌘U | Show or hide Up next |
| ⌘L | Open or close Now playing |
| ⌥⌘S | Show or hide the sidebar |
| ⌘, | Open Settings from the library |
| Esc | Close menus and Up next, clear the search or the selected songs, or go back |
| ⌘[ / ⌘] | Back or forward through the pages you visited |
| ⌘-click | Select or deselect one more song in a list |
| ⇧-click, ⇧↑ / ⇧↓ | Select up to a song |
| ⌘A | Select all songs in the list |
| ⌘R | Reload the library |

On Windows and Linux, use Ctrl instead of ⌘. On macOS, the Dock icon's menu
shows the song playing and can play, pause or skip, also while the window is
minimized.

### Command line

`--client-id ID` (or `IBROADCAST_CLIENT_ID`) selects a custom public OAuth
client. `--logout` removes the player's stored sign-in and library snapshot for
that client. Close Lite before you use it. In the app, choose
**Settings → Account → Sign out** and confirm.

One copy of Lite runs at a time for each computer user, because two would overwrite
each other's favourites and sign-in. Starting Lite again, also with another client ID,
brings the open window to the front. On Linux with Wayland, the window asks for
attention instead.

The full Tagcast app uses separate credentials and settings.

## Playback

Turn on **Record played tracks** in **Settings → Playback** to add your Lite plays to
iBroadcast’s listening history. Lite reports a track once per play, after more than
ten seconds of audio playback. This setting is off by default and saved per account.
Lite keeps its local **Recently played** list independently of this setting.

The player streams audio into memory. It uses HTTP byte ranges when available.
A complete non-range stream is seekable from a bounded in-memory copy. If the
stream is still incomplete or exceeds the copy budget, the player stays where it
is and shows that the position is not yet available. Premium HLS supports the
iBroadcast MPEG-TS/AAC path and falls back to the direct stream of the same
bitrate when the segmented route fails. After a temporary network interruption
Lite tries to restore the current track up to five times, waiting longer each
time, for about 15 seconds in total. Ten seconds of playback restores the full
number of attempts. A song that iBroadcast no longer has or refuses, or that Lite
cannot decode, is skipped with a message. After three such songs in a row playback
stops. Lite does not skip while **Repeat one** is on. Original may switch to 128 kbps
when the source or decoder rejects that format. The now-playing bar shows the
stream in use and any switch.

**Settings → Playback** offers experimental **Gapless playback**,
off by default. It applies to ordered album playback with compatible mono or
stereo FLAC tracks. The first track starts immediately. A bounded lookahead
prepares the following track and uses the same output and resampler through the
boundary. An unavailable or incompatible next track uses the ordinary transition.
The stream badge shows the decoded and output rates. Use **Audio output →
Reconnect** in Playback after switching speakers, headphones or a DAC. This opens the current
system output and leaves the track paused at its current position.

## Lyrics

Lyrics are off until you turn on **Settings → Playback → Lyrics from LRCLIB**
or choose **Turn on lyrics** in Now playing. Then, while Now playing is open,
Lite asks [LRCLIB](https://lrclib.net), an outside service, for the song
playing. It sends the title, artist, album and length; no account details,
credentials or audio. Lyrics found, and songs without lyrics, are kept in the
`lyrics` folder of the app's data folder, so each song is looked up once; a
song without lyrics is tried again after a week. Lyrics are shown only and
never written to iBroadcast. Synced lyrics follow the music. Click a line to
play from there. Use **Expand lyrics** in the lyrics panel
to give the lyrics the whole screen. **Esc** returns to Now playing at the
current playback position.

## Community

[Discussions](https://github.com/cyberdeliaAI/tagcast-lite/discussions) · [Report a bug](https://github.com/cyberdeliaAI/tagcast-lite/issues) · [Sponsor](https://github.com/sponsors/cyberdeliaAI)

[How do you listen?](https://github.com/cyberdeliaAI/tagcast-lite/discussions/39) Share your favourite way to queue music or ask about playback and lyrics. Keep account details and access tokens private.

For bug reports, include your app version, operating system and steps to reproduce the problem.

## Build and check

You need Rust 1.95 or newer (`rustup update`) and, on macOS, Apple's Command Line
Tools.

```sh
cargo build --locked --release
cargo test --locked
./target/release/tagcast-player
```

To get a double-clickable `Tagcast Lite.app` with the Tagcast icon:

```sh
scripts/make-macos-app.sh
open "target/release/Tagcast Lite.app"
```

You can also double-click `Build Tagcast Lite.command` in Finder. It installs what is
missing and shows the finished app.

The script signs the app ad hoc. Set `CODESIGN_IDENTITY` to your Developer ID
Application identity to sign it with that instead.

The Native builds workflow builds and packages Apple Silicon, Intel macOS, Windows
x64 and Linux x64. Pull requests and manual runs validate the packages. Changes to
only texts or README images are not built. Pushing a version tag matching
`Cargo.toml` signs and notarizes the macOS apps and publishes all four archives and
their checksums as a GitHub Release. The macOS release job uses the repository's
`CSC_LINK` (a base64-encoded Developer ID Application PKCS#12), `CSC_KEY_PASSWORD`,
`APPLE_ID`, `APPLE_APP_SPECIFIC_PASSWORD` and `APPLE_TEAM_ID` secrets.

On Linux install the ALSA, D-Bus, OpenSSL, XKB and OpenGL development libraries.
Linux stores credentials in a private file under
`$XDG_DATA_HOME/tagcast-player` and uses MPRIS for desktop controls. Windows
stores credentials in Windows Credential Manager. The player keeps its preferences
with its local library data and imports preferences from earlier installations on
first use.

### Playback checks

```sh
cargo build --locked --release --example playback_checks
python3 -B tests/playback_fixture.py target/release/examples/playback_checks
```

These need FFmpeg and Python. They use temporary synthetic audio and a loopback
HTTP server. CI runs the Linux checks with `--skip-device --soak 5 --synthetic-hours 0.02`.
The report measures Play to the first decoded frames scheduled by
CoreAudio with the output muted and a fixed 40 ms fixture delay on the initial
HTTP response. RSS samples cover the playback process and its frameworks, with
no live library loaded. The accelerated run drains the same PCM queue into a test
sink and reports elapsed audio separately from wall time.

### Working on the interface

Debug builds can open a saved iBroadcast library response without signing in:

```sh
TAGCAST_PLAYER_FIXTURE=library.json \
TAGCAST_PLAYER_FIXTURE_AUDIO=http://127.0.0.1:8000/tone.wav \
TAGCAST_PLAYER_FIXTURE_ART=http://127.0.0.1:8000 \
cargo run
```

Every track then plays the given loopback file and covers load from
`<art server>/artwork/<id>-150, -300 or -1000`. `TAGCAST_PLAYER_FIXTURE=signin` shows the
sign-in screen with a sample code. Release builds leave all of this out.

## A note on AI usage

I use AI to help debug problems, review code and explore technical options for
Tagcast Lite. Sometimes I also use it to help implement a change.

I decide how the player should work, from its architecture to its interface.
I review, test and refine AI-assisted changes before they go into the project.
I take responsibility for the quality, reliability and direction of every release.

## Credits

Tagcast Lite is an independent player for iBroadcast. The Powered by iBroadcast
badge is provided under the [iBroadcast branding guidelines](https://help.ibroadcast.com/en/developer/branding).

The interface uses [egui](https://github.com/emilk/egui) and the
[Inter](https://rsms.me/inter/) typeface (SIL Open Font License, see
`assets/fonts/Inter-LICENSE.txt`).
