//! Headless-Test für den Auto-Reconnect von `client-core`.
//!
//! Verbindet, sendet eine Nachricht, und läuft danach weiter. Der umgebende
//! Runner stoppt den Server zwischendurch und startet ihn neu; der Core soll
//! automatisch neu verbinden (zweites `Connected`) und danach wieder senden
//! können.
//!
//! Env: `MODO_URL`, `MODO_LOGIN`, `MODO_PW`, `MODO_CHANNEL`.

use std::str::FromStr;
use std::time::{Duration, Instant};

use modo_client_core::{ClientCore, Command, CoreEvent};
use modo_protocol::ChannelId;

fn main() {
    let url = std::env::var("MODO_URL").unwrap_or_else(|_| "http://127.0.0.1:8094".to_string());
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

    let mut connects = 0u32;
    let mut created_after_reconnect = 0u32;
    let deadline = Instant::now() + Duration::from_secs(25);

    while Instant::now() < deadline {
        for ev in core.poll_events() {
            match ev {
                CoreEvent::Connected { user } => {
                    connects += 1;
                    println!("CONNECTED #{connects} als @{}", user.username);
                    core.dispatch(Command::OpenChannel(channel_id));
                    core.dispatch(Command::SendMessage {
                        channel_id,
                        body: format!("ping #{connects}"),
                        client_msg_id: uuid::Uuid::now_v7(),
                    });
                }
                CoreEvent::Disconnected => println!("DISCONNECTED"),
                CoreEvent::MessageCreated(m) => {
                    println!("MSG {:?} von {:?}", m.body, m.author_name);
                    if connects >= 2 && m.body.starts_with("ping") {
                        created_after_reconnect += 1;
                    }
                }
                CoreEvent::ConnectFailed { error } => println!("CONNECT-FAIL: {error}"),
                CoreEvent::Error(e) => println!("ERR: {e}"),
                other => println!("ev: {other:?}"),
            }
        }
        if connects >= 2 && created_after_reconnect >= 1 {
            println!("Reconnect + Senden nach Reconnect bestätigt");
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    println!("---");
    println!("connects={connects} created_after_reconnect={created_after_reconnect}");
    if connects >= 2 && created_after_reconnect >= 1 {
        println!("RECONNECT-SMOKE BESTANDEN");
    } else {
        eprintln!("RECONNECT-SMOKE FEHLGESCHLAGEN");
        std::process::exit(1);
    }
}
