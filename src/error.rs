//! Ошибки приложения и конвертация в HTTP-ответы.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("не авторизован")]
    Unauthorized(String),
    #[error("бюджет исчерпан: {0}")]
    Budget(String),
    #[error("внутренняя ошибка")]
    Internal(anyhow::Error),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            AppError::Unauthorized(msg) => (StatusCode::UNAUTHORIZED, msg).into_response(),
            AppError::Budget(msg) => {
                tracing::warn!("бюджет: {msg}");
                (StatusCode::TOO_MANY_REQUESTS, msg).into_response()
            }
            AppError::Internal(e) => {
                tracing::error!("ошибка: {e:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "внутренняя ошибка").into_response()
            }
        }
    }
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        AppError::Internal(e)
    }
}
