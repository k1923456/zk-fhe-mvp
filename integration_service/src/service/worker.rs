use anyhow::Result;
use sqlx::PgPool;
use tfhe::{ServerKey, set_server_key};
use tokio::time::sleep;

use crate::config::Config;
use crate::repository;
use crate::service::calculator::{compute_stats, load_client_key};

pub async fn run_worker(config: Config, pool: PgPool) -> Result<()> {
    let client_key = load_client_key(&config.fhe_key_path)?;
    tracing::info!("正在導入 server key...");
    let server_key = ServerKey::new(&client_key);
    set_server_key(server_key);
    tracing::info!(
        worker_id = %config.worker_id,
        batch_size = config.batch_size,
        "worker 開始輪詢"
    );

    let shutdown = shutdown_signal();
    tokio::pin!(shutdown);

    loop {
        tokio::select! {
            _ = &mut shutdown => {
                tracing::info!("worker 收到停止訊號");
                break;
            }
            _ = run_once(&config, &pool) => {}
        }
    }
    Ok(())
}

async fn run_once(config: &Config, pool: &PgPool) {
    if let Err(error) = repository::expire_stale_leases(pool, config.max_attempts).await {
        tracing::error!(%error, "回收過期租約失敗");
        sleep(config.poll_interval).await;
        return;
    }

    let claimed = match repository::claim_batch(
        pool,
        &config.worker_id,
        i64::try_from(config.batch_size).unwrap_or(10),
        config.max_attempts,
        config.lease,
    )
    .await
    {
        Ok(claimed) => claimed,
        Err(error) => {
            tracing::error!(%error, "租用 calculation_jobs 失敗");
            sleep(config.poll_interval).await;
            return;
        }
    };

    let Some(rows) = claimed else {
        tracing::debug!("待處理資料不足 {} 筆，等待中", config.batch_size);
        sleep(config.poll_interval).await;
        return;
    };

    let job_ids: Vec<i64> = rows.iter().map(|row| row.job_id).collect();
    tracing::info!(count = rows.len(), "開始同態 sum/avg/var");

    match compute_stats(&rows) {
        Ok(result) => match repository::complete_batch(pool, &job_ids, &result).await {
            Ok(result_id) => {
                tracing::info!(
                    result_id,
                    start = %result.start_timestamp,
                    end = %result.end_timestamp,
                    "已寫入 calculation_results"
                );
            }
            Err(error) => {
                tracing::error!(%error, "寫入計算結果失敗");
                if let Err(release_error) =
                    repository::fail_or_release_batch(pool, &job_ids, config.max_attempts).await
                {
                    tracing::error!(%release_error, "釋放 job 失敗");
                }
            }
        },
        Err(error) => {
            tracing::error!(%error, "同態計算失敗");
            if let Err(release_error) =
                repository::fail_or_release_batch(pool, &job_ids, config.max_attempts).await
            {
                tracing::error!(%release_error, "釋放 job 失敗");
            }
        }
    }
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
