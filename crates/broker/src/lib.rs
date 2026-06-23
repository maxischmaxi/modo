//! # modo-broker
//!
//! Echtzeit-Fan-out hinter einem [`Broker`]-Trait. Die Single-Node-
//! Implementierung [`InProcessBroker`] nutzt pro Channel einen
//! `tokio::sync::broadcast`-Kanal.
//!
//! Für Mehrknotigkeit kann später ein `RedisBroker`/`NatsBroker` denselben
//! Trait implementieren, ohne dass sich die WebSocket-Handler ändern — sie
//! sprechen nur gegen `Broker`.

use dashmap::DashMap;
use modo_protocol::{ChannelId, ServerMessage};
use tokio::sync::broadcast;

/// Puffergröße pro Channel-Broadcast. Bei Überlauf erhält ein langsamer
/// Empfänger ein `Lagged` und überspringt verpasste Nachrichten (er lädt den
/// Verlauf dann per REST nach).
const CHANNEL_CAPACITY: usize = 256;

/// Veröffentlicht Echtzeit-Events an Channel-Abonnenten.
pub trait Broker: Send + Sync {
    /// Sendet `message` an alle aktuellen Abonnenten von `channel`.
    fn publish(&self, channel: ChannelId, message: ServerMessage);

    /// Abonniert die Live-Events eines Channels.
    fn subscribe(&self, channel: ChannelId) -> broadcast::Receiver<ServerMessage>;
}

/// In-Process-Broker (ein Knoten).
#[derive(Default)]
pub struct InProcessBroker {
    channels: DashMap<ChannelId, broadcast::Sender<ServerMessage>>,
}

impl InProcessBroker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn sender(&self, channel: ChannelId) -> broadcast::Sender<ServerMessage> {
        self.channels
            .entry(channel)
            .or_insert_with(|| broadcast::channel(CHANNEL_CAPACITY).0)
            .value()
            .clone()
    }
}

impl Broker for InProcessBroker {
    fn publish(&self, channel: ChannelId, message: ServerMessage) {
        if let Some(sender) = self.channels.get(&channel) {
            // Fehler nur, wenn gerade kein Empfänger lauscht — dann verwerfen.
            let _ = sender.send(message);
        }
    }

    fn subscribe(&self, channel: ChannelId) -> broadcast::Receiver<ServerMessage> {
        self.sender(channel).subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use modo_protocol::ServerMessage;

    #[tokio::test]
    async fn publish_reaches_subscribers() {
        let broker = InProcessBroker::new();
        let channel = ChannelId::generate();
        let mut rx = broker.subscribe(channel);

        broker.publish(channel, ServerMessage::Pong);
        let received = rx.recv().await.expect("should receive");
        assert!(matches!(received, ServerMessage::Pong));
    }

    #[tokio::test]
    async fn publish_without_subscriber_is_noop() {
        let broker = InProcessBroker::new();
        // Kein Panic, auch wenn niemand lauscht.
        broker.publish(ChannelId::generate(), ServerMessage::Pong);
    }
}
