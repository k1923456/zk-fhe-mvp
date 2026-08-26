use anyhow::{Context, Result};
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, postgres::PgConnectOptions};
use std::str::FromStr;
use std::time::Duration;

pub async fn connect(database_url: &str) -> Result<PgPool> {
    let options = PgConnectOptions::from_str(database_url).context("DATABASE_URL 格式無效")?;
    PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(15))
        .connect_with(options)
        .await
        .context("連線 PostgreSQL 失敗")
}

pub async fn migrate(pool: &PgPool) -> Result<()> {
    sqlx::migrate!("./src/db/migrations")
        .run(pool)
        .await
        .context("執行資料庫 migration 失敗")?;
    Ok(())
}
