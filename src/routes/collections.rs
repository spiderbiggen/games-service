use crate::errors::Error;
use axum::Json;
use axum::extract::{Path, State};
use data::PgPool;
use domain::CollectionSummary;

/// `GET /v1/collections/{id}`
///
/// A collection (series) with the number of its listed games. The games themselves
/// come from `GET /v1/games?collection_id={id}`. A collection without a listed
/// game is not found, as it isn't searchable either.
pub async fn by_id(
    State(pool): State<PgPool>,
    Path(id): Path<u32>,
) -> Result<Json<CollectionSummary>, Error> {
    let collection = data::collections::by_id(&pool, id)
        .await?
        .ok_or(Error::NotFound)?;
    Ok(Json(collection))
}
