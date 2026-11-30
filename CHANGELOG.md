# Changelog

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
