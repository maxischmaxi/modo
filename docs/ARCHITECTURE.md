# Architektur

modo ist ein Cargo-Workspace (Monorepo) mit Server und Client. Eine geteilte
`protocol`-Crate definiert die Wire-Typen für beide Seiten — Änderungen brechen
zur Compile-Zeit auf Server und Client auf.

## Crates

| Crate | Rolle |
|-------|-------|
| `crates/protocol` | **Geteilt.** serde-Wire-Typen: `ClientMessage`/`ServerMessage`, DTOs, ID-Newtypes, `ErrorCode`, `PROTOCOL_VERSION`. Keine IO-/Framework-Abhängigkeiten. |
| `crates/server` | axum-basierter Server (REST + WebSocket). Health, Config, Tracing. Auth/DB/Realtime ab M1. |
| `crates/client-core` | **Plattformunabhängige** Client-Logik: Verbindungsverwaltung (mehrere Server), Store/State, lokaler Cache, Protokoll-Anbindung. Kennt **kein** SDL/UI, exponiert **keine** tokio-Typen. |
| `crates/client-ui` | SDL3-Renderer + Immediate-Mode-Toolkit + (ab M1) cosmic-text. Zustandsarm. |
| `crates/client-platform` | Plattform-Abstraktionen (Keyring, Pfade, Clipboard) hinter Traits. |
| `apps/desktop` | Desktop-Client-Binary (Linux/macOS/Windows). |

Geplant: `crates/domain`, `crates/storage-sqlite`, `crates/storage-files`,
`crates/broker` (Server-seitige Schichten, ab M1/M2) sowie `apps/android` /
`apps/ios` (M8).

## Leitprinzipien

- **Mobile-Port durch Schichtung:** Die UI (`client-ui`) spricht `client-core`
  nur über eine schmale Fassade an — `dispatch(Command)`, `poll_events()`,
  `snapshot()`. Mobile nutzt später denselben Core unverändert; nur die UI wird
  ausgetauscht. Deshalb dürfen aus `client-core` keine tokio-/SDL-Typen
  nach außen lecken.
- **DB-/Broker-Austauschpunkte (Server):** Geschäftslogik kennt nur
  Repository-Traits (`domain`) und einen `Broker`-Trait. SQLite/InProcess sind
  die ersten Implementierungen; PostgreSQL bzw. Redis/NATS kommen später als
  alternative Impls — ohne Rewrite der Call-Sites.
- **Ein Container, SQLite-first:** Der Server läuft als einzelnes statisches
  musl-Binary (distroless-Image) mit SQLite (WAL) und lokalem Datei-Storage.

## Protokoll

- **REST** (`/api/v1/…`) für Auth, History-Pagination, Uploads, Metadaten.
- **WebSocket** (`/api/v1/ws`) für Echtzeit-Events.
- Wire-Format: JSON, adjacently tagged (`{"type": "...", "data": {...}}`).
- Versionierung über Pfad-Präfix + `protocol_version` im `Hello`. Unbekannte
  WS-Typen werden mit `Error` quittiert, nicht mit Verbindungsabbruch.

Siehe den Implementierungsplan unter
`~/.claude/plans/ich-m-chte-eine-slack-warm-boole.md` für die vollständige
Roadmap (M0–M8) und das DB-Schema.
