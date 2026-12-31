-- March 21 already owns both tenant columns (without defaults) and the
-- unique conversation index used by the tenant-scoped foreign keys.
DROP INDEX idx_messages_conversation_tenant;
