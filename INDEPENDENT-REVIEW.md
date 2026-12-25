# Independent review of Tagcast Lite

Reviewed: `main` at 4a2092f (0.8.2), December 2026. The fixes described here are in the same commit as this report.

## Summary

Lite is in good shape. The library/window split is clear, network and file input is bounded, credentials are handled carefully, and there is a real playback test rig. The weak spots were in the parts that unit tests did not reach: **what happens when the network fails more than once**, and **whether controls do what they show**.

The three most important problems, now fixed:

1. Playback gave up after one automatic retry per song. This matches [issue 20](https://github.com/cyberdeliaAI/tagcast-lite/issues/20), including its exact message.
2. The Pause icon on the playing song in a list restarted the song and replaced the queue.
3. The audio callback played a block of silence whenever it met another thread at the player state.

All thirteen recommendations and the three ideas below have been carried out since. What remains is checking with a real account, on Windows and on Linux. See [what I could not check](#what-i-could-not-check).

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

## What I recommended next

Ordered by priority. All of these have been done.

| # | Recommendation | Impact | Effort |
| --- | --- | --- | --- |
| 1 | **Done: merge [pull request 23](https://github.com/cyberdeliaAI/tagcast-lite/pull/23).** It fixes three RustSec advisories in `serde_json`, pins GitHub Actions and adds a weekly scan. | High | Small |
| 2 | **Done: run one copy at a time.** Two copies shared one sign-in and one listening file. In a test, the second one to save wiped the other's new favourite, and with a server that replaces refresh tokens it lost its sign-in. A second start now shows the open window. | High | Medium |
| 3 | **Done: do not reload the whole library after a playlist change.** Lite fetched and read everything again, and the next addition waited for it. Now it updates the playlist in its own copy. See the note below. | High for large libraries | Medium |
| 4 | **Done: select several songs at once** for playlists and the queue. This was the unfinished half of issue 27. It works in every song list and on the Queue page. See the note below. | High | Medium |
| 5 | **Done: skip a song that cannot be played**, with a message and a stop after three in a row. One broken file used to stop the evening. See the note below. | Medium | Small |
| 6 | **Done: let people delete and rename saved mixes.** They could only be added. | Medium | Small |
| 7 | **Done, but not tried on Linux: do not treat every ALSA error as a lost device.** The audio library also reports hiccups that it recovers from. Lite now asks for **Reconnect** only if the device is gone or no sound was requested for two seconds. | Medium | Small |
| 8 | **Done: tell a refused song from a refused session.** If iBroadcast still refuses one audio file after the session was renewed, Lite blames the song and skips it. | Medium | Small |
| 9 | **Done: clean up the data folder.** Lite removes partial files older than an hour and library copies of other client IDs older than 30 days. | Low | Small |
| 10 | **Done: allow slow update downloads.** A download may take an hour instead of 160 seconds, and proxies are used. | Low | Small |
| 11 | **Done: document that the Last.fm key stays after sign-out.** Settings and the README say so. I did not remove it, because **Sign in again** also signs out and would then lose the key. | Low | Small |
| 12 | **Done: finish the contrast work.** Danger text in dark Nord and Gruvbox, button text in dark Forest and hovered buttons in dark Lite are now at least 4.5:1. The theme test covers them for all 18 themes. | Low | Small |
| 13 | **Done: smaller window details.** Lite reopens the library window at its own size and place, also after quitting from the mini player or full-screen lyrics. Dragging the lyrics scroll bar pauses Follow, and shortened names show in full on hover. | Low | Small each |

**Note on playlist changes.** Lite asks iBroadcast for the library's modification time before and after adding. If nothing else changed before, it updates its own copy and takes over the new time. It still fetches the library when something else changed, when a reply is lost, or when the reply does not fit the playlist it knows. Two limits remain:

- A change made on another device during the addition itself can go unnoticed until the next change or **Reload**.
- iBroadcast's guide does not say whether a reported play also changes the modification time. If it does, Lite downloads the library again for the first addition after a play.

I tried this in a scratch copy of the app with 30,000 made-up songs and a stand-in server on the same Mac. The next song could be added after less than 0.1 seconds. When the library had to be fetched again, it took almost 2 seconds, without any real network time.

**Note on selecting several songs.** I tried this in the same kind of scratch copy, with 30,000 songs: ranges, single songs, the whole list, two playlists at once, and removing songs from a shuffled queue. Three choices to know about:

- The short queue lists in **Up next** and **Now playing** still work one song at a time. The Queue page is the place for several.
- A song that is in a playlist twice counts once in a selection. In the queue, each copy can be selected on its own.
- There is no undo for removing songs from the queue, as before, so removing many at once deserves some care.

**Note on songs that cannot be played.** Lite skips a song only if the problem lies with that song: iBroadcast does not have it or refuses it, or Lite cannot decode it. A lost connection, a session problem or a lost audio output stops as before, because the next song would fail too. It does not skip with **Repeat one** on or when nothing follows. I do not know how the real service answers for a song it refuses; I used 403 and 404 replies from a stand-in server.

### Maintainability

- **Done:** `src/gui/views.rs` had over 8,000 lines. It is now split by page under `src/gui/views/`. A comparison of the code before and after showed only moves and wider visibility.
- **Done:** everything that belongs to the open account sits in one struct, `AccountState`, which is replaced as a whole. `sign_out` and `library_ready` used to reset it by hand, and several bugs above came from a forgotten field.
- **Done:** 18 screenshots that nothing showed any more are gone, about 7 MB. They remain in the Git history; rewriting that would break existing copies and links.

## Ideas that set Lite apart

These were proposals. All three are in now.

- **Continue listening.** Home offers the albums you left halfway in the last 30 days, and Play goes on with the song where you stopped. Lite remembers this only for albums played in order.
- **Copy playback details.** The menu of an interrupted song copies stream type, position, attempts and cause, without the song or the account. Issue 20 would have been much easier to solve with it.
- **Not heard in a while.** Home brings back albums last heard 30 days ago or longer. Lite keeps one day per album on this computer, for up to 5,000 albums. It starts empty, because older versions did not keep these days.

## Design decisions I looked at

- **Whole library in memory and one snapshot file:** right for this app. Reading a synthetic snapshot of 100,000 songs took under 0.1 seconds.
- **No audio cache on disk:** a fair choice, but it makes recovery matter more. The new retries lean on that.
- **Gapless only for Original FLAC:** a sensible limit for an experiment.
- **No translations:** the interface has no localisation layer. I kept its plain English style and did not add one.

## How I checked

- Read the code, documents, history, open issues and pull requests. Two assistants reviewed the interface files; I checked their findings in the code before acting on them.
- Unit tests: 205 pass (158 before the review, 173 with the first fixes). One live sign-in test stays skipped, as before. Clippy and formatting are clean, and the code also passes the compiler checks for Windows.
- Playback checks with synthetic audio pass, with two new cases: an outage that lasts, and a slow restart without byte ranges.
- Ran a scratch copy of the app with a made-up library and silent audio, and looked at Songs, Up next, the session message, Settings and the format pill.
- Later in the same way: missing, refused and damaged songs, renaming and deleting a mix, the new Home shelves, signing out, quitting from the mini player, dragging the lyrics and four themes. This turned up two mistakes in my own changes, which are fixed: a song played for a few seconds before a broken one counted wrongly, and shortened links did not show their full text.

## What I could not check

- **A real iBroadcast account.** I did not sign in, stream or change a playlist. Which stream type caused issue 20 is an inference from the message and the code.
- **Windows and Linux.** Everything ran on macOS on Apple silicon. GitHub builds Lite and runs the tests on all systems, but nobody has used these changes there. That matters most for the ALSA change.
- **Full-screen lyrics.** macOS refused full screen during the last trial because the screen was locked. How the window reopens after them is covered by a test only.
- **Real sound output, VoiceOver and updating the app.** The new names and states were checked in tests or code, not by listening.
- Items in the recommendations come from reading the code unless they say otherwise.
