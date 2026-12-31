//! Per-session execution locks for in-process turn serialization.
//!
//! Per-session serialization is required because concurrent turns for the same
//! session race over shared session and conversation state, including message
//! ordering, domain-event sequence numbers, and task-status transitions. The
//! guard must span the full async turn-execution sequence from
//! `resolve_session` through `route_tool_calls` and persistence; releasing the
//! lock mid-turn and reacquiring it would let a second turn observe partial
//! state and violate the single-writer-per-session invariant.
//!
//! The lock table stores `Arc<Mutex<()>>` values as `Weak` references so entries
//! do not keep mutexes alive. New conversations periodically reclaim stale
//! keys. Callers acquire the guard through
//! `SessionExecutionLocks::lock()` and must hold the returned
//! `OwnedMutexGuard` for the duration of the turn; dropping it early silently
//! violates the invariant.

use crate::context::TenantId;
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use tokio::sync::{Mutex, OwnedMutexGuard};
use uuid::Uuid;

type SessionKey = (TenantId, Uuid);
type SessionLock = Arc<Mutex<()>>;
type SessionLockRef = Weak<Mutex<()>>;

/// Leave room for short bursts without scanning on each new conversation.
const MIN_SWEEP_SIZE: usize = 64;

#[derive(Debug)]
struct LockTable {
    entries: HashMap<SessionKey, SessionLockRef>,
    sweep_at: usize,
}

#[derive(Debug)]
pub(super) struct SessionExecutionLocks {
    locks: std::sync::Mutex<LockTable>,
}

impl SessionExecutionLocks {
    pub(super) fn new() -> Self {
        Self {
            locks: std::sync::Mutex::new(LockTable {
                entries: HashMap::new(),
                sweep_at: MIN_SWEEP_SIZE,
            }),
        }
    }

    fn lock_for(&self, tenant_id: TenantId, conversation_id: Uuid) -> SessionLock {
        let key = (tenant_id, conversation_id);
        let mut locks = match self.locks.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(live) = locks.entries.get(&key).and_then(Weak::upgrade) {
            return live;
        }
        if locks.entries.len() >= locks.sweep_at {
            // A waiter owns a strong reference too. Once the count reaches
            // zero the old mutex cannot be revived by another upgrade.
            locks.entries.retain(|_, entry| entry.strong_count() > 0);
            locks.sweep_at = MIN_SWEEP_SIZE.max(locks.entries.len().saturating_mul(2));
        }

        let created = Arc::new(Mutex::new(()));
        locks.entries.insert(key, Arc::downgrade(&created));
        created
    }

    pub(super) async fn lock(
        &self,
        tenant_id: TenantId,
        conversation_id: Uuid,
    ) -> OwnedMutexGuard<()> {
        self.lock_for(tenant_id, conversation_id).lock_owned().await
    }
}

#[cfg(test)]
mod tests {
    //! Exercise reclamation without waiting for an asynchronous turn.

    use super::{Arc, SessionExecutionLocks, TenantId, Uuid};
    use rstest::rstest;

    #[rstest]
    fn one_off_conversations_do_not_displace_live_locks() {
        let locks = SessionExecutionLocks::new();
        let tenant = TenantId::new();
        let conversation = Uuid::new_v4();
        let live = locks.lock_for(tenant, conversation);
        for id in 1..=1024 {
            drop(locks.lock_for(tenant, Uuid::from_u128(id)));
        }
        let same = locks.lock_for(tenant, conversation);
        assert!(
            Arc::ptr_eq(&live, &same),
            "a live lock must survive every sweep"
        );
        let retained = locks
            .locks
            .lock()
            .expect("lock table should be healthy")
            .entries
            .len();
        assert!(
            retained <= 64,
            "retained {retained} keys after one-off traffic"
        );
    }
}
