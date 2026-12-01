use super::*;
use std::io::Read;

const KEY: [u8; 32] = [7; 32];
const DAY: i64 = MS_PER_DAY;

fn decision(seq: u64) -> AuditEvent {
    AuditEvent::BrokerDecision {
        agent: "agent-1".into(),
        seq,
        op: "browser_read_page_text".into(),
        decision: Decision::Allow,
        code: None,
        bytes_in: 10,
        bytes_out: 20,
    }
}

fn read_all(dir: &Path) -> String {
    let mut out = String::new();
    for f in log_files(dir).unwrap() {
        File::open(f).unwrap().read_to_string(&mut out).unwrap();
    }
    out
}

#[test]
fn chain_verifies_and_checkpoints_are_signed() {
    let dir = tempfile::tempdir().unwrap();
    let log = AuditLog::open(dir.path(), &KEY).unwrap();
    for i in 0..250 {
        log.append_at(decision(i), 1_000 + i as i64).unwrap();
    }
    log.seal().unwrap();
    let report = verify_dir(dir.path(), &KEY).unwrap();
    assert_eq!(report.checkpoints, 3); // after 100, 200, and the seal
    assert_eq!(report.records, 253);
    assert_eq!(report.unsealed, 0);
    assert!(!report.starts_after_prune);
}

#[test]
fn chain_continues_across_reopen_and_days() {
    let dir = tempfile::tempdir().unwrap();
    {
        let log = AuditLog::open(dir.path(), &KEY).unwrap();
        log.append_at(decision(0), 1).unwrap();
        log.append_at(decision(1), DAY + 1).unwrap();
    }
    let log = AuditLog::open(dir.path(), &KEY).unwrap();
    assert_eq!(log.append_at(decision(2), 2 * DAY + 1).unwrap(), 2);
    assert_eq!(log_files(dir.path()).unwrap().len(), 3);
    let report = verify_dir(dir.path(), &KEY).unwrap();
    assert_eq!(report.records, 3);
    assert_eq!(report.unsealed, 3);
}

#[test]
fn edited_record_is_detected() {
    let dir = tempfile::tempdir().unwrap();
    let log = AuditLog::open(dir.path(), &KEY).unwrap();
    for i in 0..5 {
        log.append_at(decision(i), 10).unwrap();
    }
    let path = &log_files(dir.path()).unwrap()[0];
    let text = fs::read_to_string(path).unwrap();
    fs::write(path, text.replacen("\"allow\"", "\"deny\"", 1)).unwrap();
    assert!(matches!(
        verify_dir(dir.path(), &KEY),
        Err(VerifyError::HashMismatch { line: 1, .. })
    ));
}

#[test]
fn deleted_record_breaks_chain() {
    let dir = tempfile::tempdir().unwrap();
    let log = AuditLog::open(dir.path(), &KEY).unwrap();
    for i in 0..5 {
        log.append_at(decision(i), 10).unwrap();
    }
    let path = &log_files(dir.path()).unwrap()[0];
    let text = fs::read_to_string(path).unwrap();
    let kept: Vec<&str> = text
        .lines()
        .enumerate()
        .filter(|(i, _)| *i != 2)
        .map(|(_, l)| l)
        .collect();
    fs::write(path, kept.join("\n") + "\n").unwrap();
    assert!(matches!(
        verify_dir(dir.path(), &KEY),
        Err(VerifyError::ChainBroken { line: 3, .. })
    ));
}

#[test]
fn recomputed_chain_fails_checkpoint_without_key() {
    // An attacker who rewrites a record and recomputes every hash still
    // cannot forge the checkpoint without the host key.
    let dir = tempfile::tempdir().unwrap();
    let log = AuditLog::open(dir.path(), &KEY).unwrap();
    log.append_at(decision(0), 10).unwrap();
    log.seal().unwrap();
    assert!(verify_dir(dir.path(), &[9; 32]).is_err());
    assert!(verify_dir(dir.path(), &KEY).is_ok());
}

#[test]
fn prune_keeps_ninety_days() {
    let dir = tempfile::tempdir().unwrap();
    let log = AuditLog::open(dir.path(), &KEY).unwrap();
    for day in [0, 50, 100, 150] {
        log.append_at(decision(day as u64), day * DAY + 5).unwrap();
    }
    let removed = prune(dir.path(), 150 * DAY, RETENTION_DAYS).unwrap();
    assert_eq!(removed, 2); // days 0 and 50
    let report = verify_dir(dir.path(), &KEY).unwrap();
    assert!(report.starts_after_prune);
    assert_eq!(report.records, 2);
}

#[test]
fn weak_key_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        AuditLog::open(dir.path(), &[1; 16]),
        Err(AuditError::WeakKey)
    ));
}

#[test]
fn records_hold_metadata_only() {
    let dir = tempfile::tempdir().unwrap();
    let log = AuditLog::open(dir.path(), &KEY).unwrap();
    log.append_at(
        AuditEvent::ModelCall {
            agent: "a".into(),
            provider: "ollama".into(),
            host: "127.0.0.1".into(),
            model: "llama3".into(),
            data_class: "public".into(),
            route: "local".into(),
            decision: Decision::Allow,
            code: None,
            redactions: 1,
        },
        5,
    )
    .unwrap();
    let text = read_all(dir.path());
    assert!(text.contains("\"event\":\"model_call\""));
    assert!(!text.contains("prompt"));
}
