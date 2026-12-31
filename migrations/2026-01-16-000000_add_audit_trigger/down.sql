-- Remove audit trigger and function
DROP TRIGGER IF EXISTS messages_audit_trigger ON messages;
DROP TRIGGER IF EXISTS conversations_audit_trigger ON conversations;
DROP TRIGGER IF EXISTS domain_events_audit_trigger ON domain_events;
DROP FUNCTION IF EXISTS capture_audit_context();
