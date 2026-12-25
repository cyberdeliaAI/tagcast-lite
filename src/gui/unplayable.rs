//! Going on with the next song when iBroadcast cannot deliver one.

use tagcast_player::audio::{Phase, Snapshot};

/// Seconds of sound that show that songs do play.
pub(super) const PLAYS: f64 = 3.0;
/// After this many in a row the cause is probably not the songs.
const LIMIT: u8 = 3;

#[derive(Debug, PartialEq)]
pub(super) enum Next {
    /// Leave the player as it is, with its own message.
    Stay,
    Skip,
    /// Several songs in a row failed.
    GiveUp,
}

/// The songs that failed one straight after the other.
#[derive(Default)]
pub(super) struct Unplayable(u8);

impl Unplayable {
    /// Starts counting again: a song plays, or the listener chose another.
    pub fn reset(&mut self) {
        self.0 = 0;
    }

    /// What to do about a song that stopped with an error. `more` says whether
    /// another song follows it.
    pub fn failed(&mut self, snapshot: &Snapshot, more: bool) -> Next {
        let Phase::Failed(failure) = &snapshot.phase else {
            return Next::Stay;
        };
        // A lost connection or output would fail the next song just the same.
        if !more || snapshot.paused || snapshot.device_error || !failure.concerns_song() {
            return Next::Stay;
        }
        self.0 += 1;
        if self.0 >= LIMIT {
            self.0 = 0;
            return Next::GiveUp;
        }
        Next::Skip
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tagcast_player::{Failure, audio::Output};

    fn stopped(failure: Failure) -> Snapshot {
        let mut snapshot = Output::new(48_000).snapshot();
        snapshot.phase = Phase::Failed(failure);
        snapshot
    }

    #[test]
    fn a_broken_song_is_skipped_until_three_fail_in_a_row() {
        let mut songs = Unplayable::default();
        for failure in [Failure::Unsupported, Failure::Refused] {
            assert_eq!(songs.failed(&stopped(failure), true), Next::Skip);
        }
        let missing = stopped(Failure::Http(404));
        assert_eq!(songs.failed(&missing, true), Next::GiveUp);
        // Starting again by hand gets the same patience.
        assert_eq!(songs.failed(&missing, true), Next::Skip);
        songs.reset();
        assert_eq!(songs.failed(&missing, true), Next::Skip);
        assert_eq!(songs.failed(&missing, true), Next::Skip);
        assert_eq!(songs.failed(&missing, true), Next::GiveUp);
    }

    #[test]
    fn only_a_problem_with_the_song_itself_skips_it() {
        let mut songs = Unplayable::default();
        for failure in [
            Failure::Network,
            Failure::Auth,
            Failure::Security,
            Failure::SeekUnavailable,
            Failure::Http(429),
            Failure::Http(503),
        ] {
            assert_eq!(songs.failed(&stopped(failure), true), Next::Stay);
        }
        let broken = stopped(Failure::Unsupported);
        let mut paused = broken.clone();
        paused.paused = true;
        assert_eq!(songs.failed(&paused, true), Next::Stay);
        let mut unplugged = broken.clone();
        unplugged.device_error = true;
        assert_eq!(songs.failed(&unplugged, true), Next::Stay);
        assert_eq!(songs.failed(&broken, false), Next::Stay);
    }
}
