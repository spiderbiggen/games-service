use crate::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use std::sync::Arc;

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/collections/{id}", get(get_collection))
}

/// `GET /api/v1/collections/{id}`
///
/// A collection (series) with the number of its listed games. The games themselves
/// come from `GET /api/v1/games?collection_id={id}`. A collection without a listed
/// game is not found, as it isn't searchable either.
async fn get_collection(
    State(state): State<Arc<AppState>>,
    Path(id): Path<u32>,
) -> impl IntoResponse {
    match data::collections::by_id(&state.pool, id).await {
        Ok(Some(collection)) => Json(collection).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => {
            tracing::error!("get_collection({id}) failed: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
