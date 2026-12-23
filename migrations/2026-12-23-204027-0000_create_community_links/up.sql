-- Community links: chats, channels, groups and bots of a corridor (design section 13).
-- Replaces the unused `chats` table from 2025 (no API, status or author). It is
-- dropped only while empty, so a database that did collect rows is not lost.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM chats) THEN
        RAISE EXCEPTION 'chats is not empty: move its rows before running this migration';
    END IF;
END $$;
DROP TABLE chats;

-- Reference list of topics; the client shows the titles the API sends.
CREATE TABLE link_topics (
    slug TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    sort_order INTEGER NOT NULL
);

INSERT INTO link_topics (slug, title, sort_order) VALUES
    ('newcomers', 'Newcomers', 10),
    ('paperwork', 'Paperwork & visas', 20),
    ('housing', 'Housing', 30),
    ('jobs', 'Jobs', 40),
    ('banking', 'Banking & taxes', 50),
    ('medicine', 'Medicine', 60),
    ('kids', 'Kids & school', 70),
    ('buy-sell', 'Buy & sell', 80),
    ('food', 'Food', 90),
    ('events', 'Events & hobbies', 100);

CREATE TABLE community_links (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    from_country_id UUID NOT NULL REFERENCES countries(id),
    to_country_id UUID NOT NULL REFERENCES countries(id),
    platform TEXT NOT NULL,
    kind TEXT NOT NULL,
    -- Canonical https URL, and the key that identifies the same community.
    url TEXT NOT NULL,
    url_key TEXT NOT NULL,
    -- "@name" or a phone number; NULL for invite links.
    handle TEXT,
    name TEXT NOT NULL,
    description TEXT,
    topic TEXT NOT NULL REFERENCES link_topics(slug),
    -- NULL: the whole destination country.
    city TEXT,
    languages TEXT[] NOT NULL DEFAULT '{}',
    members_count BIGINT,
    metadata_refreshed_at TIMESTAMP,
    verified BOOLEAN NOT NULL DEFAULT FALSE,
    submitter_is_owner BOOLEAN NOT NULL DEFAULT FALSE,
    status TEXT NOT NULL DEFAULT 'pending',
    moderation_note TEXT,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    published_at TIMESTAMP,
    created_at TIMESTAMP NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP NOT NULL DEFAULT NOW(),
    CONSTRAINT community_links_platform_check CHECK (platform IN ('telegram', 'whatsapp', 'facebook', 'viber')),
    CONSTRAINT community_links_kind_check CHECK (kind IN ('channel', 'chat', 'group', 'bot')),
    CONSTRAINT community_links_status_check CHECK (status IN ('pending', 'live', 'rejected')),
    CONSTRAINT community_links_distinct_countries CHECK (from_country_id <> to_country_id)
);

-- One community is listed once per corridor.
CREATE UNIQUE INDEX community_links_url_corridor_key
    ON community_links (url_key, from_country_id, to_country_id);
CREATE INDEX idx_community_links_corridor
    ON community_links (from_country_id, to_country_id, status);
CREATE INDEX idx_community_links_created_by ON community_links (created_by);
CREATE INDEX idx_community_links_status ON community_links (status);
