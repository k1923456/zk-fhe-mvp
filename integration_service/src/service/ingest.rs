use crate::domain::{
    AppError, DEFAULT_MAX_INGEST, IngestRecord, IngestResponse, NewRawRow, decode_cipher_hex,
};
use crate::repository;
use sqlx::PgPool;

pub async fn ingest_records(
    pool: &PgPool,
    records: Vec<IngestRecord>,
    max_ingest: usize,
) -> Result<IngestResponse, AppError> {
    let limit = if max_ingest == 0 {
        DEFAULT_MAX_INGEST
    } else {
        max_ingest
    };
    if records.is_empty() {
        return Err(AppError::BadRequest("JSON array 不可為空".into()));
    }
    if records.len() > limit {
        return Err(AppError::BadRequest(format!(
            "單次最多 {limit} 筆，收到 {} 筆",
            records.len()
        )));
    }

    let mut rows = Vec::with_capacity(records.len());
    for (index, record) in records.into_iter().enumerate() {
        let value = decode_cipher_hex(&record.cipher).map_err(|err| match err {
            AppError::BadRequest(msg) => AppError::BadRequest(format!("第 {} 筆 {msg}", index + 1)),
            other => other,
        })?;
        rows.push(NewRawRow {
            recorded_at: record.timestamp,
            value,
        });
    }

    let raw_data_ids = repository::insert_raw_data_with_jobs(pool, &rows).await?;
    Ok(IngestResponse {
        inserted: raw_data_ids.len(),
        raw_data_ids,
    })
}
