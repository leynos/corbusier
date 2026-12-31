-- Revert tenant-aware integrity enforcement for conversations and messages.

ALTER TABLE messages
    DROP CONSTRAINT messages_conversation_tenant_fkey;

ALTER TABLE messages
    DROP CONSTRAINT messages_id_tenant_unique;

ALTER TABLE conversations
    DROP CONSTRAINT conversations_id_tenant_unique;

-- Restore the March composite reference after removing the April uniqueness
-- constraints so the foreign key binds to the original tenant index.
ALTER TABLE messages
    ADD CONSTRAINT messages_conversation_fk
    FOREIGN KEY (conversation_id, tenant_id)
    REFERENCES conversations (id, tenant_id)
    ON DELETE CASCADE;
