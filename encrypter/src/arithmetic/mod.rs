use anyhow::{Context, Result, ensure};
use tfhe::FheUint64;
use tfhe::prelude::*;

use crate::encrypt::{EncryptedInput, expand_compact_list, to_fhe_u64};

pub(crate) mod avg;
pub(crate) mod sum;
pub(crate) mod var;

/// 將逐筆 CompressedFheUint16 或 batch CompactCiphertextList 展開成 FheUint64。
pub(crate) fn for_each_encoded_u64(
    input: EncryptedInput,
    mut visit: impl FnMut(FheUint64) -> Result<()>,
) -> Result<usize> {
    let mut count = 0usize;
    match input {
        EncryptedInput::Rows(rows) => {
            ensure!(!rows.is_empty(), "輸入 CSV 沒有可處理的密文列");
            for (_, compressed) in rows {
                visit(to_fhe_u64(compressed))?;
                count += 1;
                if count.is_multiple_of(10) {
                    println!("已處理 {count} 筆...");
                }
            }
        }
        EncryptedInput::Batches(batches) => {
            ensure!(!batches.is_empty(), "輸入 CSV 沒有可處理的 batch");
            for (batch_index, (timestamps, list)) in batches.into_iter().enumerate() {
                let expanded = expand_compact_list(&list)?;
                ensure!(
                    timestamps.len() == expanded.len(),
                    "第 {} 個 batch 的 timestamps 數量 ({}) 與 expand 後筆數 ({}) 不一致",
                    batch_index + 1,
                    timestamps.len(),
                    expanded.len()
                );
                for ct16 in expanded {
                    let value: FheUint64 = ct16.cast_into();
                    visit(value)?;
                    count += 1;
                }
                println!("已處理 batch {}，累計 {count} 筆...", batch_index + 1);
            }
        }
    }
    Ok(count)
}

pub(crate) fn accumulate_sum(input: EncryptedInput) -> Result<(FheUint64, usize)> {
    let mut summed: Option<FheUint64> = None;
    let count = for_each_encoded_u64(input, |value| {
        summed = Some(match summed.take() {
            Some(acc) => acc + value,
            None => value,
        });
        Ok(())
    })?;
    let summed = summed.context("沒有可加總的密文")?;
    Ok((summed, count))
}
