//! The security audit log (ADR-011, SEC-011).
//!
//! * Written only by the host. Agents have no operation that reaches it.
//! * One JSON Lines file per UTC day. Every record carries the SHA-256 hash of
//!   the record before it, so editing, reordering or removing a record in the
//!   middle breaks the chain.
//! * Every [`CHECKPOINT_EVERY`] records, and on [`AuditLog::seal`], an HMAC
//!   checkpoint over the chain head is written with a host key (Keychain on
//!   macOS), so the chain cannot simply be recomputed after an edit.
//! * Records are typed metadata ([`AuditEvent`]): there is no field that can
//!   hold page text, prompts, file contents or secrets.
//! * Files older than the retention period (90 days) are removed by
//!   [`prune`].

mod event;
mod verify;

pub use event::*;
pub use verify::{verify_dir, VerifyError, VerifyReport};

use ring::{digest, hmac};
use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

/// A signed checkpoint is written after this many event records.
pub const CHECKPOINT_EVERY: u64 = 100;
/// Bardi's decision, 1 December 2026.
pub const RETENTION_DAYS: i64 = 90;
const MS_PER_DAY: i64 = 86_400_000;
pub(crate) const GENESIS: [u8; 32] = [0; 32];
pub(crate) const HASH_SUFFIX_LEN: usize = r#","hash":""}"#.len() + 64;

#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    #[error("audit log I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("existing audit log is damaged: {0}")]
    Damaged(String),
    #[error("checkpoint key must be at least 32 bytes")]
    WeakKey,
}

#[derive(Serialize)]
struct Body<'a> {
    seq: u64,
    ts: i64,
    prev: String,
    entry: &'a Entry,
}

/// What a record holds: an event, or a signed checkpoint.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Entry {
    Event { event: AuditEvent },
    Checkpoint { head: String, mac: String },
}

struct Inner {
    dir: PathBuf,
    file: Option<(i64, File)>,
    next_seq: u64,
    prev: [u8; 32],
    since_checkpoint: u64,
}

pub struct AuditLog {
    inner: Mutex<Inner>,
    key: hmac::Key,
}

impl AuditLog {
    /// Opens (or creates) the log in `dir`, resuming the chain from the
    /// newest file. `checkpoint_key` comes from the secret store.
    pub fn open(dir: impl Into<PathBuf>, checkpoint_key: &[u8]) -> Result<Self, AuditError> {
        if checkpoint_key.len() < 32 {
            return Err(AuditError::WeakKey);
        }
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        let (next_seq, prev) = match log_files(&dir)?.last() {
            Some(last) => last_record(last)?,
            None => (0, GENESIS),
        };
        Ok(Self {
            inner: Mutex::new(Inner {
                dir,
                file: None,
                next_seq,
                prev,
                since_checkpoint: 0,
            }),
            key: hmac::Key::new(hmac::HMAC_SHA256, checkpoint_key),
        })
    }

    /// Appends one event and returns its sequence number. Callers must treat
    /// an error as "deny": an action that cannot be logged must not happen.
    pub fn append(&self, event: AuditEvent) -> Result<u64, AuditError> {
        self.append_at(event, now_ms())
    }

    pub fn append_at(&self, event: AuditEvent, ts_ms: i64) -> Result<u64, AuditError> {
        let mut inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let seq = inner.write(&Entry::Event { event }, ts_ms)?;
        inner.since_checkpoint += 1;
        if inner.since_checkpoint >= CHECKPOINT_EVERY {
            self.checkpoint(&mut inner, ts_ms)?;
        }
        Ok(seq)
    }

    /// Writes a checkpoint now, e.g. at shutdown.
    pub fn seal(&self) -> Result<(), AuditError> {
        let mut inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if inner.since_checkpoint > 0 {
            self.checkpoint(&mut inner, now_ms())?;
        }
        Ok(())
    }

    fn checkpoint(&self, inner: &mut Inner, ts_ms: i64) -> Result<(), AuditError> {
        let head = inner.prev;
        let mac = hmac::sign(&self.key, &head);
        inner.write(
            &Entry::Checkpoint {
                head: hex(&head),
                mac: hex(mac.as_ref()),
            },
            ts_ms,
        )?;
        inner.since_checkpoint = 0;
        Ok(())
    }
}

impl Inner {
    fn write(&mut self, entry: &Entry, ts_ms: i64) -> Result<u64, AuditError> {
        let day = ts_ms.div_euclid(MS_PER_DAY);
        if self.file.as_ref().map(|(d, _)| *d) != Some(day) {
            let path = self.dir.join(file_name(day));
            let file = OpenOptions::new().create(true).append(true).open(path)?;
            self.file = Some((day, file));
        }
        let seq = self.next_seq;
        let body = serde_json::to_vec(&Body {
            seq,
            ts: ts_ms,
            prev: hex(&self.prev),
            entry,
        })
        .map_err(std::io::Error::other)?;
        let hash = sha256(&body);
        let mut line = body;
        line.pop(); // closing brace
        line.extend_from_slice(format!(r#","hash":"{}"}}"#, hex(&hash)).as_bytes());
        line.push(b'\n');
        let (_, file) = self.file.as_mut().expect("opened above");
        file.write_all(&line)?;
        file.sync_data()?;
        self.next_seq += 1;
        self.prev = hash;
        Ok(seq)
    }
}

/// Removes day files older than `retention_days` before `now_ms`. Returns how
/// many were removed.
pub fn prune(dir: &Path, now_ms: i64, retention_days: i64) -> Result<usize, AuditError> {
    let cutoff = now_ms.div_euclid(MS_PER_DAY) - retention_days;
    let mut removed = 0;
    for path in log_files(dir)? {
        if let Some(day) = day_of(&path) {
            if day < cutoff {
                fs::remove_file(&path)?;
                removed += 1;
            }
        }
    }
    Ok(removed)
}

pub(crate) fn log_files(dir: &Path) -> Result<Vec<PathBuf>, AuditError> {
    let mut files: Vec<(i64, PathBuf)> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter_map(|p| day_of(&p).map(|d| (d, p)))
        .collect();
    files.sort();
    Ok(files.into_iter().map(|(_, p)| p).collect())
}

fn file_name(day: i64) -> String {
    format!("audit-{day:06}.jsonl")
}

fn day_of(path: &Path) -> Option<i64> {
    let name = path.file_name()?.to_str()?;
    name.strip_prefix("audit-")?
        .strip_suffix(".jsonl")?
        .parse()
        .ok()
}

fn last_record(path: &Path) -> Result<(u64, [u8; 32]), AuditError> {
    let mut last = None;
    for line in BufReader::new(File::open(path)?).lines() {
        let line = line?;
        if !line.is_empty() {
            last = Some(line);
        }
    }
    let Some(line) = last else {
        return Err(AuditError::Damaged(format!("{} is empty", path.display())));
    };
    let parsed =
        verify::parse_line(line.as_bytes()).map_err(|e| AuditError::Damaged(e.to_string()))?;
    Ok((parsed.seq + 1, parsed.hash))
}

pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    let d = digest::digest(&digest::SHA256, bytes);
    let mut out = [0; 32];
    out.copy_from_slice(d.as_ref());
    out
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0; 32];
    for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
        out[i] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(out)
}

pub(crate) fn unhex_any(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    s.as_bytes()
        .chunks(2)
        .map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
        .collect()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
