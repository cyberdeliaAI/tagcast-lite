# Changelog

## Unreleased

Playback that recovers from longer interruptions and plays on past broken songs, several songs at once, and a Home page that remembers where you stopped.

### Added

- **Select several songs.** ⌘-click or Shift-click songs in any list, or press ⌘A for all of them (Ctrl on Windows and Linux). Then play them, play them next, add them to the queue, add them to one or more playlists, or remove them from the queue. The buttons appear under the list, and right-clicking a selected song offers the same. ([#27](https://github.com/cyberdeliaAI/tagcast-lite/issues/27))
- **Continue listening.** Home shows the albums you left halfway. Play goes on with the song where you stopped.
- **Not heard in a while.** Home brings back albums you last heard a month or longer ago. Lite starts keeping these dates with this version.
- **Rename or delete a mix** with **More** on its page.
- **Copy playback details.** When a song is interrupted, its menu can copy technical details for a bug report, without the song or your account.

### Improved

- **Playback recovery.** Lite now tries up to five times over about 15 seconds before playback stops, and starts counting again once a song plays normally. Streams without byte ranges get a minute instead of 12 seconds to return to the current position, which could end in "This position is not yet seekable". ([#20](https://github.com/cyberdeliaAI/tagcast-lite/issues/20))
- **Songs that cannot be played.** Lite skips a song that is missing, damaged or refused by iBroadcast, and says so. After three in a row it stops. One such song used to end playback, and a refused song looked like a problem with your sign-in.
- **Add to playlist.** Lite no longer downloads your whole library again after each addition, so you can add the next song right away. It still does if something else in the library changed or iBroadcast did not confirm the addition. For several playlists at once, it checks the library once per round. **Add to playlist…** is now in the menu of a song in every list, also in search results, playlists, Favourites and the queue. ([#27](https://github.com/cyberdeliaAI/tagcast-lite/issues/27))
- **Keyboard and screen readers.** Enter plays the focused song and its ⋯ menu can be reached with Tab. The position and volume bars answer the arrow keys. Song rows say what is playing or a favourite, Shuffle and Repeat say whether they are on, and menus in Settings have names.
- **Session.** When iBroadcast refuses the session while your saved library is open, Lite shows a message with **Sign in again**. A short network or server problem no longer ends a sign-in that is waiting for your approval.
- **Appearance.** Switches that are off have an outline, and accent text in the light Amber theme is darker. Buttons and error messages are easier to read in dark Lite, Forest, Nord and Gruvbox. Hover a shortened title, artist or album to read all of it.
- **Updates.** A slow download gets up to an hour instead of 160 seconds, and Lite uses your system's proxy settings.

### Fixed

- The Pause button on the playing song in a list pauses it. It used to restart the song and replace the queue.
- Short clicks could occur when the window and the audio output used the player at the same moment.
- Turning off Shuffle during a Play next song no longer ends playback after that song.
- A queue of more than 10,000 songs is saved around the current song. It used to be lost on quitting.
- Artist radio, Back, Forward and an open playlist survive a library update, such as after adding a song to a playlist.
- The format pill stays visible for HLS and Original MP3 streams, and in smaller windows.
- The outline around the song that has keyboard focus stays visible when that song is selected.
- Right-clicking a column name in Songs opens the column menu, and double-clicking a column edge resets its width.
- Starting Lite while it is already open brings its window to the front. Two copies could overwrite each other's favourites, mixes and history, and one could lose its sign-in. For the same reason, `--logout` asks you to close Lite first.
- If saved favourites, mixes and history cannot be read, Lite keeps the file under another name instead of overwriting it.
- A hiccup in the sound system, mostly on Linux, no longer asks you to reconnect the audio output while it still plays.
- Quitting from the mini player or full-screen lyrics no longer changes how the library window opens the next time.
- Dragging the scroll bar of the lyrics pauses **Follow**, like scrolling does.
- Lite removes unfinished files that were left in its data folder, and library copies of other client IDs after 30 days without use.
- Opening the mini player closes Settings, so its keyboard shortcuts work.
- Changing **Ignore “The” when sorting** while the library loads now also sorts the library that arrives.
- Choosing the same sleep timer again restarts it, the speaker button restores sound after dragging the volume to zero, and LRCLIB problems are no longer reported as iBroadcast problems.

### Security

- Fixed three security issues in a library Tagcast Lite uses to read data and updated several other libraries.
- Added weekly checks for newly reported security issues and pinned the tools used to build releases.

## 0.8.2

Keep playlist editing enabled between sessions and make the playlist picker easier to scroll.

- **Playlist permission.** Lite requests permission to add songs to playlists during iBroadcast sign-in and remembers it for that account after you quit. If you already signed in with read access, approve playlist editing once when prompted. You can turn it off in **Settings → Account**. ([#26](https://github.com/cyberdeliaAI/tagcast-lite/issues/26))
- **Add to playlist.** The scrollbar stays at the right edge of the dialog, even when playlist names are short. ([#25](https://github.com/cyberdeliaAI/tagcast-lite/issues/25))

## 0.8.1

Save local mixes, add a song to several playlists at once, and keep search and playback controls usable in compact windows.

### Added

- **Local mixes.** Choose **New mix** on Home or Browse to combine a genre, release years and a minimum iBroadcast album rating. Saved mixes appear on Home for your account. Opening one finds matching songs in the current library and leaves the queue in place until you choose a playback or queue action.
- **Multiple playlists.** Select several existing iBroadcast playlists when adding a song. Lite marks playlists that already contain it and reports the result for each selected list. Playlist write access is granted per session. ([#15](https://github.com/cyberdeliaAI/tagcast-lite/issues/15))

### Improved

- **Now playing.** In narrow windows, the sleep timer and radio control fit on a compact second row when needed, leaving the cover, title and artist visible in short windows.
- **Search.** The search field moves to the toolbar when the sidebar is hidden, with extra space above it. Use ⌘F or ⌘K on macOS, or Ctrl+F or Ctrl+K on Windows and Linux.
- **Songs.** **Date Added** gives way when the table narrows, leaving more room for song and artist names. Use the keyboard-accessible column menu to keep the date visible or sort by it while it is hidden.
- **Sidebar.** A chevron shows when there are more sections below. The sidebar scrolls to the focused item as you navigate with the keyboard.
- **Playback recovery.** If the stream stops, choose **Try again** to reopen the current position or **From the beginning** to restart the song. Recovery diagnostics distinguish an automatic resume attempt from a failed seek. ([#20](https://github.com/cyberdeliaAI/tagcast-lite/issues/20))

## 0.8.0

Artist radio, a sleep timer and sound controls, plus more ways to explore your library.

### Playback

- **Artist radio.** Start a continuous mix from an artist’s **Similar** tab. Lite mixes songs from one of that artist’s albums with recommendations from your library and refills the queue as you listen. **Turn off radio** stops adding songs and keeps the existing queue.
- **Sleep timer.** Pause after 15, 30 or 60 minutes, or at the end of the current album. The timer sits beside the full-screen control in **Now playing**.
- **Equalizer and ReplayGain.** Open **Settings → Playback → Sound** for a ten-band equalizer, six built-in presets and AutoEQ preset import. Optional ReplayGain uses the loudness values stored by iBroadcast to level playback volume.
- **iBroadcast listening history.** Turn on **Record played tracks** in Playback settings to send one play to iBroadcast after more than ten seconds of listening. The setting is off by default and saved per account.

### Library and discovery

- **Home.** Find five-star albums, recommendations based on recently played albums, and shortcuts to genres and release years from your recent listening. Refresh the recommendations to see a different selection from your library.
- **Similar artists.** Choose the recommendation source in **Settings → Discovery**. Shared genres is available by default. Saving a Last.fm API key makes Last.fm Pro the default, with the option to switch back to Shared genres. The same choice drives artist radio.
- **Compilations.** Open **Compilations** below **Albums** in the sidebar for records credited to **Various Artists**.
- **Artist discographies.** The **Albums** tab groups an artist’s own releases under **As album artist** and releases with their credited tracks under **Appears on**. Both sections follow the selected sort order.
- **Search results.** Play or shuffle the songs from a search. The buttons show how many results are included, up to 1,000.

### Interface and fixes

- **Now playing and the player bar.** The bars in the sidebar and beside the playing song respond to the audio and stay still with Reduce motion enabled. Release year, format and stream quality appear as a text line above the title. Favourite and Add to playlist sit beside the playback controls, leaving more room for the title. Add to playlist now has its own icon.
- **Settings and buttons.** Settings keeps the same size between sections and scrolls when needed. Buttons have less rounded corners and a little more spacing across the app.
- **Album and playlist pages.** **About this album** is easier to spot, and related covers and **Show all** have space beside the scrollbar. Playlist covers load at a resolution suited to their display size.
- **iBroadcast sign-in.** **Open iBroadcast** now uses the prefilled verification link even when the code in the link is lowercase. The displayed code remains available to copy or enter manually. ([#21](https://github.com/cyberdeliaAI/tagcast-lite/issues/21))
- **Windows taskbar icon.** The Windows executable now includes the Tagcast Lite icon. ([#15](https://github.com/cyberdeliaAI/tagcast-lite/issues/15))
- **In-app updates.** Lite prompts you to wait if you try to add songs to a playlist during update installation.

## 0.7.1

Add songs to playlists from more places and load lyrics when an LRCLIB search returns too much data.

- **Add to playlist.** Use the playlist button in the player bar or the song menu in **Songs** and on album pages. On an album page or card, including while browsing a genre, choose **Add to playlist…** to add the whole album to an existing playlist. Lite appends missing songs in disc and track order.
- **LRCLIB lyrics.** If the search response exceeds the size limit, Lite tries the exact lookup using the album and duration when available.

## 0.7.0

A new Home page, easier library browsing and more room for lyrics.

- **Home.** Start with recently played albums, recently added albums and random picks from your library. Open the full history or album list, or shuffle the picks again.
- **Playlists.** Open a searchable grid or list from one item under Listen. Cards show the cover, song count and playing time. In Now playing, **Add to playlist** can add the current song to an existing playlist. Lite starts with read access and asks for write permission only when you enable playlist editing for that session.
- **Songs.** Filter by title, artist or album and sort by **Date Added**. Play, Shuffle and queue actions use the filtered results. The Year column makes room on narrow tables and comes back when the window is wider.
- **Now playing.** See larger LRCLIB lyrics and choose **Expand lyrics** for a dedicated full-screen view. In the queue, consecutive songs from the same album share a cover. Menu items have more room for their hover highlight.
- **Albums and search.** Album details have a separate card and a **More by this artist** section. Album tiles have playback, queue and favourites actions. Search hides empty tabs and puts the top artist's own songs first. TheAudioDB album notes can retry with the base title after a miss on a recognised remaster suffix.
- **macOS and appearance.** Use native app menus, back and forward shortcuts, and playback controls in the Dock menu. **Reduce motion** can follow your Mac or be set manually. Covers use a neutral placeholder and fade in when motion is enabled.

## 0.6.0

Artist pages, discovery and the Now playing layout get an update.

- **Artist pages.** Switch between Albums, Songs, About and Similar. Sort an artist's albums by title, release year, date added, rating or random order. Search within the Songs tab, and use **Shuffle albums** to mix whole albums while keeping their disc and track order.
- **Discovery.** Find albums in your library by artists with shared genres. Play a recommendation or add it to the queue from its card. You can also use Last.fm Pro with your own API key. Enable TheAudioDB in **Settings → Discovery** to read artist biographies and album notes.
- **Now playing.** Open it from the Listen section of the sidebar. See the song title, cover and album details together, with synced lyrics beside them when the window is wide enough. The full queue sits below with the current song highlighted. Choose **Jump to current** to return after scrolling. The visualiser has been removed.
- **Playlists and album browsing.** Filter a playlist by song, artist or album. Play a match to continue from its place in the original playlist. Click an album's year, genre or tag to browse related albums.
- **Favourites and navigation.** Star an album artist to find them under **Favourites → Artists**. The back link on detail pages returns to the view you came from and restores its browsing context.
- **macOS.** The Dock uses the app bundle's icon, which fixes the extra border around the artwork.

## 0.5.0

A redesign of the whole player.

- **Sidebar.** Library and Listen stay in place while your playlists scroll. There is one Artists item, with **Only album artists** on the Artists page. Playlists show their cover or a colour of their own. Drag the sidebar's edge to resize it, or hide it with the button at its top (⌥⌘S).
- **Toolbar.** Back now sits at the top of the window. While music plays, the button beside it opens Now playing.
- **Now playing.** Click the cover in the player bar or the toolbar button, or press ⌘L, for a large cover on a colour taken from it and the next songs beside it. Turn on **Lyrics from LRCLIB** in Settings → Playback for lyrics that follow the music. Only then does Lite send the song's title, artist, album and length to lrclib.net. An optional visualiser is there too.
- **Up next.** The panel shows the song playing and what follows. Drag songs to reorder them, remove one, or clear the rest. On a narrow window the panel covers the page; Esc closes it.
- **Albums.** Headings per letter or year with a jump index on the right, small, medium and large covers, titles on two lines, and a separate button for the sort direction. Artists have round pictures in a denser grid.
- **Album and playlist pages.** A larger cover and title. Album pages list the release year, format, length, upload date and rating beside the songs, with more albums by the same artist. Long playlist titles wrap instead of being cut off.
- **Songs.** The playing song shows moving bars. Hover a song for play, a star and more. Notes such as "(2010 Remaster)" are dimmed. Drag column edges to resize them, right-click the header to choose columns, and see the year in playlists. Songs shows album covers.
- **Favourites.** Star the playing song in the player bar, or any song in a list, to keep it in Favourites on this computer.
- **Search.** Tabs for artists, albums, songs and playlists, a top result, and a "via album artist" mark for songs found that way. The Songs tab loads more as you scroll.
- **Player bar.** The format pill shows the source, such as FLAC 16/44.1, and opens the streaming quality menu.
- **Settings.** Choose the audio output, pick a theme from preview tiles, and edit themes with hex values and contrast warnings. Share themes as JSON.
- **Sorting.** Names that start with "The", quotes or other punctuation sort by the name itself. You can turn off ignoring "The" in Settings → Account.
- **Keyboard.** Every control shows a focus ring, Space and the arrow keys act on the focused control, and tabbing scrolls controls into view.

## 0.4.0

- **Windows startup.** Double-clicking `tagcast-player.exe` now opens just the player window. Command-line options such as `--version` still work.
- **Mini player.** See the album alongside the artist and a larger cover. Click or drag the position bar to seek, with elapsed and total time shown. Use the pin to keep the mini player on top. Lite remembers your choice.
- **Playlists.** The song count and total playing time now appear beneath the playback buttons. Each playlist and playlist folder remembers its own scroll position.
- **Navigation.** The back arrow now sits beside the page heading. Sort controls, album grids and track lists stay aligned as you move between pages.
- **Updates.** Settings → About → Updates shows the last successful check and the next available action. You can read the release notes there before downloading an update.

## 0.3.10

- **Mini player.** Click the mini player icon beside the queue to keep the cover, track title and playback controls in a compact window. Press Esc to return to the same library page while the music continues.
- **Queue scrolling.** Scroll ahead to browse the queue without losing your place at the next track change. Choose **Jump to current** to follow playback again. The **Up next** panel has its own follow control.
- **Playlist covers and descriptions.** Open a playlist to see its iBroadcast description beneath the title and its custom cover beside it. Longer descriptions wrap. If the cover is unavailable, Lite shows up to four different album covers in track order. Playlist artwork loads when you open the playlist.
- **Album layout.** Album details start level with the top of the cover. On shorter album headings the playback buttons line up with the lower edge. Long titles and additional genres have room to wrap above the track list.
- **Lighter artwork loading.** Lite requests images sized for the view and reuses covers already in memory. Opening an album can now reuse the image from the album grid.
- **Theme colours.** The vinyl logo now follows your palette in the sidebar, sign-in screen and **About**. The theme editor previews the logo as you change colours.
- **In-app updates.** Starting with this version, **Settings → About → Updates** can check for a release and download it while music plays. Choose **Install and restart** when you are ready. Homebrew installations use the same cask for updates.

[Earlier releases](https://github.com/cyberdeliaAI/tagcast-lite/releases)
