-- Revert reserved turn-session rows to active/expired only.

DROP INDEX IF EXISTS idx_agent_turn_sessions_backend_conversation_active;

ALTER TABLE agent_turn_sessions
    DROP CONSTRAINT IF EXISTS agent_turn_sessions_status_check;

UPDATE agent_turn_sessions
SET status = 'expired',
    ended_at = COALESCE(ended_at, NOW())
WHERE status = 'reserved';

ALTER TABLE agent_turn_sessions
    ADD CONSTRAINT agent_turn_sessions_status_check CHECK (
        status IN ('active', 'expired')
    );

-- Expire reserved rows before restoring the 13 March predicate.
CREATE UNIQUE INDEX idx_agent_turn_sessions_tenant_backend_conversation_active
    ON agent_turn_sessions (tenant_id, backend_id, conversation_id)
    WHERE status IN ('active', 'reserved');
