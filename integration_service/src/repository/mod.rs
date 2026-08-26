use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use std::time::Duration;

use crate::domain::{AppError, ClaimedRow, JobStatus, NewRawRow, NewResult, StoredResultRow};

pub async fn insert_raw_data_with_jobs(
    pool: &PgPool,
    rows: &[NewRawRow],
) -> Result<Vec<i64>, AppError> {
    let mut tx = pool.begin().await?;
    let mut ids = Vec::with_capacity(rows.len());
    for row in rows {
        let id: i64 = sqlx::query_scalar(
            r#"
            INSERT INTO raw_data (recorded_at, value)
            VALUES ($1, $2)
            RETURNING id
            "#,
        )
        .bind(row.recorded_at)
        .bind(&row.value)
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query(
            r#"
            INSERT INTO calculation_jobs (raw_data_id, status)
            VALUES ($1, $2)
            "#,
        )
        .bind(id)
        .bind(JobStatus::Pending.as_str())
        .execute(&mut *tx)
        .await?;

        ids.push(id);
    }
    tx.commit().await?;
    Ok(ids)
}

pub async fn expire_stale_leases(pool: &PgPool, max_attempts: i32) -> Result<u64, AppError> {
    let failed = sqlx::query(
        r#"
        UPDATE calculation_jobs
        SET status = $1,
            finished_at = now(),
            locked_by = NULL,
            lease_until = NULL
        WHERE status = $2
          AND lease_until < now()
          AND attempts >= $3
        "#,
    )
    .bind(JobStatus::Failed.as_str())
    .bind(JobStatus::Leased.as_str())
    .bind(max_attempts)
    .execute(pool)
    .await?;

    let released = sqlx::query(
        r#"
        UPDATE calculation_jobs
        SET status = $1,
            locked_by = NULL,
            lease_until = NULL
        WHERE status = $2
          AND lease_until < now()
          AND attempts < $3
        "#,
    )
    .bind(JobStatus::Pending.as_str())
    .bind(JobStatus::Leased.as_str())
    .bind(max_attempts)
    .execute(pool)
    .await?;

    Ok(failed.rows_affected() + released.rows_affected())
}

/// 以 FOR UPDATE SKIP LOCKED 一次租下剛好 `batch_size` 筆；不足則整批不租。
pub async fn claim_batch(
    pool: &PgPool,
    worker_id: &str,
    batch_size: i64,
    max_attempts: i32,
    lease: Duration,
) -> Result<Option<Vec<ClaimedRow>>, AppError> {
    let mut tx = pool.begin().await?;
    let candidates: Vec<(i64, i64, DateTime<Utc>, Vec<u8>)> = sqlx::query_as(
        r#"
        SELECT j.id, r.id, r.recorded_at, r.value
        FROM calculation_jobs j
        INNER JOIN raw_data r ON r.id = j.raw_data_id
        WHERE j.status = $1
          AND j.attempts < $2
        ORDER BY r.recorded_at ASC, j.id ASC
        LIMIT $3
        FOR UPDATE OF j SKIP LOCKED
        "#,
    )
    .bind(JobStatus::Pending.as_str())
    .bind(max_attempts)
    .bind(batch_size)
    .fetch_all(&mut *tx)
    .await?;

    if candidates.len() < batch_size as usize {
        tx.rollback().await?;
        return Ok(None);
    }

    let job_ids: Vec<i64> = candidates.iter().map(|row| row.0).collect();
    let lease_until =
        Utc::now() + chrono::Duration::seconds(i64::try_from(lease.as_secs()).unwrap_or(i64::MAX));
    sqlx::query(
        r#"
        UPDATE calculation_jobs
        SET status = $1,
            locked_by = $2,
            lease_until = $3,
            started_at = COALESCE(started_at, now()),
            attempts = attempts + 1
        WHERE id = ANY($4)
        "#,
    )
    .bind(JobStatus::Leased.as_str())
    .bind(worker_id)
    .bind(lease_until)
    .bind(&job_ids)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(Some(
        candidates
            .into_iter()
            .map(|(job_id, raw_data_id, recorded_at, value)| ClaimedRow {
                job_id,
                raw_data_id,
                recorded_at,
                value,
            })
            .collect(),
    ))
}

pub async fn complete_batch(
    pool: &PgPool,
    job_ids: &[i64],
    result: &NewResult,
) -> Result<i64, AppError> {
    let mut tx = pool.begin().await?;
    let result_id = insert_result(&mut tx, result).await?;
    sqlx::query(
        r#"
        UPDATE calculation_jobs
        SET status = $1,
            finished_at = now(),
            locked_by = NULL,
            lease_until = NULL
        WHERE id = ANY($2)
        "#,
    )
    .bind(JobStatus::Succeeded.as_str())
    .bind(job_ids)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(result_id)
}

pub async fn fail_or_release_batch(
    pool: &PgPool,
    job_ids: &[i64],
    max_attempts: i32,
) -> Result<(), AppError> {
    sqlx::query(
        r#"
        UPDATE calculation_jobs
        SET status = CASE
                WHEN attempts >= $1 THEN $2
                ELSE $3
            END,
            finished_at = CASE
                WHEN attempts >= $1 THEN now()
                ELSE NULL
            END,
            locked_by = NULL,
            lease_until = NULL
        WHERE id = ANY($4)
        "#,
    )
    .bind(max_attempts)
    .bind(JobStatus::Failed.as_str())
    .bind(JobStatus::Pending.as_str())
    .bind(job_ids)
    .execute(pool)
    .await?;
    Ok(())
}

async fn insert_result(
    tx: &mut Transaction<'_, Postgres>,
    result: &NewResult,
) -> Result<i64, AppError> {
    let id = sqlx::query_scalar(
        r#"
        INSERT INTO calculation_results
            (sum, average, variance, start_timestamp, end_timestamp)
        VALUES ($1, $2, $3, $4, $5)
        RETURNING id
        "#,
    )
    .bind(&result.sum)
    .bind(&result.average)
    .bind(&result.variance)
    .bind(result.start_timestamp)
    .bind(result.end_timestamp)
    .fetch_one(&mut **tx)
    .await?;
    Ok(id)
}

pub async fn ping(pool: &PgPool) -> Result<(), AppError> {
    sqlx::query("SELECT 1").execute(pool).await?;
    Ok(())
}

pub async fn list_calculation_results(pool: &PgPool) -> Result<Vec<StoredResultRow>, AppError> {
    let rows: Vec<(
        i64,
        Vec<u8>,
        Vec<u8>,
        Vec<u8>,
        DateTime<Utc>,
        DateTime<Utc>,
        DateTime<Utc>,
    )> = sqlx::query_as(
        r#"
        SELECT id, "sum", average, variance, start_timestamp, end_timestamp, created_at
        FROM calculation_results
        ORDER BY id ASC
        "#,
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(
            |(id, sum, average, variance, start_timestamp, end_timestamp, created_at)| {
                StoredResultRow {
                    id,
                    sum,
                    average,
                    variance,
                    start_timestamp,
                    end_timestamp,
                    created_at,
                }
            },
        )
        .collect())
}
