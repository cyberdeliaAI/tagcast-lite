//! Append to playlists using the signed-in account’s library write scope.

use std::collections::HashSet;

use super::*;

pub(super) const WRITE_SCOPE: &str = "user.library:write";

pub struct PlaylistAccess {
    account: Arc<Account>,
    owner: String,
    session: Session,
}

pub struct Target {
    library: LibraryStamp,
    playlist: u64,
    title: String,
    /// What the playlist held in the copy it was chosen from.
    before: Vec<u64>,
    tracks: Vec<u64>,
    missing: Vec<u64>,
}

impl Target {
    pub fn new(library: LibraryStamp, playlist: &Playlist, tracks: Vec<u64>) -> Self {
        let missing = missing_tracks(&tracks, playlist.tracks.iter().copied());
        Self {
            library,
            playlist: playlist.id,
            title: playlist.title.clone(),
            before: playlist.tracks.clone(),
            tracks,
            missing,
        }
    }

    /// The playlist after adding `added`, going by the tracks in the reply. The
    /// guide does not say whether those are the whole playlist or only the
    /// additions. `None` if they are neither, so something else changed too.
    fn after(&self, added: &[u64], reply: &Value) -> Option<Vec<u64>> {
        let ids = reply.as_array()?.iter().map(number);
        let reply: Vec<u64> = ids.filter(|id| *id > 0).collect();
        let [listed, sent] = [&reply[..], added].map(|ids| ids.iter().collect::<HashSet<_>>());
        if self.before.iter().all(|id| listed.contains(id)) {
            return Some(reply);
        }
        reply
            .iter()
            .all(|id| sent.contains(id))
            .then(|| [&self.before, added].concat())
    }
}

/// One round of additions: what it found on iBroadcast and what it changed. An
/// addition changes only the playlist it goes to, so one look serves every target.
#[derive(Default)]
pub struct Round {
    found: Option<LibraryStamp>,
    library: Option<Value>,
    changed: Vec<(u64, Vec<u64>)>,
    /// More changed than this round can account for.
    outdated: bool,
}

/// What a round means for Lite's own copy of the library.
#[derive(Debug, PartialEq)]
pub enum Refresh {
    /// Nothing changed.
    Nothing,
    /// Only these playlists changed.
    Playlists(PlaylistChanges),
    /// Only fetching the library again shows what it holds now.
    Library,
}

#[derive(Debug, PartialEq)]
pub struct PlaylistChanges {
    /// The copy of the library that the changes were made to.
    pub from: LibraryStamp,
    pub to: LibraryStamp,
    /// Playlist ids with the tracks they hold now.
    pub playlists: Vec<(u64, Vec<u64>)>,
}

impl Library {
    /// Takes over the changes, or returns false when they were made to another
    /// copy than this one.
    pub fn apply(&mut self, changes: &PlaylistChanges) -> bool {
        if self.stamp() != changes.from {
            return false;
        }
        for (id, tracks) in &changes.playlists {
            if let Some(playlist) = self.playlists.iter_mut().find(|list| list.id == *id) {
                playlist.tracks.clone_from(tracks);
            }
        }
        self.revision.clone_from(&changes.to.revision);
        true
    }
}

impl Round {
    /// The tracks `target` still needs. `read` fetches the status or the library.
    fn missing(
        &mut self,
        target: &Target,
        owner: &str,
        mut read: impl FnMut(&str) -> Result<Value>,
    ) -> Result<Vec<u64>> {
        let found = match &self.found {
            Some(found) => found,
            None => {
                let found = LibraryStamp::from_status(&read("status")?)?;
                check_owner(&found, owner)?;
                self.found.insert(found)
            }
        };
        if !found.revision.is_empty() && *found == target.library {
            return Ok(target.missing.clone());
        }
        self.outdated = true;
        let library = match &self.library {
            Some(library) => library,
            None => self.library.insert(read("library")?),
        };
        inspect(library, target)
    }

    /// Takes the reply to a request to add `sent`. Returns false when it does
    /// not confirm that every track is in the playlist now.
    fn confirm(&mut self, target: &Target, sent: &[u64], reply: &Value) -> bool {
        let tracks = &reply["tracks"];
        let confirmed = reply["result"] == true
            && number(&reply["playlist_id"]) == target.playlist
            && missing_from_response(sent, tracks).is_empty();
        if confirmed {
            match target.after(sent, tracks) {
                Some(after) => self.changed.push((target.playlist, after)),
                None => self.outdated = true,
            }
        }
        confirmed
    }

    /// Ends the round. `status` reads the status, to learn the revision that the
    /// additions gave the library.
    fn finish(self, status: impl FnOnce() -> Result<Value>) -> Refresh {
        let from = match self.found {
            _ if self.outdated => return Refresh::Library,
            Some(from) if !self.changed.is_empty() => from,
            _ => return Refresh::Nothing,
        };
        let mut to = status()
            .and_then(|status| LibraryStamp::from_status(&status))
            .unwrap_or_else(|_| LibraryStamp {
                revision: String::new(),
                ..from.clone()
            });
        if (&to.owner, to.combined) != (&from.owner, from.combined) {
            return Refresh::Library;
        }
        // The old revision would still pass for the library before the change.
        // Without one, the next check looks at the library itself.
        if to.revision == from.revision {
            to.revision.clear();
        }
        Refresh::Playlists(PlaylistChanges {
            from,
            to,
            playlists: self.changed,
        })
    }
}

/// Keeps the source order and skips both existing tracks and repeated IDs.
pub fn missing_tracks(tracks: &[u64], existing: impl IntoIterator<Item = u64>) -> Vec<u64> {
    let mut existing = existing.into_iter();
    if let [track] = tracks {
        return if existing.any(|id| id == *track) {
            Vec::new()
        } else {
            vec![*track]
        };
    }
    let mut missing: HashSet<_> = tracks.iter().copied().collect();
    for id in existing {
        missing.remove(&id);
        if missing.is_empty() {
            break;
        }
    }
    tracks
        .iter()
        .copied()
        .filter(|id| missing.remove(id))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Present,
    AlreadyPresent,
    Unconfirmed,
}

impl PlaylistAccess {
    pub fn for_account(account: &Arc<Account>, owner: &str, session: Session) -> Option<Self> {
        let tokens = account.tokens.lock().unwrap();
        (grant_matches(&tokens, owner) && !tokens.playlist_editing_off).then(|| Self {
            account: account.clone(),
            owner: owner.to_owned(),
            session,
        })
    }

    pub fn set_enabled(account: &Account, owner: &str, enabled: bool) -> Result<bool> {
        account.session.publish(|| {
            let mut stored = account.tokens.lock().unwrap();
            if !grant_matches(&stored, owner) {
                return Ok(false);
            }
            let editing_off = !enabled;
            if stored.playlist_editing_off == editing_off {
                return Ok(true);
            }
            let mut next = stored.clone();
            next.playlist_editing_off = editing_off;
            save_tokens(&account.client_id, &next)?;
            *stored = next;
            Ok(true)
        })
    }

    pub fn authorize(
        read_account: &Arc<Account>,
        owner: &str,
        session: Session,
        stop: &CancellationToken,
        display: impl Fn(&str, &str),
    ) -> Result<Self> {
        let tokens = Account::device_login(
            &read_account.http,
            &read_account.client_id,
            SCOPES,
            stop,
            display,
        )?;
        if !tokens.playlist_write {
            return Err(Failure::Invalid(
                "iBroadcast did not grant library write access",
            ));
        }
        // Verify the identity of the newly approved grant before replacing the
        // current read-only credentials. This temporary account never saves them.
        let temporary = Account {
            http: read_account.http.clone(),
            client_id: read_account.client_id.clone(),
            tokens: Mutex::new(tokens),
            refresh_gate: Mutex::new(()),
            persist_tokens: false,
            session: session.clone(),
        };
        let status = temporary.read_api(stop, "status")?;
        check_owner(&LibraryStamp::from_status(&status)?, owner)?;
        let mut next = temporary.tokens.into_inner().unwrap();
        if !next.playlist_write {
            return Err(Failure::PlaylistAuth);
        }
        next.owner = owner.to_owned();
        let _gate = read_account.refresh_gate.lock().unwrap();
        read_account.session.publish(|| {
            session.publish(|| {
                let mut current = read_account.tokens.lock().unwrap();
                if stop.is_cancelled() || current.owner != owner {
                    return Err(Failure::Cancelled);
                }
                save_tokens(&read_account.client_id, &next)?;
                *current = next;
                Ok(())
            })
        })?;
        Ok(Self {
            account: read_account.clone(),
            owner: owner.to_owned(),
            session,
        })
    }

    pub fn belongs_to(&self, owner: &str) -> bool {
        self.owner == owner
    }

    pub fn enabled(&self) -> bool {
        let tokens = self.account.tokens.lock().unwrap();
        grant_matches(&tokens, &self.owner) && !tokens.playlist_editing_off
    }

    fn reject_write_grant(&self, used: &Tokens) -> Result<Outcome> {
        let _gate = self.account.refresh_gate.lock().unwrap();
        self.account.session.publish(|| {
            let mut current = self.account.tokens.lock().unwrap();
            if current.access == used.access && current.owner == self.owner {
                current.playlist_write = false;
                save_tokens(&self.account.client_id, &current)?;
            }
            Err(Failure::PlaylistAuth)
        })
    }

    /// Adds the missing tracks. Use one `round` for playlists chosen together.
    pub fn append(
        &self,
        target: &Target,
        round: &mut Round,
        stop: &CancellationToken,
    ) -> Result<Outcome> {
        check_owner(&target.library, &self.owner)?;
        self.session.publish(|| Ok(()))?;
        let missing = round.missing(target, &self.owner, |mode| {
            self.account.read_api(stop, mode)
        })?;
        if missing.is_empty() {
            return Ok(Outcome::AlreadyPresent);
        }
        let tokens = self.account.live_tokens(stop)?;
        if !grant_matches(&tokens, &self.owner) || tokens.playlist_editing_off {
            return Err(Failure::PlaylistAuth);
        }
        self.session.publish(|| Ok(()))?;
        self.account.session.publish(|| Ok(()))?;
        if stop.is_cancelled() {
            return Err(Failure::Cancelled);
        }

        // Send once. A lost response can mean the server applied the change.
        let response = self.account.http.send(
            stop,
            self.account
                .http
                .client
                .post("https://api.ibroadcast.com")
                .bearer_auth(&tokens.access)
                .json(&json!({
                    "mode": "appendplaylist", "playlist": target.playlist, "tracks": missing,
                    "client": "tagcast-player", "version": VERSION, "device_name": APP_NAME,
                })),
        );
        let receipt = response.and_then(check_status).and_then(|response| {
            self.account
                .http
                .object::<Value>(stop, response, 4 * 1024 * 1024)
        });
        match receipt {
            Err(Failure::Auth) => return self.reject_write_grant(&tokens),
            Ok(value) if value["authenticated"] == false => {
                return self.reject_write_grant(&tokens);
            }
            Ok(value) if value["result"] == false => {
                return Err(Failure::Invalid("iBroadcast declined the playlist change"));
            }
            Ok(value) if round.confirm(target, &missing, &value) => {
                return Ok(Outcome::Present);
            }
            _ => {}
        }
        round.outdated = true;
        let present = self
            .account
            .read_api(stop, "library")
            .and_then(|library| inspect(&library, target))
            .is_ok_and(|missing| missing.is_empty());
        Ok(if present {
            Outcome::Present
        } else {
            Outcome::Unconfirmed
        })
    }

    pub fn finish(&self, round: Round, stop: &CancellationToken) -> Refresh {
        round.finish(|| self.account.read_api(stop, "status"))
    }
}

fn grant_matches(tokens: &Tokens, owner: &str) -> bool {
    tokens.playlist_write && !owner.is_empty() && tokens.owner == owner
}

fn check_owner(stamp: &LibraryStamp, owner: &str) -> Result<()> {
    if stamp.owner != owner || owner.is_empty() {
        return Err(Failure::Invalid(
            "Use the same iBroadcast account to edit its playlists",
        ));
    }
    Ok(())
}

fn missing_from_response(tracks: &[u64], ids: &Value) -> Vec<u64> {
    missing_tracks(tracks, ids.as_array().into_iter().flatten().map(number))
}

fn inspect(value: &Value, target: &Target) -> Result<Vec<u64>> {
    let library = &value["library"];
    let tracks = &library["tracks"];
    for id in &target.tracks {
        let track = &tracks[id.to_string()];
        if track.is_null()
            || truth(entry(track, tracks, "trashed"))
            || !entry(track, tracks, "file")
                .as_str()
                .is_some_and(crate::transport::valid_track_path)
        {
            return Err(Failure::Invalid(if target.tracks.len() == 1 {
                "The song is no longer available in this library"
            } else {
                "Some songs are no longer available. Reload the library and choose them again"
            }));
        }
    }
    let playlists = &library["playlists"];
    let playlist = &playlists[target.playlist.to_string()];
    let ids = entry(playlist, playlists, "tracks");
    if !ids.is_array()
        || !editable_playlist(playlist, playlists)
        || playlist_title(playlist, playlists) != target.title
    {
        return Err(Failure::Invalid(
            "The playlist changed in iBroadcast. Reload the library and choose it again",
        ));
    }
    Ok(missing_from_response(&target.tracks, ids))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_scope_survives_restart_and_refresh_for_the_same_account() {
        let response = |scope: Value| {
            serde_json::from_value(json!({
                "access_token": "fixture",
                "refresh_token": "fixture-refresh",
                "expires_in": 600,
                "scope": scope,
            }))
            .unwrap()
        };
        let read = "user.library:read user.account:read";
        assert!(SCOPES.split_whitespace().any(|scope| scope == WRITE_SCOPE));
        assert!(
            !grant(response(json!(read)), None, true)
                .unwrap()
                .playlist_write
        );
        assert!(
            !grant(response(Value::Null), None, false)
                .unwrap()
                .playlist_write
        );
        let mut write = grant(response(Value::Null), None, true).unwrap();
        write.owner = "42".into();
        let stored = serde_json::to_value(&write).unwrap();
        let restored: Tokens = serde_json::from_value(stored.clone()).unwrap();
        assert!(grant_matches(&restored, "42"));
        assert!(!grant_matches(&restored, "43"));
        assert!(!grant_matches(&restored, ""));
        assert!(
            grant(response(Value::Null), Some(&restored), false)
                .unwrap()
                .playlist_write
        );
        assert!(
            !grant(response(json!([read])), Some(&restored), false)
                .unwrap()
                .playlist_write
        );

        let mut disabled = restored;
        disabled.playlist_editing_off = true;
        let restored: Tokens =
            serde_json::from_slice(&serde_json::to_vec(&disabled).unwrap()).unwrap();
        assert!(restored.playlist_editing_off);
        assert!(
            grant(response(Value::Null), Some(&restored), false)
                .unwrap()
                .playlist_editing_off
        );

        let mut old = stored;
        old.as_object_mut().unwrap().remove("playlist_write");
        old.as_object_mut().unwrap().remove("playlist_editing_off");
        let old: Tokens = serde_json::from_value(old).unwrap();
        assert!(!grant_matches(&old, "42"));
        assert!(!old.playlist_editing_off);
    }

    #[test]
    fn a_round_of_additions_reads_the_library_at_most_once() {
        let library = json!({"library": {
            "tracks": {"101": {"title": "One", "file": "/128/example/101"},
                       "102": {"title": "Two", "file": "/128/example/102"}},
            "albums": {},
            "artists": {},
            "playlists": {"10": {"name": "First", "tracks": []},
                          "11": {"name": "Second", "tracks": [101]},
                          "12": {"name": "Renamed", "tracks": []}},
        }});
        let playlist = |id, title: &str| Playlist {
            id,
            title: title.into(),
            ..Library::parse(&library).unwrap().playlists.remove(0)
        };
        let stamp = LibraryStamp::from_status(&status("1")).unwrap();
        let targets = [(10, "First"), (11, "Second"), (12, "Third")]
            .map(|(id, title)| Target::new(stamp.clone(), &playlist(id, title), vec![101, 102]));
        for (revision, expected) in [("1", vec!["status"]), ("2", vec!["status", "library"])] {
            let mut reads = Vec::new();
            let mut round = Round::default();
            let missing = targets.each_ref().map(|target| {
                round.missing(target, "42", |mode| {
                    reads.push(mode.to_owned());
                    Ok(match mode {
                        "status" => status(revision),
                        _ => library.clone(),
                    })
                })
            });
            assert_eq!(reads, expected);
            assert_eq!(missing[0].as_deref(), Ok([101, 102].as_slice()));
            if revision == "2" {
                assert_eq!(missing[1].as_deref(), Ok([102].as_slice()));
                assert!(missing[2].is_err(), "a renamed playlist is not touched");
            }
        }
        let other = Round::default().missing(&targets[0], "43", |_| Ok(status("1")));
        assert!(other.is_err(), "another account");
    }

    fn status(revision: &str) -> Value {
        json!({"user": {"id": "42"}, "status": {"lastmodified": revision}})
    }

    /// Three playlists, as fetched at revision 1.
    fn known_library() -> Library {
        let mut library = Library::parse(&json!({"library": {
            "tracks": {},
            "albums": {},
            "artists": {},
            "playlists": {"10": {"name": "First", "tracks": [101, 102, 101]},
                          "11": {"name": "Second", "tracks": [102]},
                          "12": {"name": "Third", "tracks": []}},
        }}))
        .unwrap();
        library.owner = "42".into();
        library.revision = "1".into();
        library
    }

    fn tracks(library: &Library, id: u64) -> &[u64] {
        let playlist = library.playlists.iter().find(|list| list.id == id);
        &playlist.unwrap().tracks
    }

    /// Adds tracks 102 and 103 to each playlist and answers with its reply.
    fn round(library: &Library, replies: &[(u64, Value)]) -> Round {
        let mut round = Round::default();
        for (id, reply) in replies {
            let playlist = library.playlists.iter().find(|list| list.id == *id);
            let target = Target::new(library.stamp(), playlist.unwrap(), vec![102, 103]);
            let sent = round.missing(&target, "42", |mode| {
                assert_eq!(mode, "status", "the library is known");
                Ok(status("1"))
            });
            let reply = json!({"result": true, "playlist_id": id, "tracks": reply});
            assert!(round.confirm(&target, &sent.unwrap(), &reply));
        }
        round
    }

    #[test]
    fn additions_update_the_library_without_fetching_it_again() {
        let mut library = known_library();
        let replies = [
            // The whole playlist, as iBroadcast holds it now.
            (10, json!([101, 102, "101", 103])),
            // Only the additions.
            (11, json!([103])),
            (12, json!([102, 103])),
        ];
        let Refresh::Playlists(changes) = round(&library, &replies).finish(|| Ok(status("2")))
        else {
            panic!("only playlists changed");
        };
        assert!(library.apply(&changes));
        assert_eq!(tracks(&library, 10), [101, 102, 101, 103]);
        assert_eq!(tracks(&library, 11), [102, 103]);
        assert_eq!(tracks(&library, 12), [102, 103]);

        // The next addition finds the library as Lite has it.
        assert!(library.stamp() == LibraryStamp::from_status(&status("2")).unwrap());
        let target = Target::new(library.stamp(), &library.playlists[0], vec![104]);
        let missing = Round::default().missing(&target, "42", |mode| {
            assert_eq!(mode, "status");
            Ok(status("2"))
        });
        assert_eq!(missing, Ok(vec![104]));

        assert!(!library.apply(&changes), "made to an earlier copy");
    }

    #[test]
    fn a_change_without_a_new_revision_is_checked_next_time() {
        for reply in [Err(Failure::Network), Ok(status("1")), Ok(status(""))] {
            let mut library = known_library();
            let refresh = round(&library, &[(11, json!([103]))]).finish(|| reply);
            let Refresh::Playlists(changes) = refresh else {
                panic!("the playlist changed");
            };
            assert!(library.apply(&changes));
            assert_eq!(tracks(&library, 11), [102, 103]);
            assert!(library.stamp().revision.is_empty());
        }
    }

    #[test]
    fn the_library_is_fetched_when_more_than_the_playlists_changed() {
        let library = known_library();
        let nothing = Round::default().finish(|| panic!("nothing to look up"));
        assert_eq!(nothing, Refresh::Nothing);

        let known = |id| Target::new(library.stamp(), &library.playlists[id], vec![102]);
        let mut present = Round::default();
        let missing = present.missing(&known(1), "42", |_| Ok(status("1")));
        assert_eq!(missing, Ok(vec![]));
        assert_eq!(present.finish(|| Ok(status("1"))), Refresh::Nothing);

        // Changed elsewhere before the addition.
        let mut stale = Round::default();
        let _ = stale.missing(&known(2), "42", |mode| match mode {
            "status" => Ok(status("2")),
            _ => Err(Failure::Network),
        });
        assert_eq!(stale.finish(|| Ok(status("3"))), Refresh::Library);

        // A track went missing from the playlist during the addition.
        let shorter = round(&library, &[(10, json!([102, 103]))]);
        assert_eq!(shorter.finish(|| Ok(status("2"))), Refresh::Library);

        // The account now combines the discs of a set, which changes its albums.
        let mut combined = status("2");
        combined["user"]["preferences"]["combine_sets"] = json!(true);
        let added = round(&library, &[(11, json!([103]))]);
        assert_eq!(added.finish(|| Ok(combined)), Refresh::Library);
    }

    #[test]
    fn only_a_complete_reply_confirms_an_addition() {
        let library = known_library();
        let target = Target::new(library.stamp(), &library.playlists[1], vec![102, 103, 104]);
        for reply in [
            json!({"result": true, "playlist_id": 11, "tracks": [102, 103]}),
            json!({"result": true, "playlist_id": 11}),
            json!({"result": true, "playlist_id": 10, "tracks": [102, 103, 104]}),
            json!({"playlist_id": 11, "tracks": [102, 103, 104]}),
        ] {
            let mut round = Round::default();
            assert!(!round.confirm(&target, &target.missing, &reply), "{reply}");
            assert!(round.changed.is_empty());
        }
    }

    #[test]
    fn checks_ordered_native_playlist_membership_and_rejects_stale_targets() {
        let mut fixture = json!({"library":{
            "tracks": {
                "map":{"file":0,"trashed":1},
                "101":["/128/example/101",false],
                "102":["/128/example/102",false],
                "103":["/128/example/103",false],
                "104":["/128/example/104",false],
            },
            "albums": {},
            "artists": {},
            "playlists": {
                "map":{"name":0,"type":1,"system_created":2,"tracks":3},
                "10":["Mix","playlist",false,[102,103,102]],
                "11":["Folder","folder",false,[10]],
                "12":["History",null,true,[101]]
            }
        }});
        let library = Library::parse(&fixture).unwrap();
        assert!(
            library
                .playlists
                .iter()
                .any(|playlist| playlist.id == 10 && playlist.editable)
        );
        assert_eq!(
            library
                .playlists
                .iter()
                .filter(|playlist| playlist.editable)
                .count(),
            1
        );
        let playlist = library
            .playlists
            .iter()
            .find(|playlist| playlist.id == 10)
            .unwrap();
        let mut target = Target::new(library.stamp(), playlist, vec![104, 102, 101, 104]);
        assert_eq!(target.missing, [104, 101]);
        assert_eq!(inspect(&fixture, &target).unwrap(), [104, 101]);
        fixture["library"]["playlists"]["10"][3] = json!([102, 103, 102, "101"]);
        assert_eq!(inspect(&fixture, &target).unwrap(), [104]);
        fixture["library"]["playlists"]["10"][3] = json!([102, 103, 102, "101", 104]);
        assert!(inspect(&fixture, &target).unwrap().is_empty());
        fixture["library"]["tracks"]["104"][1] = json!(true);
        assert!(inspect(&fixture, &target).is_err());
        fixture["library"]["tracks"]["104"][1] = json!(false);
        fixture["library"]["playlists"]["10"][0] = json!("Renamed");
        assert!(inspect(&fixture, &target).is_err());
        target.playlist = 12;
        target.title = "History".into();
        assert!(inspect(&fixture, &target).is_err());
        fixture["library"]["tracks"]["101"][1] = json!(true);
        assert!(inspect(&fixture, &target).is_err());
    }
}
