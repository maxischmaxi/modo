//! Integrationstest für die Server-Ersteinrichtung auf Storage-Ebene:
//! atomare Anlage von Admin + Einstellungen, Idempotenz-Guard, Rollenvergabe.

use std::sync::atomic::{AtomicU64, Ordering};

use modo_domain::{DomainError, NewServerSettings, NewUser, SettingsRepo, UserRepo};
use modo_storage_sqlite::SqliteStore;

fn temp_db_path() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir()
        .join(format!("modo-setup-test-{}-{n}.sqlite", std::process::id()))
        .to_string_lossy()
        .into_owned()
}

fn cleanup(path: &str) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(format!("{path}-wal"));
    let _ = std::fs::remove_file(format!("{path}-shm"));
}

fn new_user(email: &str, username: &str) -> NewUser {
    NewUser {
        email: email.into(),
        username: username.into(),
        display_name: None,
        password_hash: "dummy-hash".into(),
    }
}

#[tokio::test]
async fn first_run_setup_creates_admin_and_is_idempotent() {
    let path = temp_db_path();
    let store = SqliteStore::connect(&path).await.expect("connect");

    // Frischer Server: noch nicht eingerichtet.
    assert!(store.get_settings().await.unwrap().is_none());

    // Einrichtung legt Admin + Einstellungen an.
    let admin = store
        .initialize_server(
            new_user("admin@example.com", "admin"),
            NewServerSettings {
                server_name: "Team".into(),
                registration_open: false,
            },
        )
        .await
        .expect("setup");
    assert!(admin.is_admin());
    assert_eq!(admin.role, "admin");

    // Jetzt eingerichtet; Einstellungen korrekt persistiert.
    let settings = store.get_settings().await.unwrap().expect("settings");
    assert_eq!(settings.server_name, "Team");
    assert!(!settings.registration_open);

    // Admin ist per Login auffindbar und behält die Rolle.
    let found = store.find_by_login("admin").await.unwrap().expect("found");
    assert!(found.is_admin());

    // Zweite Einrichtung schlägt fehl — Server ist bereits eingerichtet. Der
    // (eindeutige) Benutzer 'bob' darf dabei nicht zurückbleiben (Rollback).
    let err = store
        .initialize_server(
            new_user("bob@example.com", "bob"),
            NewServerSettings {
                server_name: "Other".into(),
                registration_open: true,
            },
        )
        .await;
    assert!(matches!(err, Err(DomainError::Conflict(_))));
    assert!(store.find_by_login("bob").await.unwrap().is_none());

    // Normale Registrierung erzeugt einen 'member'.
    let member = store
        .create_user(new_user("m@example.com", "member"))
        .await
        .expect("member");
    assert!(!member.is_admin());
    assert_eq!(member.role, "member");

    cleanup(&path);
}
