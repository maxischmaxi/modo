//! Integrationstest für die Channel-Mitgliedschaft auf Storage-Ebene:
//! mitgliedschaftsbasiertes Listing, Member-Join (inkl. Spalten-Disambiguierung),
//! öffentliche Sichtbarkeit (privat ≠ browsebar) und Entfernen.

use std::sync::atomic::{AtomicU64, Ordering};

use modo_domain::{ChannelRepo, NewChannel, NewUser, UserRepo};
use modo_storage_sqlite::{now_millis, SqliteStore};

fn temp_db_path() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir()
        .join(format!("modo-chan-test-{}-{n}.sqlite", std::process::id()))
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
async fn channel_membership_lifecycle() {
    let path = temp_db_path();
    let store = SqliteStore::connect(&path).await.expect("connect");

    let owner = store
        .create_user(new_user("owner@example.com", "owner"))
        .await
        .expect("owner");
    let alice = store
        .create_user(new_user("alice@example.com", "alice"))
        .await
        .expect("alice");

    // Öffentlicher Channel; Ersteller wird Owner.
    let general = store
        .create_channel(NewChannel {
            name: "general".into(),
            topic: Some("Allgemein".into()),
            is_private: false,
            kind: "channel".into(),
            created_by: owner.id,
        })
        .await
        .expect("create general");
    store
        .add_member(general.id, owner.id, "owner", now_millis())
        .await
        .expect("add owner");

    // Sidebar: Owner sieht #general, Alice (noch) nicht.
    assert_eq!(
        store
            .list_channels_for_user(owner.id)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(store
        .list_channels_for_user(alice.id)
        .await
        .unwrap()
        .is_empty());
    assert!(!store.is_member(general.id, alice.id).await.unwrap());

    // Alice einladen → erscheint in ihrer Sidebar.
    store
        .add_member(general.id, alice.id, "member", now_millis())
        .await
        .expect("add alice");
    assert!(store.is_member(general.id, alice.id).await.unwrap());
    assert_eq!(
        store
            .list_channels_for_user(alice.id)
            .await
            .unwrap()
            .len(),
        1
    );

    // Member-Join liefert beide, nach Benutzername sortiert, mit Channel-Rolle.
    let members = store.list_members(general.id).await.unwrap();
    assert_eq!(members.len(), 2);
    assert_eq!(members[0].user.username, "alice");
    assert_eq!(members[0].role, "member");
    assert_eq!(members[1].user.username, "owner");
    assert_eq!(members[1].role, "owner");
    // Die Workspace-Rolle (users.role) bleibt unverletzt vom Channel-Join.
    assert_eq!(members[0].user.role, "member");

    // add_member ist idempotent (kein Duplikat).
    store
        .add_member(general.id, alice.id, "member", now_millis())
        .await
        .unwrap();
    assert_eq!(store.list_members(general.id).await.unwrap().len(), 2);

    // Privater Channel ist nicht im Beitreten-Browser.
    store
        .create_channel(NewChannel {
            name: "secret".into(),
            topic: None,
            is_private: true,
            kind: "channel".into(),
            created_by: owner.id,
        })
        .await
        .expect("create secret");
    let public = store.list_public_channels().await.unwrap();
    assert_eq!(public.len(), 1);
    assert_eq!(public[0].name, "general");

    // Alice entfernen → weg aus Sidebar und Mitgliederliste.
    store.remove_member(general.id, alice.id).await.unwrap();
    assert!(!store.is_member(general.id, alice.id).await.unwrap());
    assert!(store
        .list_channels_for_user(alice.id)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(store.list_members(general.id).await.unwrap().len(), 1);

    // Workspace-Nutzerliste enthält alle Accounts (für den Picker).
    assert_eq!(store.list_users().await.unwrap().len(), 2);

    cleanup(&path);
}
