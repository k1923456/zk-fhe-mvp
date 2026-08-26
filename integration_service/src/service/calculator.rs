use anyhow::{Context, Result, ensure};
use std::fs;
use std::path::Path;
use tfhe::prelude::*;
use tfhe::safe_serialization::{safe_deserialize, safe_serialize};
use tfhe::{ClientKey, CompressedFheUint16, FheInt64, FheUint16, FheUint64};

use crate::domain::{ClaimedRow, NewResult};

pub(crate) const SERIALIZE_SIZE_LIMIT: u64 = 1 << 30;

pub fn load_client_key(path: &Path) -> Result<ClientKey> {
    let key_string =
        fs::read_to_string(path).with_context(|| format!("無法讀取 FHE key {}", path.display()))?;
    let bytes = hex::decode(key_string.trim()).context("FHE key 不是有效的 hex 字串")?;
    safe_deserialize(bytes.as_slice(), SERIALIZE_SIZE_LIMIT)
        .map_err(anyhow::Error::msg)
        .context("反序列化 FHE client key 失敗")
}

fn deserialize_compressed(bytes: &[u8]) -> Result<CompressedFheUint16> {
    safe_deserialize(bytes, SERIALIZE_SIZE_LIMIT)
        .map_err(anyhow::Error::msg)
        .context("反序列化 CompressedFheUint16 失敗")
}

fn serialize_fhe_u64(ciphertext: &FheUint64) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    safe_serialize(ciphertext, &mut buffer, SERIALIZE_SIZE_LIMIT)
        .context("序列化 FheUint64 失敗")?;
    Ok(buffer)
}

pub(crate) fn decrypt_fhe_u64(bytes: &[u8], client_key: &ClientKey) -> Result<u64> {
    let ciphertext: FheUint64 = safe_deserialize(bytes, SERIALIZE_SIZE_LIMIT)
        .map_err(anyhow::Error::msg)
        .context("反序列化 FheUint64 失敗")?;
    Ok(ciphertext.decrypt(client_key))
}

fn to_fhe_u64(compressed: CompressedFheUint16) -> FheUint64 {
    let ct16: FheUint16 = compressed.decompress();
    ct16.cast_into()
}

/// 對一批 CompressedFheUint16 做與 encrypter 相同的 SUM / AVG / VAR。
pub fn compute_stats(rows: &[ClaimedRow]) -> Result<NewResult> {
    ensure!(!rows.is_empty(), "沒有可計算的密文");

    let mut values = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let compressed = deserialize_compressed(&row.value)
            .with_context(|| format!("第 {} 筆密文無法反序列化", index + 1))?;
        values.push(to_fhe_u64(compressed));
    }

    let mut summed: Option<FheUint64> = None;
    for value in &values {
        summed = Some(match summed.take() {
            Some(acc) => acc + value,
            None => value.clone(),
        });
    }
    let count = values.len() as u64;
    let sum = summed.context("沒有可加總的密文")?;
    let average = &sum / count;

    let avg_int: FheInt64 = average.clone().cast_into();
    let mut sum_sq: Option<FheUint64> = None;
    for value in values {
        let value_int: FheInt64 = value.cast_into();
        let diff = value_int - &avg_int;
        let square = &diff * &diff;
        let square_u64: FheUint64 = square.cast_into();
        sum_sq = Some(match sum_sq.take() {
            Some(acc) => acc + square_u64,
            None => square_u64,
        });
    }
    let variance = sum_sq.context("沒有可累計的平方差")? / count;

    let start_timestamp = rows
        .iter()
        .map(|row| row.recorded_at)
        .min()
        .expect("rows 非空");
    let end_timestamp = rows
        .iter()
        .map(|row| row.recorded_at)
        .max()
        .expect("rows 非空");

    Ok(NewResult {
        sum: serialize_fhe_u64(&sum)?,
        average: serialize_fhe_u64(&average)?,
        variance: serialize_fhe_u64(&variance)?,
        start_timestamp,
        end_timestamp,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use tfhe::{ConfigBuilder, generate_keys, set_server_key};

    fn encode_temperature(celsius: f64) -> u16 {
        ((celsius * 100.0).round() as i64 + 5_000) as u16
    }

    fn compressed_bytes(value: u16, client_key: &ClientKey) -> Vec<u8> {
        let ct = CompressedFheUint16::try_encrypt(value, client_key).unwrap();
        let mut buffer = Vec::new();
        safe_serialize(&ct, &mut buffer, SERIALIZE_SIZE_LIMIT).unwrap();
        buffer
    }

    #[test]
    fn stats_match_plaintext_integer_math() {
        let config = ConfigBuilder::default().build();
        let (client_key, server_key) = generate_keys(config);
        set_server_key(server_key);

        let left = encode_temperature(2.10);
        let right = encode_temperature(3.45);
        let now = Utc::now();
        let rows = vec![
            ClaimedRow {
                job_id: 1,
                raw_data_id: 1,
                recorded_at: now,
                value: compressed_bytes(left, &client_key),
            },
            ClaimedRow {
                job_id: 2,
                raw_data_id: 2,
                recorded_at: now,
                value: compressed_bytes(right, &client_key),
            },
        ];

        let result = compute_stats(&rows).unwrap();
        let sum: FheUint64 = safe_deserialize(result.sum.as_slice(), SERIALIZE_SIZE_LIMIT).unwrap();
        let avg: FheUint64 =
            safe_deserialize(result.average.as_slice(), SERIALIZE_SIZE_LIMIT).unwrap();
        let var: FheUint64 =
            safe_deserialize(result.variance.as_slice(), SERIALIZE_SIZE_LIMIT).unwrap();

        let sum_plain: u64 = sum.decrypt(&client_key);
        let avg_plain: u64 = avg.decrypt(&client_key);
        let var_plain: u64 = var.decrypt(&client_key);

        let expected_sum = u64::from(left) + u64::from(right);
        let expected_avg = expected_sum / 2;
        let d0 = i64::from(left) - expected_avg as i64;
        let d1 = i64::from(right) - expected_avg as i64;
        let expected_var = ((d0 * d0 + d1 * d1) as u64) / 2;

        assert_eq!(sum_plain, expected_sum);
        assert_eq!(avg_plain, expected_avg);
        assert_eq!(var_plain, expected_var);
    }
}
