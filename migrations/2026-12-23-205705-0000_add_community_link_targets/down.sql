DELETE FROM moderation_events WHERE target_kind = 'link';
ALTER TABLE moderation_events DROP CONSTRAINT moderation_events_target_kind_check;
ALTER TABLE moderation_events ADD CONSTRAINT moderation_events_target_kind_check
    CHECK (target_kind IN ('org', 'person'));

DELETE FROM reports WHERE target_kind = 'link';
ALTER TABLE reports DROP CONSTRAINT reports_target_kind_check;
ALTER TABLE reports ADD CONSTRAINT reports_target_kind_check
    CHECK (target_kind IN ('org', 'person', 'conversation'));

DELETE FROM saved_items WHERE kind = 'link';
ALTER TABLE saved_items DROP CONSTRAINT saved_items_kind_check;
ALTER TABLE saved_items ADD CONSTRAINT saved_items_kind_check
    CHECK (kind IN ('org', 'person', 'country', 'corridor'));
