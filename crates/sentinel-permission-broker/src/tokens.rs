//! Capability tokens (ADR-004): 256-bit random handles whose meaning lives
//! only here. Each is bound to one agent connection and one operation, has an
//! expiry and optionally a use count, and is wiped on cancel or completion.

use ring::rand::{SecureRandom, SystemRandom};
use sentinel_agent_protocol::{CapabilityToken, OpKind};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// Identifies one agent connection. Issued by the broker, never by the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConnId(pub u64);

#[derive(Debug, Clone)]
struct Entry {
    conn: ConnId,
    op: OpKind,
    expires: Instant,
    uses_left: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenError {
    Unknown,
    WrongConnection,
    WrongOperation,
    Expired,
    UsedUp,
}

pub struct TokenTable {
    rng: SystemRandom,
    entries: HashMap<CapabilityToken, Entry>,
}

impl Default for TokenTable {
    fn default() -> Self {
        Self {
            rng: SystemRandom::new(),
            entries: HashMap::new(),
        }
    }
}

impl TokenTable {
    pub fn issue(
        &mut self,
        conn: ConnId,
        op: OpKind,
        ttl: Duration,
        uses: Option<u32>,
        now: Instant,
    ) -> CapabilityToken {
        loop {
            let mut raw = [0u8; 32];
            // The OS RNG failing is unrecoverable for a security component.
            self.rng
                .fill(&mut raw)
                .expect("system random source failed");
            let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
            let token = CapabilityToken::from_hex(hex).expect("64 hex chars");
            if !self.entries.contains_key(&token) {
                self.entries.insert(
                    token.clone(),
                    Entry {
                        conn,
                        op,
                        expires: now + ttl,
                        uses_left: uses,
                    },
                );
                return token;
            }
        }
    }

    /// Checks and consumes one use of `token`.
    pub fn redeem(
        &mut self,
        token: &CapabilityToken,
        conn: ConnId,
        op: OpKind,
        now: Instant,
    ) -> Result<(), TokenError> {
        let entry = self.entries.get_mut(token).ok_or(TokenError::Unknown)?;
        if entry.conn != conn {
            return Err(TokenError::WrongConnection);
        }
        if entry.op != op {
            return Err(TokenError::WrongOperation);
        }
        if now >= entry.expires {
            self.entries.remove(token);
            return Err(TokenError::Expired);
        }
        match &mut entry.uses_left {
            Some(0) => return Err(TokenError::UsedUp),
            Some(n) => *n -= 1,
            None => {}
        }
        Ok(())
    }

    /// Revokes every token of a connection. Returns how many were removed.
    pub fn revoke(&mut self, conn: ConnId) -> u64 {
        let before = self.entries.len();
        self.entries.retain(|_, e| e.conn != conn);
        (before - self.entries.len()) as u64
    }

    pub fn live_for(&self, conn: ConnId) -> usize {
        self.entries.values().filter(|e| e.conn == conn).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_bound_scoped_expiring_and_revocable() {
        let mut t = TokenTable::default();
        let now = Instant::now();
        let a = ConnId(1);
        let b = ConnId(2);
        let tok = t.issue(
            a,
            OpKind::ModelGenerate,
            Duration::from_secs(60),
            Some(2),
            now,
        );
        assert_eq!(
            t.redeem(&tok, b, OpKind::ModelGenerate, now),
            Err(TokenError::WrongConnection)
        );
        assert_eq!(
            t.redeem(&tok, a, OpKind::BrowserReadPageText, now),
            Err(TokenError::WrongOperation)
        );
        assert_eq!(t.redeem(&tok, a, OpKind::ModelGenerate, now), Ok(()));
        assert_eq!(t.redeem(&tok, a, OpKind::ModelGenerate, now), Ok(()));
        assert_eq!(
            t.redeem(&tok, a, OpKind::ModelGenerate, now),
            Err(TokenError::UsedUp)
        );

        let tok2 = t.issue(a, OpKind::TaskComplete, Duration::from_secs(1), None, now);
        assert_eq!(
            t.redeem(&tok2, a, OpKind::TaskComplete, now + Duration::from_secs(2)),
            Err(TokenError::Expired)
        );

        let tok3 = t.issue(a, OpKind::TaskComplete, Duration::from_secs(60), None, now);
        assert_eq!(t.revoke(a), 2);
        assert_eq!(
            t.redeem(&tok3, a, OpKind::TaskComplete, now),
            Err(TokenError::Unknown)
        );
        assert_eq!(t.live_for(a), 0);
    }

    #[test]
    fn tokens_are_unique_and_random() {
        let mut t = TokenTable::default();
        let now = Instant::now();
        let x = t.issue(
            ConnId(1),
            OpKind::TaskComplete,
            Duration::from_secs(1),
            None,
            now,
        );
        let y = t.issue(
            ConnId(1),
            OpKind::TaskComplete,
            Duration::from_secs(1),
            None,
            now,
        );
        assert_ne!(x, y);
    }
}
