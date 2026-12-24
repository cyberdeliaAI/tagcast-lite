//! Keeps one copy running per computer user. Two copies would overwrite each
//! other's favourites and history, and one could lose its sign-in.
//!
//! The running copy holds a lock file, which the system releases even after a
//! crash. A second start asks it to show its window, over a connection that
//! only this computer can reach.

use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use tagcast_player::account::{create_private_dir, write_private};

const LOCK: &str = "running.lock";
/// Where the running copy listens, and the word that a request must open with.
/// Windows does not let others read a locked file, so this is a file of its own.
const ADDRESS: &str = "running.address";
const SHOWN: &[u8] = b"shown";

/// Held by the only running copy.
#[derive(Default)]
pub struct Running {
    _lock: Option<File>,
    window: Option<(TcpListener, String)>,
}

pub enum Start {
    /// No other copy runs until the value is dropped.
    Only(Running),
    /// The running copy shows its window.
    Shown,
    /// Another copy runs, but it did not answer in time.
    NoAnswer,
}

/// A second start waits for the window of the running copy to appear.
pub struct ShowRequest(TcpStream);

impl ShowRequest {
    pub fn confirm(mut self) {
        let _ = self.0.write_all(SHOWN);
    }
}

/// Starts the only copy, or has the running one show its window. A copy that is
/// quitting does not answer, so this keeps trying both for as long as `patience`.
pub fn start(folder: &Path, patience: Duration) -> Start {
    let until = Instant::now() + patience;
    loop {
        match lock(folder) {
            Ok(Some(lock)) => {
                return Start::Only(Running {
                    _lock: Some(lock),
                    window: listen(folder).ok(),
                });
            }
            Ok(None) => {}
            // Some network folders have no locks. That must not keep Lite closed.
            Err(_) => return Start::Only(Running::default()),
        }
        if ask(folder).is_ok() {
            return Start::Shown;
        }
        if Instant::now() >= until {
            return Start::NoAnswer;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// The lock, or `None` while another copy holds it.
pub fn lock(folder: &Path) -> io::Result<Option<File>> {
    create_private_dir(folder)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join(LOCK))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn listen(folder: &Path) -> io::Result<(TcpListener, String)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    // Keeps web pages and other programs that try ports from raising the window.
    let word = format!("{:032x}", fastrand::u128(..));
    let port = listener.local_addr()?.port();
    write_private(&folder.join(ADDRESS), |file| write!(file, "{port} {word}"))?;
    Ok((listener, word))
}

fn ask(folder: &Path) -> io::Result<()> {
    let address = std::fs::read_to_string(folder.join(ADDRESS))?;
    let (port, word) = address
        .split_once(' ')
        .and_then(|(port, word)| Some((port.parse().ok()?, word)))
        .ok_or(io::ErrorKind::InvalidData)?;
    let mut stream = TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        Duration::from_millis(500),
    )?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(word.as_bytes())?;
    let mut answer = [0; SHOWN.len()];
    stream.read_exact(&mut answer)?;
    if answer != SHOWN {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

impl Running {
    /// Passes on requests to show the window. `wake` runs after each one.
    pub fn requests(&mut self, wake: impl Fn() + Send + 'static) -> mpsc::Receiver<ShowRequest> {
        let (send, receive) = mpsc::channel();
        if let Some((listener, word)) = self.window.take() {
            let _ = thread::Builder::new()
                .name("show-window".into())
                .spawn(move || {
                    for stream in listener.incoming() {
                        let Ok(mut stream) = stream else {
                            thread::sleep(Duration::from_millis(100));
                            continue;
                        };
                        let mut said = vec![0; word.len()];
                        let known = stream
                            .set_read_timeout(Some(Duration::from_secs(1)))
                            .and_then(|()| stream.read_exact(&mut said))
                            .is_ok_and(|()| said == word.as_bytes());
                        if known {
                            if send.send(ShowRequest(stream)).is_err() {
                                return;
                            }
                            wake();
                        }
                    }
                });
        }
        receive
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Long enough for the slowest build machine. No test waits for it to pass.
    const LONG: Duration = Duration::from_secs(60);

    fn only(folder: &Path) -> Running {
        // Windows may take a moment to release the lock of a closed file.
        match start(folder, LONG) {
            Start::Only(running) => running,
            _ => panic!("another copy holds the lock"),
        }
    }

    #[test]
    fn a_second_start_shows_the_open_window_and_ends() {
        let folder = tempfile::tempdir().unwrap();
        let mut first = only(folder.path());
        let requests = first.requests(|| {});
        thread::scope(|scope| {
            let second = scope.spawn(|| start(folder.path(), LONG));
            requests.recv_timeout(LONG).unwrap().confirm();
            assert!(matches!(second.join().unwrap(), Start::Shown));
        });
    }

    #[test]
    fn a_start_while_the_first_copy_quits_opens_a_new_window() {
        let folder = tempfile::tempdir().unwrap();
        let mut first = only(folder.path());
        let requests = first.requests(|| {});
        thread::scope(|scope| {
            let second = scope.spawn(|| start(folder.path(), LONG));
            // The second start is waiting for an answer when the first copy ends.
            let request = requests.recv_timeout(LONG).unwrap();
            drop((request, requests, first));
            assert!(matches!(second.join().unwrap(), Start::Only(_)));
        });
    }

    #[test]
    fn a_copy_that_does_not_answer_keeps_a_second_one_closed() {
        let folder = tempfile::tempdir().unwrap();
        let first = only(folder.path());
        std::fs::remove_file(folder.path().join(ADDRESS)).unwrap();
        assert!(matches!(
            start(folder.path(), Duration::ZERO),
            Start::NoAnswer
        ));
        assert!(lock(folder.path()).unwrap().is_none());
        drop(first);
        only(folder.path());
    }

    #[test]
    fn only_a_start_of_lite_can_ask_for_the_window() {
        let folder = tempfile::tempdir().unwrap();
        let mut first = only(folder.path());
        let address = first.window.as_ref().unwrap().0.local_addr().unwrap();
        let requests = first.requests(|| {});
        let mut stranger = TcpStream::connect(address).unwrap();
        stranger
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        // The connection ends without an answer, by a close or a reset.
        let mut answer = Vec::new();
        let _ = stranger.read_to_end(&mut answer);
        assert!(answer.is_empty());
        assert!(requests.try_recv().is_err());
    }
}
