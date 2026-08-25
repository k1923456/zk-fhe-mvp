use anyhow::{Context, Result};
use csv::WriterBuilder;
use std::path::Path;
use tfhe::prelude::*;

use crate::encrypt::{
    EncryptedInput, TEMP_OFFSET_CENTI_C, enable_server_key, ensure_parent_dir, expand_compact_list,
    load_client_key, load_encrypted_csv,
};

pub(crate) fn decode_temperature(encoded: u16) -> f64 {
    (encoded as f64 - TEMP_OFFSET_CENTI_C as f64) / 100.0
}

pub fn decrypt_csv(file: &Path, key_path: &Path, out: &Path) -> Result<()> {
    let client_key = load_client_key(key_path)?;
    let input = load_encrypted_csv(file)?;

    ensure_parent_dir(out)?;
    let mut writer = WriterBuilder::new()
        .from_path(out)
        .with_context(|| format!("無法建立輸出 CSV {}", out.display()))?;
    writer
        .write_record(["timestamp", "temperature"])
        .context("寫入輸出表頭失敗")?;

    let mut count = 0usize;
    match input {
        EncryptedInput::Rows(rows) => {
            for (timestamp, compressed) in rows {
                let ct16 = compressed.decompress();
                let encoded: u16 = ct16.decrypt(&client_key);
                write_decoded_row(&mut writer, timestamp, encoded)?;
                count += 1;
                if count.is_multiple_of(10) {
                    println!("已解密 {count} 筆...");
                }
            }
        }
        EncryptedInput::Batches(batches) => {
            enable_server_key(&client_key);
            for (batch_index, (timestamps, list)) in batches.into_iter().enumerate() {
                let expanded = expand_compact_list(&list)?;
                anyhow::ensure!(
                    timestamps.len() == expanded.len(),
                    "第 {} 個 batch 的 timestamps 數量與 expand 後筆數不一致",
                    batch_index + 1
                );
                for (timestamp, ct16) in timestamps.into_iter().zip(expanded) {
                    let encoded: u16 = ct16.decrypt(&client_key);
                    write_decoded_row(&mut writer, timestamp, encoded)?;
                    count += 1;
                }
                println!("已解密 batch {}，累計 {count} 筆...", batch_index + 1);
            }
        }
    }
    writer.flush().context("flush 輸出 CSV 失敗")?;

    println!("解密完成：{count} 筆");
    println!("輸入：{}", file.display());
    println!(
        "輸出：{}（timestamp BIGINT / temperature double）",
        out.display()
    );
    Ok(())
}

fn write_decoded_row(
    writer: &mut csv::Writer<std::fs::File>,
    timestamp: i64,
    encoded: u16,
) -> Result<()> {
    let temperature = decode_temperature(encoded);
    writer
        .write_record([timestamp.to_string(), format!("{temperature:.2}")])
        .context("寫入解密結果失敗")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encrypt::{deserialize_compressed, encode_temperature, serialize_compressed};
    use tfhe::{CompressedFheUint16, ConfigBuilder, generate_keys};

    #[test]
    fn decode_reverses_encode() {
        assert!((decode_temperature(5210) - 2.10).abs() < 1e-9);
        assert!((decode_temperature(4875) - (-1.25)).abs() < 1e-9);
    }

    #[test]
    fn compressed_encrypt_decrypt_roundtrip() {
        let config = ConfigBuilder::default().build();
        let (client_key, _) = generate_keys(config);
        let encoded = encode_temperature(4.12).unwrap();
        let ciphertext = CompressedFheUint16::try_encrypt(encoded, &client_key).unwrap();
        let hex = serialize_compressed(&ciphertext).unwrap();
        let restored = deserialize_compressed(&hex).unwrap();
        let decrypted: u16 = restored.decompress().decrypt(&client_key);
        assert_eq!(decrypted, encoded);
        assert!((decode_temperature(decrypted) - 4.12).abs() < 1e-9);
    }
}
