//! Authentifizierungs-Helfer und Axum-Extractor.

use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use modo_domain::{Session, User};
use modo_storage_sqlite::now_millis;

use crate::auth::hash_token;
use crate::error::ApiError;
use crate::AppState;

/// Validiert einen Access-Token und liefert den zugehörigen Benutzer + Session.
/// Gemeinsam genutzt von [`AuthUser`] (REST) und dem WebSocket-Upgrade.
pub async fn authenticate_access(
    state: &AppState,
    token: &str,
) -> Result<(User, Session), ApiError> {
    let hash = hash_token(token);
    let session = state
        .store
        .find_by_access_hash(&hash)
        .await?
        .ok_or_else(|| ApiError::unauthorized("Ungültiges Token"))?;

    if !session.access_valid_at(now_millis()) {
        return Err(ApiError::unauthorized("Token abgelaufen oder widerrufen"));
    }

    let user = state
        .store
        .find_by_id(session.user_id)
        .await?
        .ok_or_else(|| ApiError::unauthorized("Benutzer nicht gefunden"))?;

    Ok((user, session))
}

/// Ein authentifizierter Benutzer samt aktiver Session. Als Handler-Argument
/// erzwingt dieser Extractor einen gültigen Bearer-Access-Token.
pub struct AuthUser {
    pub user: User,
    pub session: Session,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .ok_or_else(|| {
                ApiError::unauthorized("Fehlender oder ungültiger Authorization-Header")
            })?;

        let (user, session) = authenticate_access(state, token).await?;
        Ok(AuthUser { user, session })
    }
}
