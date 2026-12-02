//! Offline verification of a log directory.

use crate::{hex, log_files, sha256, unhex32, Entry, HASH_SUFFIX_LEN};
use ring::hmac;
use serde::Deserialize;
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub records: u64,
    pub checkpoints: u64,
    /// Event records written after the last checkpoint. Non-zero after a crash
    /// or if the tail was cut; zero after a clean [`crate::AuditLog::seal`].
    pub unsealed: u64,
    /// True when the oldest kept record follows records already pruned.
    pub starts_after_prune: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum VerifyError {
    #[error("record {line} in {file} is malformed")]
    Malformed { file: String, line: usize },
    #[error("record {line} in {file} does not match its hash")]
    HashMismatch { file: String, line: usize },
    #[error("record {line} in {file} breaks the chain")]
    ChainBroken { file: String, line: usize },
    #[error("checkpoint at record {line} in {file} has a bad signature")]
    BadCheckpoint { file: String, line: usize },
    #[error("could not read the log: {0}")]
    Io(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    seq: u64,
    #[allow(dead_code)]
    ts: i64,
    prev: String,
    entry: Entry,
    hash: String,
}

pub(crate) struct Parsed {
    pub seq: u64,
    pub prev: [u8; 32],
    pub hash: [u8; 32],
    pub entry: Entry,
    pub hash_ok: bool,
}

#[derive(Debug, thiserror::Error)]
#[error("malformed audit record")]
pub(crate) struct ParseError;

pub(crate) fn parse_line(line: &[u8]) -> Result<Parsed, ParseError> {
    let record: Record = serde_json::from_slice(line).map_err(|_| ParseError)?;
    let prev = unhex32(&record.prev).ok_or(ParseError)?;
    let hash = unhex32(&record.hash).ok_or(ParseError)?;
    if line.len() < HASH_SUFFIX_LEN {
        return Err(ParseError);
    }
    let mut body = line[..line.len() - HASH_SUFFIX_LEN].to_vec();
    body.push(b'}');
    Ok(Parsed {
        seq: record.seq,
        prev,
        hash,
        entry: record.entry,
        hash_ok: sha256(&body) == hash,
    })
}

/// Checks every record's hash, the chain between them (across day files) and
/// every checkpoint signature.
pub fn verify_dir(dir: &Path, checkpoint_key: &[u8]) -> Result<VerifyReport, VerifyError> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, checkpoint_key);
    let mut report = VerifyReport {
        records: 0,
        checkpoints: 0,
        unsealed: 0,
        starts_after_prune: false,
    };
    let mut expected: Option<(u64, [u8; 32])> = None;
    let files = log_files(dir).map_err(|e| VerifyError::Io(e.to_string()))?;
    for path in files {
        let file_label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let file = File::open(&path).map_err(|e| VerifyError::Io(e.to_string()))?;
        for (i, line) in BufReader::new(file).lines().enumerate() {
            let line_no = i + 1;
            let line = line.map_err(|e| VerifyError::Io(e.to_string()))?;
            if line.is_empty() {
                continue;
            }
            let err_file = || file_label.clone();
            let parsed = parse_line(line.as_bytes()).map_err(|_| VerifyError::Malformed {
                file: err_file(),
                line: line_no,
            })?;
            if !parsed.hash_ok {
                return Err(VerifyError::HashMismatch {
                    file: err_file(),
                    line: line_no,
                });
            }
            match expected {
                Some((seq, prev)) if parsed.seq != seq || parsed.prev != prev => {
                    return Err(VerifyError::ChainBroken {
                        file: err_file(),
                        line: line_no,
                    });
                }
                None if parsed.seq != 0 || parsed.prev != crate::GENESIS => {
                    report.starts_after_prune = true;
                }
                _ => {}
            }
            match &parsed.entry {
                Entry::Event { .. } => report.unsealed += 1,
                Entry::Checkpoint { head, mac } => {
                    let good = *head == hex(&parsed.prev)
                        && crate::unhex_any(mac)
                            .is_some_and(|m| hmac::verify(&key, &parsed.prev, &m).is_ok());
                    if !good {
                        return Err(VerifyError::BadCheckpoint {
                            file: err_file(),
                            line: line_no,
                        });
                    }
                    report.checkpoints += 1;
                    report.unsealed = 0;
                }
            }
            report.records += 1;
            expected = Some((parsed.seq + 1, parsed.hash));
        }
    }
    Ok(report)
}
