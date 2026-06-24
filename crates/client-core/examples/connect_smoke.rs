//! Headless-Smoke-Test für `client-core` gegen einen laufenden modo-Server.
//!
//! Verbindet, lädt Channels, öffnet einen Channel, sendet eine Nachricht und
//! wartet auf das zugehörige `MessageCreated`-Event.
//!
//! Erwartet die Umgebungsvariablen `MODO_URL`, `MODO_LOGIN`, `MODO_PW`,
//! `MODO_CHANNEL` (Channel-ID). Beendet mit Exit-Code 1 bei Fehlschlag.

use std::str::FromStr;
use std::time::{Duration, Instant};

use modo_client_core::{ClientCore, Command, CoreEvent};
use modo_protocol::ChannelId;

fn main() {
    let url = std::env::var("MODO_URL").unwrap_or_else(|_| "http://127.0.0.1:8092".to_string());
    let login = std::env::var("MODO_LOGIN").unwrap_or_else(|_| "tester".to_string());
    let password = std::env::var("MODO_PW").unwrap_or_else(|_| "supersecret1".to_string());
    let channel_id = ChannelId::from_str(&std::env::var("MODO_CHANNEL").expect("MODO_CHANNEL"))
        .expect("gültige Channel-ID");

    let core = ClientCore::new();
    core.dispatch(Command::Connect {
        base_url: url,
        login,
        password,
    });

    let (mut connected, mut channels, mut history, mut created) = (false, false, false, false);
    let mut sent = false;
    let deadline = Instant::now() + Duration::from_secs(10);

    while Instant::now() < deadline {
        for ev in core.poll_events() {
            match ev {
                CoreEvent::Connecting => println!("… verbinde"),
                CoreEvent::Connected { user } => {
                    println!("verbunden als @{}", user.username);
                    connected = true;
                    core.dispatch(Command::LoadChannels);
                }
                CoreEvent::ConnectFailed { error } => {
                    eprintln!("Connect fehlgeschlagen: {error}");
                    std::process::exit(1);
                }
                CoreEvent::Channels(list) => {
                    println!("Channels geladen: {}", list.len());
                    channels = true;
                    core.dispatch(Command::OpenChannel(channel_id));
                }
                CoreEvent::ChannelMessages { messages, .. } => {
                    println!("History geladen: {} Nachricht(en)", messages.len());
                    history = true;
                    if !sent {
                        core.dispatch(Command::SendMessage {
                            channel_id,
                            body: "Hallo vom Core 🦀".to_string(),
                            client_msg_id: uuid::Uuid::now_v7(),
                        });
                        sent = true;
                    }
                }
                CoreEvent::MessageCreated(m) => {
                    println!("MessageCreated: {:?} (author={:?})", m.body, m.author_name);
                    if m.body == "Hallo vom Core 🦀" && m.author_name.as_deref() == Some("tester")
                    {
                        created = true;
                    }
                }
                CoreEvent::Error(e) => eprintln!("Fehler-Event: {e}"),
                other => println!("event: {other:?}"),
            }
        }
        if created {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    println!("---");
    println!("connected={connected} channels={channels} history={history} created={created}");
    if connected && channels && history && created {
        println!("CORE-SMOKE BESTANDEN");
    } else {
        eprintln!("CORE-SMOKE FEHLGESCHLAGEN");
        std::process::exit(1);
    }
}
