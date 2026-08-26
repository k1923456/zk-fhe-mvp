use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use sqlx::PgPool;
use std::net::SocketAddr;
use std::str::FromStr;
use tokio::net::TcpListener;
use tower_http::trace::TraceLayer;

use crate::config::Config;
use crate::domain::{AppError, DecryptedResult, IngestRecord, IngestResponse};
use crate::repository;
use crate::service::ingest_records;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub max_ingest: usize,
    pub batch_size: usize,
    #[cfg(feature = "fhe")]
    pub client_key: std::sync::Arc<tfhe::ClientKey>,
}

pub async fn serve(config: Config, pool: PgPool) -> anyhow::Result<()> {
    let bind = SocketAddr::from_str(&config.api_bind)?;
    let app = router(AppState {
        pool,
        max_ingest: config.max_ingest,
        batch_size: config.batch_size,
        #[cfg(feature = "fhe")]
        client_key: {
            tracing::info!("載入 FHE client key：{}", config.fhe_key_path.display());
            std::sync::Arc::new(super::calculator::load_client_key(&config.fhe_key_path)?)
        },
    });
    tracing::info!("API 監聽 {bind}");
    let listener = TcpListener::bind(bind).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/records", post(post_records))
        .route("/v1/results", get(get_results))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn health(State(state): State<AppState>) -> Result<Json<serde_json::Value>, AppError> {
    repository::ping(&state.pool).await?;
    Ok(Json(json!({ "status": "ok" })))
}

async fn post_records(
    State(state): State<AppState>,
    Json(records): Json<Vec<IngestRecord>>,
) -> Result<(StatusCode, Json<IngestResponse>), AppError> {
    let response = ingest_records(&state.pool, records, state.max_ingest).await?;
    Ok((StatusCode::CREATED, Json(response)))
}

async fn get_results(
    State(state): State<AppState>,
) -> Result<Json<Vec<DecryptedResult>>, AppError> {
    #[cfg(not(feature = "fhe"))]
    {
        let _ = state;
        return Err(AppError::NotImplemented(
            "此 API 未編譯 FHE，無法解密 calculation_results".into(),
        ));
    }

    #[cfg(feature = "fhe")]
    {
        let rows = repository::list_calculation_results(&state.pool).await?;
        let client_key = state.client_key.clone();
        let count = u64::try_from(state.batch_size).unwrap_or(crate::domain::DEFAULT_STATS_COUNT);
        let decrypted = tokio::task::spawn_blocking(move || {
            super::results::decrypt_stored_results_arc(rows, client_key, count)
        })
        .await
        .map_err(|err| AppError::Other(anyhow::anyhow!("解密工作失敗：{err}")))??;
        Ok(Json(decrypted))
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, message) = match &self {
            AppError::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg.clone()),
            AppError::NotImplemented(msg) => (StatusCode::NOT_IMPLEMENTED, msg.clone()),
            AppError::Database(err) => {
                tracing::error!(error = %err, "資料庫錯誤");
                (StatusCode::INTERNAL_SERVER_ERROR, "資料庫錯誤".into())
            }
            AppError::Other(err) => {
                tracing::error!(error = %err, "內部錯誤");
                (StatusCode::INTERNAL_SERVER_ERROR, "內部錯誤".into())
            }
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
