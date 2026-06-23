-- M2: Channels + Nachrichten (Echtzeit-Rückgrat).

CREATE TABLE channels (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    topic       TEXT,
    is_private  INTEGER NOT NULL DEFAULT 0,
    kind        TEXT NOT NULL DEFAULT 'channel',  -- 'channel' | 'dm'
    created_by  TEXT REFERENCES users (id),
    created_at  INTEGER NOT NULL,
    archived_at INTEGER,
    -- monoton steigende Sequenz pro Channel (für die seq der Nachrichten)
    last_seq    INTEGER NOT NULL DEFAULT 0
);

-- Öffentliche Channel-Namen sind eindeutig (DMs haben keinen Namen-Zwang).
CREATE UNIQUE INDEX idx_channels_name ON channels (name COLLATE NOCASE) WHERE kind = 'channel';

CREATE TABLE channel_members (
    channel_id           TEXT NOT NULL REFERENCES channels (id) ON DELETE CASCADE,
    user_id              TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    role                 TEXT NOT NULL DEFAULT 'member',
    joined_at            INTEGER NOT NULL,
    last_read_message_id TEXT,
    PRIMARY KEY (channel_id, user_id)
);
CREATE INDEX idx_channel_members_user ON channel_members (user_id);

CREATE TABLE messages (
    id               TEXT PRIMARY KEY,
    channel_id       TEXT NOT NULL REFERENCES channels (id) ON DELETE CASCADE,
    author_id        TEXT NOT NULL REFERENCES users (id),
    seq              INTEGER NOT NULL,           -- monoton pro Channel
    body             TEXT NOT NULL,
    thread_parent_id TEXT REFERENCES messages (id),
    client_msg_id    TEXT,                       -- Idempotenz
    created_at       INTEGER NOT NULL,
    edited_at        INTEGER,
    deleted_at       INTEGER,
    reply_count      INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX idx_messages_channel_seq ON messages (channel_id, seq);
CREATE INDEX idx_messages_thread ON messages (thread_parent_id, seq);
-- Idempotenz: gleiche client_msg_id desselben Autors nur einmal.
CREATE UNIQUE INDEX idx_messages_idem ON messages (author_id, client_msg_id)
    WHERE client_msg_id IS NOT NULL;
