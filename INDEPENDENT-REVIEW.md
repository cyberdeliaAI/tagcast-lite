# Independent review of Tagcast Lite

Reviewed: `main` at 4a2092f (0.8.2), December 2026. The fixes described here are in the same commit as this report.

## Summary

Lite is in good shape. The library/window split is clear, network and file input is bounded, credentials are handled carefully, and there is a real playback test rig. The weak spots were in the parts that unit tests did not reach: **what happens when the network fails more than once**, and **whether controls do what they show**.

The three most important problems, now fixed:

1. Playback gave up after one automatic retry per song. This matches [issue 20](https://github.com/cyberdeliaAI/tagcast-lite/issues/20), including its exact message.
2. The Pause icon on the playing song in a list restarted the song and replaced the queue.
3. The audio callback played a block of silence whenever it met another thread at the player state.

The first four recommendations have been carried out since: a security update, protection against two copies running at once, playlist changes without reloading the library, and selecting several songs at once.

## What I fixed

Severity is the effect on a listener. "Proven" means that a new test or check fails on the old code and passes now.

### High

| Problem | Change | Evidence |
| --- | --- | --- |
| One automatic retry per song, without a pause, never renewed. A second short drop or an outage of a few seconds stopped playback. | Up to five attempts over about 15 seconds. Ten seconds of playback renews them. | Proven |
| On a stream without byte ranges, returning to the old position had to finish in 12 seconds. A slower stream failed with "This position is not yet seekable", and **Try again** hit the same limit. | 60 seconds. A stream that stops sending still fails on the 8-second read timeout. | Proven; the old limit gives the message from issue 20 |
| Clicking Pause on the playing row restarted the song and replaced the queue, including Play next picks. | The icon pauses and resumes. Double-click still plays from that row. | Proven |
| Song tables could not be used from the keyboard: Enter only selected, and ⋯ did not exist without a pointer. Focus could jump to another song. | Enter plays, ⋯ can be reached with Tab, focus stays on its song. | Proven |
| If iBroadcast refused the session while a saved library was open, the only sign was a short message and a cut-off line. | A lasting message with **Sign in again**. The full error shows on hover. | Message seen in the app, hover not tested |

### Medium

| Problem | Change | Evidence |
| --- | --- | --- |
| The audio callback gave up at once if the state was locked, which silences a whole block. | It waits at most 0.5 ms. | Proven. In a 20-second simulation, silent blocks went from 22–42 of 1,875 to 0. See the note below. |
| Adding a song to several playlists downloaded the whole library again for each one ([issue 27](https://github.com/cyberdeliaAI/tagcast-lite/issues/27)). | One check per round. Each change is still sent only once. | Tested with stand-in responses |
| A queue of more than 10,000 songs was silently not saved. | The part around the current song is saved. | Proven |
| Turning Shuffle off during a Play next song moved that song to the end, so playback stopped after it. | It stays behind the song it followed. | Proven |
| Every library update stopped artist radio and cleared Back and Forward, also after adding one song to a playlist. An open playlist could close. | All three survive, without whatever left the library. | Tested in parts |
| One network error or server error while waiting for approval ended the sign-in. A server error with an HTML body during token renewal counted as permanent. | Polling continues more slowly. Renewal errors count as temporary. | Tested in parts |
| If the favourites, mixes and history file could not be read, the next save overwrote it. | The file is kept as `listening-<id>.unreadable.json`. | Tested |
| The position and volume bars took keyboard focus but ignored the keyboard. | Arrow keys and screen reader commands work. | Arrow keys proven |
| The format pill, which is also the quality menu, was too wide to show for HLS and for Original MP3. | A little more room, and a shorter label when needed. | FLAC seen in the app at two sizes; the others calculated |

**Note on the silent blocks.** My simulation used ordinary threads, and macOS tends to wake those together. The real rate is probably lower. I did not record a real device. On a very busy computer the other thread may not run within 0.5 ms, so a silent block is still possible there.

### Low

- Right-clicking a column name opens the column menu (proven). Double-clicking a column edge resets it, and a rare crash while dragging an edge is ruled out (not tested).
- The light Amber theme had accent text at 2.98:1. It is now at least 4.5:1, and the theme test covers accent text for every theme. Switches that are off have an outline.
- Opening the mini player closes Settings, which otherwise blocked its shortcuts.
- Signing out no longer returns you to an empty Now playing. The dialog no longer says that the queue is cleared.
- Choosing the same sleep timer again restarts it. The speaker button restores sound after dragging the volume to zero.
- **Reload Library** works from the menu after a failed first load.
- LRCLIB errors are no longer reported as iBroadcast errors.
- **Refresh suggestions** is hidden for Shared genres, where it never changed anything.
- Clicking Name or Random again in Artists works as the README describes.
- Settings menus, Shuffle and Repeat have proper names and states for screen readers. The shortcut list includes the mini player.
- 256 instead of 64 TheAudioDB notes are kept, closer to the promised 30 days.

## What I recommend next

Ordered by priority. Only the first four have been done.

| # | Recommendation | Impact | Effort |
| --- | --- | --- | --- |
| 1 | **Done: merge [pull request 23](https://github.com/cyberdeliaAI/tagcast-lite/pull/23).** It fixes three RustSec advisories in `serde_json`, pins GitHub Actions and adds a weekly scan. | High | Small |
| 2 | **Done: run one copy at a time.** Two copies shared one sign-in and one listening file. In a test, the second one to save wiped the other's new favourite, and with a server that replaces refresh tokens it lost its sign-in. A second start now shows the open window. | High | Medium |
| 3 | **Done: do not reload the whole library after a playlist change.** Lite fetched and read everything again, and the next addition waited for it. Now it updates the playlist in its own copy. See the note below. | High for large libraries | Medium |
| 4 | **Done: select several songs at once** for playlists and the queue. This was the unfinished half of issue 27. It works in every song list and on the Queue page. See the note below. | High | Medium |
| 5 | **Skip a song that cannot be played**, with a message and a stop after about three in a row. Now one broken file stops the evening. This changes behaviour, so it is your call. | Medium | Small |
| 6 | **Let people delete and rename saved mixes.** They can only be added. | Medium | Small |
| 7 | **Linux: do not treat every ALSA error as a lost device.** The audio library also reports hiccups that it recovers from, and Lite then asks for **Reconnect**. Needs a Linux machine to verify. | Medium | Small |
| 8 | **Tell a refused song from a refused session.** A 401 or 403 on one audio file is shown as a session problem. | Medium | Small |
| 9 | **Clean up the data folder.** Quitting while the library is being saved leaves a partial temporary file. Snapshots of old client IDs also stay. | Low | Small |
| 10 | **Allow slow update downloads.** The whole download must finish in 160 seconds, and proxies are ignored. | Low | Small |
| 11 | **Document or remove the Last.fm key at sign-out.** It is a private but plain file, and the next account on that computer uses it. | Low | Small |
| 12 | **Finish the contrast work.** Danger text in dark Nord (3.81:1) and Gruvbox (4.39:1), button text in dark Forest (4.19:1), and hovered buttons in dark Lite (3.61:1). | Low | Small |
| 13 | **Smaller window details.** Quitting from full-screen lyrics probably reopens full screen, the mini player may reopen the library partly off-screen, dragging the lyrics scroll bar does not pause Follow, and shortened titles have no tooltip. | Low | Small each |

**Note on playlist changes.** Lite asks iBroadcast for the library's modification time before and after adding. If nothing else changed before, it updates its own copy and takes over the new time. It still fetches the library when something else changed, when a reply is lost, or when the reply does not fit the playlist it knows. Two limits remain:

- A change made on another device during the addition itself can go unnoticed until the next change or **Reload**.
- iBroadcast's guide does not say whether a reported play also changes the modification time. If it does, Lite downloads the library again for the first addition after a play.

I tried this in a scratch copy of the app with 30,000 made-up songs and a stand-in server on the same Mac. The next song could be added after less than 0.1 seconds. When the library had to be fetched again, it took almost 2 seconds, without any real network time.

**Note on selecting several songs.** I tried this in the same kind of scratch copy, with 30,000 songs: ranges, single songs, the whole list, two playlists at once, and removing songs from a shuffled queue. Three choices to know about:

- The short queue lists in **Up next** and **Now playing** still work one song at a time. The Queue page is the place for several.
- A song that is in a playlist twice counts once in a selection. In the queue, each copy can be selected on its own.
- There is no undo for removing songs from the queue, as before, so removing many at once deserves some care.

### Maintainability

- `src/gui/views.rs` is over 8,000 lines. Split it by page (songs, albums, search, player bar) when you next work there, not as a project of its own.
- `App` holds most state, and `sign_out` and `library_ready` reset it by hand. Several bugs above came from a forgotten field. Grouping per-account state in one struct that is replaced as a whole would prevent that.
- `docs/next-release.md` looks out of date: the sign-in card already explains the code. I left the file alone.

## Ideas that would set Lite apart

These are proposals, not plans.

- **Continue this album.** Lite treats albums as the main unit but forgets where you were in one. Home could offer the albums you left halfway. Small, and it fits the product.
- **Copy playback details.** One button in the interruption message that copies stream type, position, attempts and cause, without account data. Issue 20 would have been much easier to solve.
- **Not heard in a while.** Lite keeps the last 250 plays. One date per album would be enough for a rediscovery shelf that needs no outside service.

## Design decisions I looked at

- **Whole library in memory and one snapshot file:** right for this app. Reading a synthetic snapshot of 100,000 songs took under 0.1 seconds.
- **No audio cache on disk:** a fair choice, but it makes recovery matter more. The new retries lean on that.
- **Gapless only for Original FLAC:** a sensible limit for an experiment.
- **No translations:** the interface has no localisation layer. I kept its plain English style and did not add one.

## How I checked

- Read the code, documents, history, open issues and pull requests. Two assistants reviewed the interface files; I checked their findings in the code before acting on them.
- Unit tests: 173 pass (158 before the review, 194 with the recommendations done since). One live sign-in test stays skipped, as before. Clippy and formatting are clean.
- Playback checks with synthetic audio pass, with two new cases: an outage that lasts, and a slow restart without byte ranges.
- Ran a scratch copy of the app with a made-up library and silent audio, and looked at Songs, Up next, the session message, Settings and the format pill.

## What I could not check

- **A real iBroadcast account.** I did not sign in, stream or change a playlist. Which stream type caused issue 20 is an inference from the message and the code.
- **Windows and Linux.** Everything ran on macOS on Apple silicon.
- **Real sound output, VoiceOver and updating the app.** The new names and states were checked in tests or code, not by listening.
- Items in the recommendations come from reading the code unless they say otherwise.
