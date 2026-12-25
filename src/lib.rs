pub mod account;
pub mod audio;
pub mod lyrics;
pub mod transport;

use std::{fmt, io};

pub use reqwest::Url;
pub use tokio_util::sync::CancellationToken;

pub const APP_NAME: &str = "Tagcast Lite";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Failure {
    Cancelled,
    Network,
    Security,
    Auth,
    /// iBroadcast accepts the session but not this one song.
    Refused,
    PlaylistAuth,
    Http(u16),
    Unsupported,
    Invalid(&'static str),
    ResponseTooLarge,
    SeekUnavailable,
}

impl Failure {
    pub fn temporary(&self) -> bool {
        matches!(
            self,
            Self::Network | Self::Http(408 | 500 | 502 | 503 | 504)
        )
    }

    /// Whether another song could still play. A lost connection, an ended
    /// session or a server that asks for patience would stop that one too.
    pub fn concerns_song(&self) -> bool {
        match self {
            Self::Unsupported | Self::Refused => true,
            Self::Http(status) => (400..500).contains(status) && !matches!(status, 408 | 429),
            _ => false,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Playback cancelled"),
            Self::Network => f.write_str("The iBroadcast connection was interrupted"),
            Self::Security => f.write_str("Could not verify the secure iBroadcast connection"),
            Self::Auth => f.write_str("iBroadcast refused the session. Sign in again"),
            Self::Refused => f.write_str("iBroadcast refused to play this song"),
            Self::PlaylistAuth => {
                f.write_str("iBroadcast refused playlist access. Enable it again to continue.")
            }
            Self::Http(status) => write!(f, "iBroadcast returned HTTP {status}"),
            Self::Unsupported => f.write_str("This audio format or stream is unsupported"),
            Self::Invalid(message) => f.write_str(message),
            Self::ResponseTooLarge => f.write_str("Response exceeds the size limit"),
            Self::SeekUnavailable => f.write_str("This position is not yet seekable"),
        }
    }
}

impl std::error::Error for Failure {}

impl From<Failure> for io::Error {
    fn from(failure: Failure) -> Self {
        let kind = match failure {
            Failure::SeekUnavailable => io::ErrorKind::Unsupported,
            Failure::Cancelled => io::ErrorKind::BrokenPipe,
            _ => io::ErrorKind::Other,
        };
        Self::new(kind, failure)
    }
}

pub type Result<T> = std::result::Result<T, Failure>;
