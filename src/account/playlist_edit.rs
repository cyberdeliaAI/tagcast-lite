//! An explicitly granted, temporary connection that can only append to playlists.

use super::*;

pub(super) const WRITE_SCOPE: &str = "user.library:write";
const PLAYLIST_SCOPES: &str = "user.library:read user.account:read user.library:write";

pub struct PlaylistAccess {
    account: Account,
    owner: String,
}

pub struct Target {
    pub library: LibraryStamp,
    pub playlist: u64,
    pub title: String,
    pub track: u64,
    pub already_present: bool,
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
        let present = if !stamp.revision.is_empty() && stamp == target.library {
            target.already_present
        } else {
            let library = read_account.read_api(stop, "library")?;
            inspect(&library, target)?
        };
        if present {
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
                    "mode": "appendplaylist", "playlist": target.playlist, "tracks": [target.track],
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
                    && has_track(&value["tracks"], target.track) =>
            {
                return Ok(Outcome::Present);
            }
            _ => {}
        }
        let present = read_account
            .read_api(stop, "library")
            .and_then(|library| inspect(&library, target))
            .unwrap_or(false);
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

fn has_track(ids: &Value, track: u64) -> bool {
    ids.as_array()
        .is_some_and(|ids| ids.iter().any(|id| number(id) == track))
}

fn inspect(value: &Value, target: &Target) -> Result<bool> {
    let library = &value["library"];
    let tracks = &library["tracks"];
    let track = &tracks[target.track.to_string()];
    if track.is_null()
        || truth(entry(track, tracks, "trashed"))
        || !entry(track, tracks, "file")
            .as_str()
            .is_some_and(crate::transport::valid_track_path)
    {
        return Err(Failure::Invalid(
            "The song is no longer available in this library",
        ));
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
    Ok(has_track(ids, target.track))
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
            "tracks": {"map":{"file":0,"trashed":1}, "101":["/128/example/101",false]},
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
        let mut target = Target {
            library: library.stamp(),
            playlist: 10,
            title: "Mix".into(),
            track: 101,
            already_present: false,
        };
        assert!(!inspect(&fixture, &target).unwrap());
        fixture["library"]["playlists"]["10"][3] = json!([102, 103, 102, "101"]);
        assert!(inspect(&fixture, &target).unwrap());
        fixture["library"]["playlists"]["10"][0] = json!("Renamed");
        assert!(inspect(&fixture, &target).is_err());
        target.playlist = 12;
        target.title = "History".into();
        assert!(inspect(&fixture, &target).is_err());
        fixture["library"]["tracks"]["101"][1] = json!(true);
        assert!(inspect(&fixture, &target).is_err());
    }
}
