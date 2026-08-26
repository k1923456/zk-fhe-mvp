use anyhow::Context;
use std::sync::Arc;
use tfhe::ClientKey;

use super::calculator::decrypt_fhe_u64;
use crate::domain::{
    DecryptedResult, StoredResultRow, encoded_avg_celsius, encoded_sum_celsius, encoded_var_celsius,
};

pub(crate) fn decrypt_stored_results(
    rows: Vec<StoredResultRow>,
    client_key: &ClientKey,
    count: u64,
) -> anyhow::Result<Vec<DecryptedResult>> {
    rows.into_iter()
        .map(|row| {
            let encoded_sum = decrypt_fhe_u64(&row.sum, client_key)
                .with_context(|| format!("解密 calculation_results.id={} 的 sum 失敗", row.id))?;
            let encoded_avg = decrypt_fhe_u64(&row.average, client_key).with_context(|| {
                format!("解密 calculation_results.id={} 的 average 失敗", row.id)
            })?;
            let encoded_var = decrypt_fhe_u64(&row.variance, client_key).with_context(|| {
                format!("解密 calculation_results.id={} 的 variance 失敗", row.id)
            })?;
            Ok(DecryptedResult {
                id: row.id,
                count,
                sum: encoded_sum_celsius(encoded_sum, count),
                average: encoded_avg_celsius(encoded_avg),
                variance: encoded_var_celsius(encoded_var),
                start_timestamp: row.start_timestamp,
                end_timestamp: row.end_timestamp,
                created_at: row.created_at,
            })
        })
        .collect()
}

pub(crate) fn decrypt_stored_results_arc(
    rows: Vec<StoredResultRow>,
    client_key: Arc<ClientKey>,
    count: u64,
) -> anyhow::Result<Vec<DecryptedResult>> {
    decrypt_stored_results(rows, client_key.as_ref(), count)
}
