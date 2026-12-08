//! An explicitly granted, temporary connection that can only append to playlists.

use std::collections::HashSet;

use super::*;

pub(super) const WRITE_SCOPE: &str = "user.library:write";
const PLAYLIST_SCOPES: &str = "user.library:read user.account:read user.library:write";

pub struct PlaylistAccess {
    account: Account,
    owner: String,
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
    pub fn authorize(
        read_account: &Account,
        owner: &str,
        session: Session,
        stop: &CancellationToken,
        display: impl Fn(&str, &str),
    ) -> Result<Self> {
        let mut tokens = Account::device_login(
            &read_account.http,
            &read_account.client_id,
            PLAYLIST_SCOPES,
            stop,
            display,
        )?;
        if !tokens.playlist_write {
            return Err(Failure::Invalid(
                "iBroadcast did not grant library write access",
            ));
        }
        tokens.owner = owner.to_owned();
        let account = Account {
            http: read_account.http.clone(),
            client_id: read_account.client_id.clone(),
            tokens: Mutex::new(tokens),
            refresh_gate: Mutex::new(()),
            persist_tokens: false,
            session,
        };
        let status = account.read_api(stop, "status")?;
        check_owner(&LibraryStamp::from_status(&status)?, owner)?;
        read_account.session.publish(|| Ok(()))?;
        account.session.publish(|| Ok(()))?;
        Ok(Self {
            account,
            owner: owner.to_owned(),
        })
    }

    pub fn belongs_to(&self, owner: &str) -> bool {
        self.owner == owner
    }

    pub fn append(
        &self,
        read_account: &Account,
        target: &Target,
        stop: &CancellationToken,
    ) -> Result<Outcome> {
        check_owner(&target.library, &self.owner)?;
        let status = read_account.read_api(stop, "status")?;
        let stamp = LibraryStamp::from_status(&status)?;
        check_owner(&stamp, &self.owner)?;
        let refreshed;
        let missing = if !stamp.revision.is_empty() && stamp == target.library {
            &target.missing
        } else {
            let library = read_account.read_api(stop, "library")?;
            refreshed = inspect(&library, target)?;
            &refreshed
        };
        if missing.is_empty() {
            return Ok(Outcome::AlreadyPresent);
        }
        let tokens = self.account.live_tokens(stop)?;
        if !tokens.playlist_write {
            return Err(Failure::Auth);
        }
        read_account.session.publish(|| Ok(()))?;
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
            Err(Failure::Auth) => return Err(Failure::Auth),
            Ok(value) if value["authenticated"] == false => return Err(Failure::Auth),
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
        let present = read_account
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
    fn only_a_granted_scope_allows_writes_and_refresh_honours_scope_changes() {
        let response = |scope: Value| {
            serde_json::from_value(json!({
                "access_token": "fixture",
                "refresh_token": "fixture-refresh",
                "expires_in": 600,
                "scope": scope,
            }))
            .unwrap()
        };
        assert!(!SCOPES.split_whitespace().any(|scope| scope == WRITE_SCOPE));
        assert!(
            PLAYLIST_SCOPES
                .split_whitespace()
                .any(|scope| scope == WRITE_SCOPE)
        );
        assert!(!grant(response(json!(SCOPES)), None).unwrap().playlist_write);
        assert!(!grant(response(Value::Null), None).unwrap().playlist_write);
        let write = grant(response(json!([WRITE_SCOPE])), None).unwrap();
        assert!(write.playlist_write);
        assert!(
            grant(response(Value::Null), Some(&write))
                .unwrap()
                .playlist_write
        );
        assert!(
            !grant(response(json!([SCOPES])), Some(&write))
                .unwrap()
                .playlist_write
        );
        let stored = serde_json::to_value(&write).unwrap();
        assert!(
            !serde_json::from_value::<Tokens>(stored)
                .unwrap()
                .playlist_write
        );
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
