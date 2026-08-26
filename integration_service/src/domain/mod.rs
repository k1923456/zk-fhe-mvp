use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

pub const DEFAULT_MAX_INGEST: usize = 100;
pub const TEMP_OFFSET_CENTI_C: f64 = 5_000.0;

/// Worker 每批筆數；攝氏總和換算要用。
pub const DEFAULT_STATS_COUNT: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Pending,
    Leased,
    Succeeded,
    Failed,
}

impl JobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Leased => "leased",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
        }
    }
}

/// POST body 單筆：對齊 encrypter 逐筆輸出 `timestamp,cipher`。
#[derive(Debug, Clone, Deserialize)]
pub struct IngestRecord {
    #[serde(deserialize_with = "deserialize_timestamp")]
    pub timestamp: DateTime<Utc>,
    pub cipher: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct IngestResponse {
    pub inserted: usize,
    pub raw_data_ids: Vec<i64>,
}

#[derive(Debug, Clone)]
pub struct NewRawRow {
    pub recorded_at: DateTime<Utc>,
    pub value: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ClaimedRow {
    pub job_id: i64,
    pub raw_data_id: i64,
    pub recorded_at: DateTime<Utc>,
    pub value: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct NewResult {
    pub sum: Vec<u8>,
    pub average: Vec<u8>,
    pub variance: Vec<u8>,
    pub start_timestamp: DateTime<Utc>,
    pub end_timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct StoredResultRow {
    pub id: i64,
    pub sum: Vec<u8>,
    pub average: Vec<u8>,
    pub variance: Vec<u8>,
    pub start_timestamp: DateTime<Utc>,
    pub end_timestamp: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

/// GET `/v1/results`：解密後的明文統計（攝氏）。
#[derive(Debug, Clone, Serialize)]
pub struct DecryptedResult {
    pub id: i64,
    pub count: u64,
    pub sum: f64,
    pub average: f64,
    pub variance: f64,
    pub start_timestamp: DateTime<Utc>,
    pub end_timestamp: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

pub fn encoded_sum_celsius(encoded: u64, count: u64) -> f64 {
    (encoded as f64 - TEMP_OFFSET_CENTI_C * count as f64) / 100.0
}

pub fn encoded_avg_celsius(encoded: u64) -> f64 {
    (encoded as f64 - TEMP_OFFSET_CENTI_C) / 100.0
}

pub fn encoded_var_celsius(encoded: u64) -> f64 {
    encoded as f64 / 10_000.0
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    NotImplemented(String),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

pub fn decode_cipher_hex(hex_str: &str) -> Result<Vec<u8>, AppError> {
    let trimmed = hex_str.trim();
    if trimmed.is_empty() {
        return Err(AppError::BadRequest("cipher 不可為空".into()));
    }
    if trimmed.len() % 2 != 0 {
        return Err(AppError::BadRequest("cipher 不是偶數長度的 hex".into()));
    }
    hex::decode(trimmed).map_err(|_| AppError::BadRequest("cipher 不是有效的 hex 字串".into()))
}

pub fn parse_timestamp_str(raw: &str) -> Result<DateTime<Utc>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("timestamp 為空".into());
    }
    if let Ok(secs) = trimmed.parse::<i64>() {
        return unix_to_utc(secs);
    }
    DateTime::parse_from_rfc3339(trimmed)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|_| format!("timestamp `{trimmed}` 不是 unix 秒數或 RFC3339"))
}

fn unix_to_utc(secs: i64) -> Result<DateTime<Utc>, String> {
    DateTime::from_timestamp(secs, 0).ok_or_else(|| format!("timestamp {secs} 超出可表示範圍"))
}

fn deserialize_timestamp<'de, D>(deserializer: D) -> Result<DateTime<Utc>, D::Error>
where
    D: Deserializer<'de>,
{
    struct TsVisitor;

    impl<'de> serde::de::Visitor<'de> for TsVisitor {
        type Value = DateTime<Utc>;

        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("unix 秒數（數字或字串）或 RFC3339")
        }

        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
            unix_to_utc(v).map_err(E::custom)
        }

        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
            let secs = i64::try_from(v).map_err(E::custom)?;
            unix_to_utc(secs).map_err(E::custom)
        }

        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
            parse_timestamp_str(v).map_err(E::custom)
        }
    }

    deserializer.deserialize_any(TsVisitor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unix_string_and_number() {
        let from_str = parse_timestamp_str("1787675762").unwrap();
        assert_eq!(from_str.timestamp(), 1_787_675_762);
        let rec: IngestRecord =
            serde_json::from_str(r#"{"timestamp":1787675762,"cipher":"ab"}"#).unwrap();
        assert_eq!(rec.timestamp.timestamp(), 1_787_675_762);
        let rec: IngestRecord =
            serde_json::from_str(r#"{"timestamp":"1787675762","cipher":"ab"}"#).unwrap();
        assert_eq!(rec.timestamp.timestamp(), 1_787_675_762);
    }

    #[test]
    fn rejects_odd_hex() {
        assert!(decode_cipher_hex("abc").is_err());
        assert!(decode_cipher_hex("abcd").is_ok());
    }

    #[test]
    fn encoded_stats_convert_like_encrypter() {
        let encoded_sum = 5_210u64 + 5_345;
        let encoded_avg = encoded_sum / 2;
        assert!((encoded_sum_celsius(encoded_sum, 2) - 5.55).abs() < 1e-9);
        assert!((encoded_avg_celsius(encoded_avg) - 2.77).abs() < 1e-9);
        assert!((encoded_var_celsius(20_236) - 2.0236).abs() < 1e-9);
    }
}
