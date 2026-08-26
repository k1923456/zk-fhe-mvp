use anyhow::{Context, Result};
use std::env;
use std::path::PathBuf;
use std::time::Duration;

/// 從環境變數讀取的行程設定。
#[derive(Clone, Debug)]
pub struct Config {
    pub database_url: String,
    pub api_bind: String,
    pub fhe_key_path: PathBuf,
    pub worker_id: String,
    pub batch_size: usize,
    pub max_ingest: usize,
    pub max_attempts: i32,
    pub poll_interval: Duration,
    pub lease: Duration,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let worker_id =
            env::var("WORKER_ID").unwrap_or_else(|_| format!("worker-{}", uuid::Uuid::new_v4()));
        Ok(Self {
            database_url: env::var("DATABASE_URL").context("缺少環境變數 DATABASE_URL")?,
            api_bind: env::var("API_BIND").unwrap_or_else(|_| "0.0.0.0:8080".into()),
            fhe_key_path: env::var("FHE_KEY_PATH")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("./fhe_key")),
            worker_id,
            batch_size: env_usize("BATCH_SIZE", 10)?,
            max_ingest: env_usize("MAX_INGEST", 100)?,
            max_attempts: env_i32("MAX_ATTEMPTS", 5)?,
            poll_interval: Duration::from_secs(env_u64("POLL_INTERVAL_SECS", 2)?),
            lease: Duration::from_secs(env_u64("LEASE_SECS", 600)?),
        })
    }
}

fn env_usize(name: &str, default: usize) -> Result<usize> {
    match env::var(name) {
        Ok(raw) => raw
            .parse()
            .with_context(|| format!("{name}={raw} 不是有效的正整數")),
        Err(_) => Ok(default),
    }
}

fn env_u64(name: &str, default: u64) -> Result<u64> {
    match env::var(name) {
        Ok(raw) => raw
            .parse()
            .with_context(|| format!("{name}={raw} 不是有效的正整數")),
        Err(_) => Ok(default),
    }
}

fn env_i32(name: &str, default: i32) -> Result<i32> {
    match env::var(name) {
        Ok(raw) => raw
            .parse()
            .with_context(|| format!("{name}={raw} 不是有效的整數")),
        Err(_) => Ok(default),
    }
}
