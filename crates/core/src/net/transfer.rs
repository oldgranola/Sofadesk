//! Sending and receiving files between paired devices.
//!
//! 1. The sender works out the file's size and BLAKE3 checksum, then sends a
//!    [`Message::FileOffer`] on the session.
//! 2. The receiver answers [`Message::FileAccept`] (or `FileReject`).
//! 3. The sender opens a separate one-way stream, writes the 8-byte transfer
//!    ID and then the file's bytes. Because each file has its own stream,
//!    mouse and keyboard messages on the session are never held up.
//! 4. The receiver writes to a temporary file while checking the size and
//!    checksum, then renames it into place (never over an existing file) and
//!    answers [`Message::FileDone`] with whether everything matched.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iroh::endpoint::Connection;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

use super::{MessageSender, NetError, Session};
use crate::message::Message;

/// Size of each piece read from disk and sent.
const CHUNK: usize = 256 * 1024;
/// How long to wait for the other side to accept (a person may be deciding),
/// or to confirm the file.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(120);
/// How long the receiver waits for the file's stream to start.
const STREAM_TIMEOUT: Duration = Duration::from_secs(30);

/// A file offered by another device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub transfer_id: u64,
    pub name: String,
    pub size: u64,
    pub blake3: String,
}

impl Offer {
    /// Reads an offer out of a message, if it is one.
    pub fn from_message(message: &Message) -> Option<Self> {
        match message {
            Message::FileOffer {
                transfer_id,
                name,
                size,
                blake3,
            } => Some(Self {
                transfer_id: *transfer_id,
                name: name.clone(),
                size: *size,
                blake3: blake3.clone(),
            }),
            _ => None,
        }
    }
}

/// How sending a file ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    /// Arrived complete, and the checksum matched.
    Delivered,
    /// The other device declined it.
    Rejected(String),
    /// Arrived, but the receiver found it damaged and discarded it.
    Damaged,
}

/// The standard folder for received files: `Downloads/SofaDesk` in the
/// user's home folder.
pub fn default_download_dir() -> PathBuf {
    let downloads = directories::UserDirs::new()
        .and_then(|d| d.download_dir().map(Path::to_path_buf))
        .or_else(|| directories::BaseDirs::new().map(|d| d.home_dir().join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."));
    downloads.join("SofaDesk")
}

/// Size and BLAKE3 checksum (64 hex characters) of a file.
pub async fn size_and_checksum(path: &Path) -> io::Result<(u64, String)> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut hasher = blake3::Hasher::new();
        let file = std::fs::File::open(&path)?;
        hasher.update_reader(file)?;
        let size = std::fs::metadata(&path)?.len();
        Ok((size, hasher.finalize().to_hex().to_string()))
    })
    .await
    .map_err(io::Error::other)?
}

/// Makes a received file name safe: only the last part of any path, no
/// control characters, no hidden or empty names, at most 200 bytes.
pub fn safe_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.').trim();
    let mut out = if trimmed.is_empty() {
        "file".to_string()
    } else {
        trimmed.to_string()
    };
    if out.len() > 200 {
        let mut end = 200;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    out
}

/// A path in `dir` for `name` that does not exist yet: `photo.jpg`, then
/// `photo (1).jpg`, `photo (2).jpg` ...
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("some number is free")
}

impl Session {
    /// Sends one file and waits until the other device confirms it.
    /// `progress(sent, total)` is called as bytes go out.
    ///
    /// This reads the session's messages while it waits. When another task
    /// is already reading them (such as the PC service's loop), use
    /// [`Outgoing::send_file`] instead.
    pub async fn send_file(
        &mut self,
        path: &Path,
        progress: impl FnMut(u64, u64),
    ) -> Result<SendOutcome, NetError> {
        let (sender, conn) = (self.sender(), self.connection());
        let transfer_id = getrandom::u64().unwrap_or(1);
        send_with(&sender, &conn, path, transfer_id, progress, self).await
    }

    async fn wait_for_answer(&mut self, id: u64) -> Result<Answer, NetError> {
        loop {
            let message = tokio::time::timeout(ANSWER_TIMEOUT, self.recv())
                .await
                .map_err(|_| NetError::Timeout)??;
            match message {
                Some(Message::Ping(n)) => self.send(&Message::Pong(n)).await?,
                Some(message) => {
                    if let Some((transfer_id, answer)) = Answer::from_message(&message)
                        && transfer_id == id
                    {
                        return Ok(answer);
                    }
                }
                None => return Err(NetError::File("the other device disconnected".into())),
            }
        }
    }
}

/// Sends files on a session whose messages another task reads.
///
/// That task passes every message to [`Outgoing::route`], which hands the
/// receiver's answers (accept, reject, done) to the waiting transfer. Cheap
/// to clone; all clones share the same waiting transfers.
#[derive(Clone, Default)]
pub struct Outgoing {
    waiting: Arc<Mutex<HashMap<u64, mpsc::UnboundedSender<Answer>>>>,
}

impl Outgoing {
    /// Hands a file answer to its transfer. Returns true if the message was
    /// a file answer (accept, reject or done), so the caller can skip it.
    pub fn route(&self, message: &Message) -> bool {
        let Some((id, answer)) = Answer::from_message(message) else {
            return false;
        };
        if let Some(tx) = self.waiting.lock().expect("outgoing lock").get(&id) {
            let _ = tx.send(answer);
        }
        true
    }

    /// Sends one file and waits until the other device confirms it.
    pub async fn send_file(
        &self,
        sender: &MessageSender,
        conn: &Connection,
        path: &Path,
        progress: impl FnMut(u64, u64),
    ) -> Result<SendOutcome, NetError> {
        let transfer_id = getrandom::u64().unwrap_or(1);
        let (tx, rx) = mpsc::unbounded_channel();
        self.waiting
            .lock()
            .expect("outgoing lock")
            .insert(transfer_id, tx);
        let mut answers = Routed(rx);
        let result = send_with(sender, conn, path, transfer_id, progress, &mut answers).await;
        self.waiting
            .lock()
            .expect("outgoing lock")
            .remove(&transfer_id);
        result
    }
}

/// Where a sender gets the receiver's answers about one transfer.
trait Answers {
    async fn next(&mut self, transfer_id: u64) -> Result<Answer, NetError>;
}

impl Answers for Session {
    async fn next(&mut self, transfer_id: u64) -> Result<Answer, NetError> {
        self.wait_for_answer(transfer_id).await
    }
}

/// Answers handed over by [`Outgoing::route`].
struct Routed(mpsc::UnboundedReceiver<Answer>);

impl Answers for Routed {
    async fn next(&mut self, _transfer_id: u64) -> Result<Answer, NetError> {
        tokio::time::timeout(ANSWER_TIMEOUT, self.0.recv())
            .await
            .map_err(|_| NetError::Timeout)?
            .ok_or_else(|| NetError::File("the other device disconnected".into()))
    }
}

/// Offers a file, sends it once accepted, and returns the receiver's verdict.
async fn send_with(
    sender: &MessageSender,
    conn: &Connection,
    path: &Path,
    transfer_id: u64,
    mut progress: impl FnMut(u64, u64),
    answers: &mut impl Answers,
) -> Result<SendOutcome, NetError> {
    let file_err = |e: io::Error| NetError::File(format!("{}: {e}", path.display()));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| NetError::File(format!("{} is not a file", path.display())))?;
    if !tokio::fs::metadata(path).await.map_err(file_err)?.is_file() {
        return Err(NetError::File(format!(
            "{} is not a file (folders come later)",
            path.display()
        )));
    }
    let (size, checksum) = size_and_checksum(path).await.map_err(file_err)?;

    sender
        .send(&Message::FileOffer {
            transfer_id,
            name,
            size,
            blake3: checksum,
        })
        .await?;
    match answers.next(transfer_id).await? {
        Answer::Accept => {}
        Answer::Reject(reason) => return Ok(SendOutcome::Rejected(reason)),
        Answer::Done(_) => {
            return Err(NetError::File(
                "the other device answered out of order".into(),
            ));
        }
    }

    let mut stream = conn
        .open_uni()
        .await
        .map_err(|e| NetError::File(e.to_string()))?;
    stream
        .write_all(&transfer_id.to_be_bytes())
        .await
        .map_err(|e| NetError::File(e.to_string()))?;
    let mut file = tokio::fs::File::open(path).await.map_err(file_err)?;
    let mut buf = vec![0u8; CHUNK];
    let mut sent = 0u64;
    progress(0, size);
    loop {
        use tokio::io::AsyncReadExt;
        let n = file.read(&mut buf).await.map_err(file_err)?;
        if n == 0 {
            break;
        }
        stream
            .write_all(&buf[..n])
            .await
            .map_err(|e| NetError::File(e.to_string()))?;
        sent += n as u64;
        progress(sent, size);
    }
    stream.finish().map_err(|e| NetError::File(e.to_string()))?;

    match answers.next(transfer_id).await? {
        Answer::Done(true) => Ok(SendOutcome::Delivered),
        Answer::Done(false) => Ok(SendOutcome::Damaged),
        Answer::Reject(reason) => Ok(SendOutcome::Rejected(reason)),
        Answer::Accept => Err(NetError::File(
            "the other device answered out of order".into(),
        )),
    }
}

/// The receiver's answer about one transfer.
#[derive(Debug)]
pub enum Answer {
    Accept,
    Reject(String),
    Done(bool),
}

impl Answer {
    /// The transfer ID and answer, if the message is a file answer.
    fn from_message(message: &Message) -> Option<(u64, Self)> {
        match message {
            Message::FileAccept { transfer_id } => Some((*transfer_id, Answer::Accept)),
            Message::FileReject {
                transfer_id,
                reason,
            } => Some((*transfer_id, Answer::Reject(reason.clone()))),
            Message::FileDone { transfer_id, ok } => Some((*transfer_id, Answer::Done(*ok))),
            _ => None,
        }
    }
}

/// Accepts an offer, receives the file into `dir` and tells the sender how it
/// went. Run it in its own task so the session keeps handling other messages.
/// Returns where the file was saved.
pub async fn accept_and_receive(
    sender: MessageSender,
    conn: Connection,
    offer: Offer,
    dir: PathBuf,
) -> Result<PathBuf, NetError> {
    accept_and_receive_with_progress(sender, conn, offer, dir, |_, _| {}).await
}

/// Like [`accept_and_receive`], calling `progress(received, total)` as bytes
/// arrive.
pub async fn accept_and_receive_with_progress(
    sender: MessageSender,
    conn: Connection,
    offer: Offer,
    dir: PathBuf,
    progress: impl FnMut(u64, u64),
) -> Result<PathBuf, NetError> {
    sender
        .send(&Message::FileAccept {
            transfer_id: offer.transfer_id,
        })
        .await?;
    let result = receive(&conn, &offer, &dir, progress).await;
    sender
        .send(&Message::FileDone {
            transfer_id: offer.transfer_id,
            ok: result.is_ok(),
        })
        .await?;
    result
}

async fn receive(
    conn: &Connection,
    offer: &Offer,
    dir: &Path,
    mut progress: impl FnMut(u64, u64),
) -> Result<PathBuf, NetError> {
    let ferr = |e: &dyn std::fmt::Display| NetError::File(e.to_string());
    let mut stream = tokio::time::timeout(STREAM_TIMEOUT, conn.accept_uni())
        .await
        .map_err(|_| NetError::Timeout)?
        .map_err(|e| ferr(&e))?;
    let mut id = [0u8; 8];
    stream.read_exact(&mut id).await.map_err(|e| ferr(&e))?;
    if u64::from_be_bytes(id) != offer.transfer_id {
        return Err(NetError::File(
            "received a different file than the one offered".into(),
        ));
    }

    tokio::fs::create_dir_all(dir).await.map_err(|e| ferr(&e))?;
    let name = safe_file_name(&offer.name);
    let part = dir.join(format!(".{name}.{:016x}.part", offer.transfer_id));
    let result = async {
        let mut file = tokio::fs::File::create(&part).await.map_err(|e| ferr(&e))?;
        let mut hasher = blake3::Hasher::new();
        let mut received = 0u64;
        let mut buf = vec![0u8; CHUNK];
        while let Some(n) = stream.read(&mut buf).await.map_err(|e| ferr(&e))? {
            received += n as u64;
            if received > offer.size {
                return Err(NetError::File(
                    "more data arrived than the file size offered".into(),
                ));
            }
            hasher.update(&buf[..n]);
            file.write_all(&buf[..n]).await.map_err(|e| ferr(&e))?;
            progress(received, offer.size);
        }
        file.sync_all().await.map_err(|e| ferr(&e))?;
        if received != offer.size {
            return Err(NetError::File(format!(
                "only {received} of {} bytes arrived",
                offer.size
            )));
        }
        if !hasher
            .finalize()
            .to_hex()
            .as_str()
            .eq_ignore_ascii_case(&offer.blake3)
        {
            return Err(NetError::File(
                "the checksum did not match; the file was damaged on the way".into(),
            ));
        }
        let target = unique_path(dir, &name);
        tokio::fs::rename(&part, &target)
            .await
            .map_err(|e| ferr(&e))?;
        Ok(target)
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_made_safe() {
        assert_eq!(safe_file_name("photo.jpg"), "photo.jpg");
        assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_file_name("C:\\Users\\x\\report.pdf"), "report.pdf");
        assert_eq!(safe_file_name(".bashrc"), "bashrc");
        assert_eq!(safe_file_name(""), "file");
        assert_eq!(safe_file_name(".."), "file");
        assert_eq!(safe_file_name("a\nb?.txt"), "ab.txt");
        assert!(safe_file_name(&"é".repeat(300)).len() <= 200);
    }

    #[test]
    fn existing_files_are_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(unique_path(dir.path(), "a.txt"), dir.path().join("a.txt"));
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        assert_eq!(
            unique_path(dir.path(), "a.txt"),
            dir.path().join("a (1).txt")
        );
        std::fs::write(dir.path().join("a (1).txt"), b"x").unwrap();
        assert_eq!(
            unique_path(dir.path(), "a.txt"),
            dir.path().join("a (2).txt")
        );
        std::fs::write(dir.path().join("notes"), b"x").unwrap();
        assert_eq!(
            unique_path(dir.path(), "notes"),
            dir.path().join("notes (1)")
        );
    }

    #[tokio::test]
    async fn checksum_matches_blake3() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        std::fs::write(&path, b"hello").unwrap();
        let (size, sum) = size_and_checksum(&path).await.unwrap();
        assert_eq!(size, 5);
        assert_eq!(sum, blake3::hash(b"hello").to_hex().to_string());
    }
}
