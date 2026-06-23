//! REST-Handler für Authentifizierung und Profil.

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use modo_domain::{NewSession, NewUser, User};
use modo_protocol::rest::{LoginRequest, RefreshRequest, RegisterRequest, TokenResponse};
use modo_protocol::UserDto;
use modo_storage_sqlite::now_millis;

use crate::auth::{generate_token, hash_password, hash_token, verify_password};
use crate::dto::user_dto;
use crate::error::ApiError;
use crate::AppState;

const MIN_PASSWORD_LEN: usize = 8;
const MAX_PASSWORD_LEN: usize = 256;

/// Erstellt eine neue Session und liefert frische Tokens.
async fn issue_session(state: &AppState, user: &User) -> Result<TokenResponse, ApiError> {
    let access = generate_token();
    let refresh = generate_token();
    let now = now_millis();
    let access_exp = now + state.config.access_ttl.as_millis() as i64;
    let refresh_exp = now + state.config.refresh_ttl.as_millis() as i64;

    state
        .store
        .create_session(NewSession {
            user_id: user.id,
            access_token_hash: hash_token(&access),
            refresh_token_hash: hash_token(&refresh),
            access_expires_at: access_exp,
            refresh_expires_at: refresh_exp,
        })
        .await?;

    Ok(TokenResponse {
        access_token: access,
        refresh_token: refresh,
        expires_in: state.config.access_ttl.as_secs() as i64,
        user: user_dto(user),
    })
}

fn validate_registration(req: &RegisterRequest) -> Result<(), ApiError> {
    let email = req.email.trim();
    if email.len() < 3 || !email.contains('@') {
        return Err(ApiError::invalid("Ungültige Email-Adresse"));
    }
    let name_len = req.username.chars().count();
    if !(3..=32).contains(&name_len)
        || !req
            .username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
    {
        return Err(ApiError::invalid(
            "Benutzername: 3–32 Zeichen, nur a–z, 0–9, . _ -",
        ));
    }
    if !(MIN_PASSWORD_LEN..=MAX_PASSWORD_LEN).contains(&req.password.len()) {
        return Err(ApiError::invalid(format!(
            "Passwort muss zwischen {MIN_PASSWORD_LEN} und {MAX_PASSWORD_LEN} Zeichen lang sein"
        )));
    }
    Ok(())
}

/// `POST /api/v1/auth/register`
pub async fn register(
    State(state): State<AppState>,
    Json(req): Json<RegisterRequest>,
) -> Result<(StatusCode, Json<TokenResponse>), ApiError> {
    if !state.config.registration_open {
        return Err(ApiError::forbidden("Registrierung ist deaktiviert"));
    }
    validate_registration(&req)?;

    let RegisterRequest {
        email,
        username,
        password,
        display_name,
        invite_token: _,
    } = req;

    let password_hash = tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .map_err(ApiError::internal)?;

    let user = state
        .store
        .create_user(NewUser {
            email: email.trim().to_string(),
            username,
            display_name: display_name.filter(|d| !d.trim().is_empty()),
            password_hash,
        })
        .await?;

    let tokens = issue_session(&state, &user).await?;
    Ok((StatusCode::CREATED, Json(tokens)))
}

/// `POST /api/v1/auth/login`
pub async fn login(
    State(state): State<AppState>,
    Json(req): Json<LoginRequest>,
) -> Result<Json<TokenResponse>, ApiError> {
    if !state.login_limiter.check(&req.login.to_lowercase()) {
        return Err(ApiError::rate_limited(
            "Zu viele Anmeldeversuche, bitte später erneut versuchen",
        ));
    }

    let user = state.store.find_by_login(&req.login).await?;
    // Generische Fehlermeldung, um Benutzer-Enumeration zu vermeiden.
    let invalid = || ApiError::unauthorized("Ungültige Anmeldedaten");
    let Some(user) = user else {
        return Err(invalid());
    };

    let hash = user.password_hash.clone();
    let password = req.password;
    let ok = tokio::task::spawn_blocking(move || verify_password(&password, &hash))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    if !ok {
        return Err(invalid());
    }

    let tokens = issue_session(&state, &user).await?;
    Ok(Json(tokens))
}

/// `POST /api/v1/auth/refresh` — rotiert Access- und Refresh-Token.
pub async fn refresh(
    State(state): State<AppState>,
    Json(req): Json<RefreshRequest>,
) -> Result<Json<TokenResponse>, ApiError> {
    let refresh_hash = hash_token(&req.refresh_token);
    let session = state
        .store
        .find_by_refresh_hash(&refresh_hash)
        .await?
        .ok_or_else(|| ApiError::unauthorized("Ungültiges Refresh-Token"))?;

    let now = now_millis();
    if !session.refresh_valid_at(now) {
        return Err(ApiError::unauthorized(
            "Refresh-Token abgelaufen oder widerrufen",
        ));
    }

    let user = state
        .store
        .find_by_id(session.user_id)
        .await?
        .ok_or_else(|| ApiError::unauthorized("Benutzer nicht gefunden"))?;

    let access = generate_token();
    let new_refresh = generate_token();
    let access_exp = now + state.config.access_ttl.as_millis() as i64;
    let refresh_exp = now + state.config.refresh_ttl.as_millis() as i64;

    state
        .store
        .rotate(
            session.id,
            &hash_token(&access),
            &hash_token(&new_refresh),
            access_exp,
            refresh_exp,
            now,
        )
        .await?;

    Ok(Json(TokenResponse {
        access_token: access,
        refresh_token: new_refresh,
        expires_in: state.config.access_ttl.as_secs() as i64,
        user: user_dto(&user),
    }))
}

/// `POST /api/v1/auth/logout` — widerruft die aktuelle Session.
pub async fn logout(
    State(state): State<AppState>,
    auth: crate::extract::AuthUser,
) -> Result<StatusCode, ApiError> {
    state.store.revoke(auth.session.id, now_millis()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/me`
pub async fn me(auth: crate::extract::AuthUser) -> Json<UserDto> {
    Json(user_dto(&auth.user))
}
