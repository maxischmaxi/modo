# modo

Eine quelloffene, ressourcenschonende Slack-Alternative — nativer Client (Rust + roher SDL3-Renderer, **kein** Electron/Webview), selbst-hostbarer Server als Docker-Image.

## Eigenschaften

- **Nativer Client** auf SDL3 mit eigenem Immediate-Mode-UI-Toolkit — minimaler Ressourcenverbrauch, plattformübergreifend (Linux/macOS/Windows; Mobile später).
- **Multi-Server**: Der Client verbindet sich mit beliebig vielen, selbst eingetragenen Servern (wie mehrere Slack-Workspaces). Jeder Server ist eigenständig — keine Föderation.
- **Self-Hosting**: Server als einzelnes Docker-Image, SQLite-first (keine externe DB nötig).

## Workspace-Layout

```
crates/
  protocol/          geteilte Wire-Typen (Client + Server)
  server/            axum: REST + WebSocket
  client-core/       plattformunabhängige Client-Logik (Verbindung, State, Cache)
  client-ui/         SDL3-Renderer + Immediate-Mode-Toolkit + Text
  client-platform/   Plattform-Abstraktionen (Keyring, Pfade, Clipboard)
apps/
  desktop/           Desktop-Client-Binary
```

## Entwicklung

```sh
# Voraussetzungen: Rust 1.94+, SDL3 (libsdl3-dev / sdl3), pkg-config
cargo build
cargo run -p modo-server          # Server auf http://127.0.0.1:8080
cargo run -p modo-desktop         # Desktop-Client
```

## Lizenz

AGPL-3.0-or-later
