-- M1: Auth-Fundament (users, sessions). Channels/Messages folgen in M2.

CREATE TABLE users (
    id            TEXT PRIMARY KEY,
    email         TEXT NOT NULL,
    username      TEXT NOT NULL,
    display_name  TEXT,
    password_hash TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);

-- Case-insensitive eindeutig (Login per Email/Benutzername unabhängig von Groß-/Kleinschreibung).
CREATE UNIQUE INDEX idx_users_email ON users (email COLLATE NOCASE);
CREATE UNIQUE INDEX idx_users_username ON users (username COLLATE NOCASE);

CREATE TABLE sessions (
    id                 TEXT PRIMARY KEY,
    user_id            TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    access_token_hash  TEXT NOT NULL,
    refresh_token_hash TEXT NOT NULL,
    created_at         INTEGER NOT NULL,
    last_used_at       INTEGER NOT NULL,
    access_expires_at  INTEGER NOT NULL,
    refresh_expires_at INTEGER NOT NULL,
    revoked_at         INTEGER
);

CREATE UNIQUE INDEX idx_sessions_access ON sessions (access_token_hash);
CREATE UNIQUE INDEX idx_sessions_refresh ON sessions (refresh_token_hash);
CREATE INDEX idx_sessions_user ON sessions (user_id);
