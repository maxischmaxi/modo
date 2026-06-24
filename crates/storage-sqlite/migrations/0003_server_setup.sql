-- M5: Server-Ersteinrichtung — Nutzerrollen + einmalige Server-Einstellungen.

-- Rolle pro Nutzer: 'member' (Default) | 'admin' (erster, per Setup angelegter Account).
ALTER TABLE users ADD COLUMN role TEXT NOT NULL DEFAULT 'member';

-- Einzeilige Einstellungstabelle: die Existenz der Zeile markiert die
-- abgeschlossene Einrichtung. Der CHECK auf id = 1 erzwingt genau eine Zeile und
-- macht ein zweites Setup race-frei unmöglich (PK-Verletzung -> Conflict).
CREATE TABLE server_settings (
    id                 INTEGER PRIMARY KEY CHECK (id = 1),
    server_name        TEXT NOT NULL,
    registration_open  INTEGER NOT NULL DEFAULT 1,
    setup_completed_at INTEGER NOT NULL
);
