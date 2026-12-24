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
            tracks,
            missing,
        }
    }
}

/// The library on iBroadcast as one round of additions found it. An addition
/// changes only the playlist it goes to, so one look serves every target.
#[derive(Default)]
pub struct Checked {
    stamp: Option<LibraryStamp>,
    library: Option<Value>,
}

impl Checked {
    /// The tracks `target` still needs. `read` fetches the status or the library.
    fn missing(
        &mut self,
        target: &Target,
        owner: &str,
        mut read: impl FnMut(&str) -> Result<Value>,
    ) -> Result<Vec<u64>> {
        let stamp = match &self.stamp {
            Some(stamp) => stamp,
            None => {
                let stamp = LibraryStamp::from_status(&read("status")?)?;
                check_owner(&stamp, owner)?;
                self.stamp.insert(stamp)
            }
        };
        if !stamp.revision.is_empty() && *stamp == target.library {
            return Ok(target.missing.clone());
        }
        let library = match &self.library {
            Some(library) => library,
            None => self.library.insert(read("library")?),
        };
        inspect(library, target)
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

    /// Adds the missing tracks. Use one `checked` for all playlists of a round.
    pub fn append(
        &self,
        target: &Target,
        checked: &mut Checked,
        stop: &CancellationToken,
    ) -> Result<Outcome> {
        check_owner(&target.library, &self.owner)?;
        self.session.publish(|| Ok(()))?;
        let missing = checked.missing(target, &self.owner, |mode| {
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
            Ok(value)
                if value["result"] == true
                    && number(&value["playlist_id"]) == target.playlist
                    && value["tracks"].is_array()
                    && missing_from_response(&target.tracks, &value["tracks"]).is_empty() =>
            {
                return Ok(Outcome::Present);
            }
            _ => {}
        }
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
                "Some songs are no longer available. Reload the library and choose the album again"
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
        let status =
            |revision: &str| json!({"user": {"id": "42"}, "status": {"lastmodified": revision}});
        let stamp = LibraryStamp::from_status(&status("1")).unwrap();
        let targets = [(10, "First"), (11, "Second"), (12, "Third")]
            .map(|(id, title)| Target::new(stamp.clone(), &playlist(id, title), vec![101, 102]));
        for (revision, expected) in [("1", vec!["status"]), ("2", vec!["status", "library"])] {
            let mut reads = Vec::new();
            let mut checked = Checked::default();
            let missing = targets.each_ref().map(|target| {
                checked.missing(target, "42", |mode| {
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
        let other = Checked::default().missing(&targets[0], "43", |_| Ok(status("1")));
        assert!(other.is_err(), "another account");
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
