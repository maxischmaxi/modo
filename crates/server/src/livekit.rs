//! LiveKit-Room-Token-Generierung (selbst gerolltes HS256-JWT).
//!
//! modo bleibt die Autorität: der Server signiert kurzlebige Room-JWTs mit dem
//! geteilten LiveKit-API-Secret. Bewusst **ohne** das schwere libwebrtc-Client-
//! SDK — nur HMAC-SHA256 über `hmac`/`sha2`, damit das statische musl-Binary
//! klein und abhängigkeitsarm bleibt. Das Format entspricht LiveKits
//! `AccessToken` (Standard-JWT, `video`-Grant-Claim).

use base64::Engine;
use hmac::{Hmac, Mac};
use serde::Serialize;
use sha2::Sha256;

use crate::config::Config;
use crate::error::ApiError;

type HmacSha256 = Hmac<Sha256>;

/// Default-Lebensdauer eines Room-Tokens (nur zum Beitreten nötig).
pub const TOKEN_TTL_SECS: i64 = 6 * 60 * 60;

#[derive(Serialize)]
struct VideoGrant<'a> {
    room: &'a str,
    #[serde(rename = "roomJoin")]
    room_join: bool,
    #[serde(rename = "canPublish")]
    can_publish: bool,
    #[serde(rename = "canSubscribe")]
    can_subscribe: bool,
    #[serde(rename = "canPublishData")]
    can_publish_data: bool,
}

#[derive(Serialize)]
struct Claims<'a> {
    /// API-Key (LiveKit erwartet ihn als `iss`).
    iss: &'a str,
    /// Identity des Teilnehmers (hier die `UserId`).
    sub: &'a str,
    /// Anzeigename in der LiveKit-Teilnehmerliste.
    name: &'a str,
    nbf: i64,
    iat: i64,
    exp: i64,
    video: VideoGrant<'a>,
}

fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Erzeugt ein signiertes LiveKit-Room-JWT für `identity` im Raum `room`.
pub fn mint_token(
    config: &Config,
    room: &str,
    identity: &str,
    name: &str,
    now_secs: i64,
    ttl_secs: i64,
) -> Result<String, ApiError> {
    let (Some(key), Some(secret)) = (
        config.livekit_api_key.as_deref(),
        config.livekit_api_secret.as_deref(),
    ) else {
        return Err(ApiError::internal("LiveKit ist nicht konfiguriert"));
    };

    let header = br#"{"alg":"HS256","typ":"JWT"}"#;
    let claims = Claims {
        iss: key,
        sub: identity,
        name,
        nbf: now_secs,
        iat: now_secs,
        exp: now_secs + ttl_secs,
        video: VideoGrant {
            room,
            room_join: true,
            can_publish: true,
            can_subscribe: true,
            can_publish_data: true,
        },
    };
    let claims_json =
        serde_json::to_vec(&claims).map_err(|_| ApiError::internal("Token-Serialisierung"))?;

    let signing_input = format!("{}.{}", b64url(header), b64url(&claims_json));
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|_| ApiError::internal("HMAC-Initialisierung"))?;
    mac.update(signing_input.as_bytes());
    let sig = mac.finalize().into_bytes();
    Ok(format!("{signing_input}.{}", b64url(&sig)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn cfg() -> Config {
        Config {
            bind: "127.0.0.1:8080".parse().unwrap(),
            public_url: "http://localhost".into(),
            db_path: ":memory:".into(),
            data_dir: ".".into(),
            registration_open: true,
            access_ttl: Duration::from_secs(900),
            refresh_ttl: Duration::from_secs(900),
            livekit_url: Some("wss://lk.example".into()),
            livekit_api_key: Some("devkey".into()),
            livekit_api_secret: Some("secretsecretsecret".into()),
        }
    }

    #[test]
    fn token_has_three_segments_and_grants() {
        let t = mint_token(&cfg(), "call-x", "user-1", "Alice", 1_700_000_000, 3600).unwrap();
        let parts: Vec<&str> = t.split('.').collect();
        assert_eq!(parts.len(), 3, "JWT muss header.payload.signature sein");

        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(parts[1])
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&payload).unwrap();
        assert_eq!(v["iss"], "devkey");
        assert_eq!(v["sub"], "user-1");
        assert_eq!(v["video"]["room"], "call-x");
        assert_eq!(v["video"]["roomJoin"], true);
    }
}
