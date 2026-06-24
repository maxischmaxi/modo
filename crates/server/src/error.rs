//! Einheitlicher API-Fehlertyp, der als JSON-`ErrorBody` ausgeliefert wird.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use modo_domain::DomainError;
use modo_protocol::rest::ErrorBody;
use modo_protocol::ErrorCode;

#[derive(Debug)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unauthorized, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Forbidden, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Conflict, message)
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidPayload, message)
    }

    pub fn rate_limited(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::RateLimited, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }
}

impl From<DomainError> for ApiError {
    fn from(e: DomainError) -> Self {
        // Interne Details nicht nach außen lecken.
        let message = match &e {
            DomainError::NotFound => "nicht gefunden".to_string(),
            DomainError::Conflict(m) => m.clone(),
            DomainError::Backend(_) => "interner Fehler".to_string(),
        };
        if let DomainError::Backend(detail) = &e {
            tracing::error!(error = %detail, "speicherfehler");
        }
        Self::new(e.code(), message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.code.http_status())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (
            status,
            Json(ErrorBody {
                code: self.code,
                message: self.message,
            }),
        )
            .into_response()
    }
}
