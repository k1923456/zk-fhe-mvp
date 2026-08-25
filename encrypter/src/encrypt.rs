use anyhow::{Context, Result, ensure};
use csv::{ReaderBuilder, WriterBuilder};
use std::fs;
use std::path::Path;
use tfhe::prelude::*;
use tfhe::safe_serialization::{safe_deserialize, safe_serialize};
use tfhe::{
    ClientKey, CompactCiphertextList, CompactPublicKey, CompressedFheUint16, FheUint16, FheUint64,
    ServerKey, set_server_key,
};

/// 與 cold-chain-fhe-zk-mvp 相同的溫度編碼：
/// encoded = round(celsius × 100) + 5000
/// 結果以 u16 / CompressedFheUint16 儲存。
pub(crate) const TEMP_OFFSET_CENTI_C: i64 = 5_000;
/// encoded = 0 → -50.00°C
pub(crate) const MIN_TEMPERATURE_C: f64 = -50.00;
/// encoded = u16::MAX (65535) → 605.35°C
pub(crate) const MAX_TEMPERATURE_C: f64 = 605.35;
pub(crate) const SERIALIZE_SIZE_LIMIT: u64 = 1 << 30;
const TEMPERATURE_NUM_BITS: usize = 16;

pub(crate) fn ensure_parent_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("無法建立輸出目錄 {}", parent.display()))?;
        }
    }
    Ok(())
}

pub(crate) fn column_index(headers: &csv::StringRecord, name: &str) -> Result<usize> {
    headers
        .iter()
        .position(|header| header.trim() == name)
        .with_context(|| format!("CSV 缺少必要欄位 `{name}`"))
}

fn has_column(headers: &csv::StringRecord, name: &str) -> bool {
    headers.iter().any(|header| header.trim() == name)
}

pub(crate) fn parse_timestamp(raw: &str, row: usize) -> Result<i64> {
    let trimmed = raw.trim();
    ensure!(!trimmed.is_empty(), "第 {row} 列 timestamp 為空");
    trimmed
        .parse::<i64>()
        .with_context(|| format!("第 {row} 列 timestamp `{trimmed}` 不是 BIGINT"))
}

fn parse_temperature(raw: &str, row: usize) -> Result<f64> {
    let trimmed = raw.trim();
    ensure!(!trimmed.is_empty(), "第 {row} 列 temperature 為空");
    trimmed
        .parse::<f64>()
        .with_context(|| format!("第 {row} 列 temperature `{trimmed}` 不是 double"))
}

pub(crate) fn load_client_key(path: &Path) -> Result<ClientKey> {
    let key_string = fs::read_to_string(path)
        .with_context(|| format!("無法讀取 key 檔案 {}", path.display()))?;
    let bytes = hex::decode(key_string.trim()).context("key 檔案不是有效的 hex 字串")?;
    safe_deserialize(bytes.as_slice(), SERIALIZE_SIZE_LIMIT)
        .map_err(anyhow::Error::msg)
        .context("反序列化 FHE client key 失敗")
}

fn serialize_hex<T>(item: &T) -> Result<String>
where
    T: serde::Serialize + tfhe::Versionize + tfhe::named::Named,
{
    let mut buffer = Vec::new();
    safe_serialize(item, &mut buffer, SERIALIZE_SIZE_LIMIT).context("序列化失敗")?;
    Ok(hex::encode(buffer))
}

fn deserialize_hex<T>(hex_str: &str) -> Result<T>
where
    T: serde::de::DeserializeOwned + tfhe::Unversionize + tfhe::named::Named,
{
    let bytes = hex::decode(hex_str.trim()).context("不是有效的 hex 字串")?;
    safe_deserialize(bytes.as_slice(), SERIALIZE_SIZE_LIMIT)
        .map_err(anyhow::Error::msg)
        .context("反序列化失敗")
}

pub(crate) fn serialize_compressed(ciphertext: &CompressedFheUint16) -> Result<String> {
    serialize_hex(ciphertext)
}

pub(crate) fn deserialize_compressed(hex_str: &str) -> Result<CompressedFheUint16> {
    deserialize_hex(hex_str)
}

fn serialize_compact_list(list: &CompactCiphertextList) -> Result<String> {
    serialize_hex(list)
}

fn deserialize_compact_list(hex_str: &str) -> Result<CompactCiphertextList> {
    deserialize_hex(hex_str)
}

fn serialize_sum(ciphertext: &FheUint64) -> Result<String> {
    serialize_hex(ciphertext)
}

pub(crate) fn encode_temperature(celsius: f64) -> Result<u16> {
    ensure!(
        celsius.is_finite(),
        "temperature 必須是有限數值，得到 {celsius}"
    );
    let encoded = (celsius * 100.0).round() as i64 + TEMP_OFFSET_CENTI_C;
    ensure!(
        encoded >= 0,
        "temperature {celsius} °C 低於可編碼下限 {MIN_TEMPERATURE_C:.2}°C"
    );
    ensure!(
        encoded <= i64::from(u16::MAX),
        "temperature {celsius} °C 高於可編碼上限 {MAX_TEMPERATURE_C:.2}°C"
    );
    u16::try_from(encoded).context("temperature 編碼後超出 u16 範圍")
}

pub(crate) fn enable_server_key(client_key: &ClientKey) {
    println!("正在導入 server key...");
    let server_key = ServerKey::new(client_key);
    set_server_key(server_key);
}

/// CompressedFheUint16 → decompress → FheUint16 → cast → FheUint64
fn compressed_to_summand(compressed: CompressedFheUint16) -> FheUint64 {
    let ct16: FheUint16 = compressed.decompress();
    ct16.cast_into()
}

pub(crate) fn expand_compact_list(list: &CompactCiphertextList) -> Result<Vec<FheUint16>> {
    let expander = list
        .expand()
        .map_err(anyhow::Error::msg)
        .context("server expand CompactCiphertextList 失敗")?;
    let mut values = Vec::with_capacity(expander.len());
    for index in 0..expander.len() {
        let ciphertext = expander
            .get::<FheUint16>(index)
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("expand 第 {index} 筆失敗"))?
            .with_context(|| format!("expand 第 {index} 筆為空"))?;
        values.push(ciphertext);
    }
    Ok(values)
}

fn read_plain_csv(path: &Path) -> Result<Vec<(i64, f64)>> {
    let mut reader = ReaderBuilder::new()
        .from_path(path)
        .with_context(|| format!("無法讀取 CSV {}", path.display()))?;
    let headers = reader.headers().context("讀取 CSV 表頭失敗")?.clone();
    let timestamp_idx = column_index(&headers, "timestamp")?;
    let temperature_idx = column_index(&headers, "temperature")?;

    let mut rows = Vec::new();
    for (row_number, record) in reader.records().enumerate() {
        let record = record.with_context(|| format!("解析 CSV 第 {} 列失敗", row_number + 2))?;
        let timestamp = parse_timestamp(record.get(timestamp_idx).unwrap_or(""), row_number + 2)?;
        let temperature =
            parse_temperature(record.get(temperature_idx).unwrap_or(""), row_number + 2)?;
        rows.push((timestamp, temperature));
    }
    Ok(rows)
}

pub(crate) enum EncryptedInput {
    /// 逐筆：timestamp + CompressedFheUint16
    Rows(Vec<(i64, CompressedFheUint16)>),
    /// batch：timestamps + CompactCiphertextList
    Batches(Vec<(Vec<i64>, CompactCiphertextList)>),
}

pub(crate) fn load_encrypted_csv(path: &Path) -> Result<EncryptedInput> {
    let mut reader = ReaderBuilder::new()
        .from_path(path)
        .with_context(|| format!("無法讀取 CSV {}", path.display()))?;
    let headers = reader.headers().context("讀取 CSV 表頭失敗")?.clone();

    if has_column(&headers, "timestamps") {
        let timestamps_idx = column_index(&headers, "timestamps")?;
        let cipher_idx = column_index(&headers, "cipher")?;
        let mut batches = Vec::new();
        for (row_number, record) in reader.records().enumerate() {
            let record =
                record.with_context(|| format!("解析 CSV 第 {} 列失敗", row_number + 2))?;
            let timestamps_raw = record.get(timestamps_idx).unwrap_or("").trim();
            ensure!(
                !timestamps_raw.is_empty(),
                "第 {} 列 timestamps 為空",
                row_number + 2
            );
            let timestamps = timestamps_raw
                .split(';')
                .map(|raw| parse_timestamp(raw, row_number + 2))
                .collect::<Result<Vec<_>>>()?;
            let cipher_hex = record.get(cipher_idx).unwrap_or("").trim();
            ensure!(
                !cipher_hex.is_empty(),
                "第 {} 列 cipher 為空",
                row_number + 2
            );
            let list = deserialize_compact_list(cipher_hex).with_context(|| {
                format!("解析第 {} 列 CompactCiphertextList 失敗", row_number + 2)
            })?;
            batches.push((timestamps, list));
        }
        Ok(EncryptedInput::Batches(batches))
    } else {
        let timestamp_idx = column_index(&headers, "timestamp")?;
        let cipher_idx = column_index(&headers, "cipher")?;
        let mut rows = Vec::new();
        for (row_number, record) in reader.records().enumerate() {
            let record =
                record.with_context(|| format!("解析 CSV 第 {} 列失敗", row_number + 2))?;
            let timestamp =
                parse_timestamp(record.get(timestamp_idx).unwrap_or(""), row_number + 2)?;
            let cipher_hex = record.get(cipher_idx).unwrap_or("").trim();
            ensure!(
                !cipher_hex.is_empty(),
                "第 {} 列 cipher 為空",
                row_number + 2
            );
            let ciphertext = deserialize_compressed(cipher_hex).with_context(|| {
                format!("解析第 {} 列 CompressedFheUint16 失敗", row_number + 2)
            })?;
            rows.push((timestamp, ciphertext));
        }
        Ok(EncryptedInput::Rows(rows))
    }
}

pub fn encrypt_csv(file: &Path, key_path: &Path, out: &Path) -> Result<()> {
    let client_key = load_client_key(key_path)?;
    let rows = read_plain_csv(file)?;

    ensure_parent_dir(out)?;
    let mut writer = WriterBuilder::new()
        .from_path(out)
        .with_context(|| format!("無法建立輸出 CSV {}", out.display()))?;
    writer
        .write_record(["timestamp", "cipher"])
        .context("寫入輸出表頭失敗")?;

    let mut count = 0usize;
    for (timestamp, temperature) in rows {
        let encoded = encode_temperature(temperature)?;
        let ciphertext = CompressedFheUint16::try_encrypt(encoded, &client_key)
            .with_context(|| format!("加密 timestamp={timestamp} 的溫度失敗"))?;
        writer
            .write_record([timestamp.to_string(), serialize_compressed(&ciphertext)?])
            .context("寫入加密結果失敗")?;
        count += 1;
        if count.is_multiple_of(10) {
            println!("已加密 {count} 筆...");
        }
    }
    writer.flush().context("flush 輸出 CSV 失敗")?;

    println!("加密完成：{count} 筆（CompressedFheUint16 / u16）");
    println!("輸入：{}", file.display());
    println!(
        "輸出：{}（timestamp BIGINT / cipher hex byte string）",
        out.display()
    );
    Ok(())
}

pub fn batch_encrypt_csv(
    file: &Path,
    batch_size: usize,
    key_path: &Path,
    out: &Path,
) -> Result<()> {
    ensure!(batch_size > 0, "-b 必須大於 0");
    let client_key = load_client_key(key_path)?;
    let rows = read_plain_csv(file)?;
    ensure!(!rows.is_empty(), "輸入 CSV 沒有可加密的資料列");

    println!("正在產生 CompactPublicKey...");
    let public_key = CompactPublicKey::new(&client_key);

    ensure_parent_dir(out)?;
    let mut writer = WriterBuilder::new()
        .from_path(out)
        .with_context(|| format!("無法建立輸出 CSV {}", out.display()))?;
    writer
        .write_record(["count", "timestamps", "cipher"])
        .context("寫入輸出表頭失敗")?;

    let mut packed = 0usize;
    for (batch_index, chunk) in rows.chunks(batch_size).enumerate() {
        let mut builder = CompactCiphertextList::builder(&public_key);
        let mut timestamps = Vec::with_capacity(chunk.len());
        for (timestamp, temperature) in chunk {
            let encoded = encode_temperature(*temperature)?;
            builder
                .push_with_num_bits(encoded, TEMPERATURE_NUM_BITS)
                .context("將 u16 溫度推入 CompactCiphertextList 失敗")?;
            timestamps.push(*timestamp);
        }
        let list = builder.build_packed();
        writer
            .write_record([
                chunk.len().to_string(),
                timestamps
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(";"),
                serialize_compact_list(&list)?,
            ])
            .context("寫入批次加密結果失敗")?;
        packed += chunk.len();
        println!(
            "已打包 batch {}：{} 筆（累計 {packed}）",
            batch_index + 1,
            chunk.len()
        );
    }
    writer.flush().context("flush 輸出 CSV 失敗")?;

    println!("批次加密完成：{packed} 筆，每批最多 {batch_size} 筆");
    println!("輸入：{}", file.display());
    println!(
        "輸出：{}（count / timestamps / CompactCiphertextList hex）",
        out.display()
    );
    Ok(())
}

pub fn sum_csv(file: &Path, key_path: &Path, out: &Path) -> Result<()> {
    let client_key = load_client_key(key_path)?;
    let input = load_encrypted_csv(file)?;
    enable_server_key(&client_key);

    let mut summed: Option<FheUint64> = None;
    let mut count = 0usize;

    match input {
        EncryptedInput::Rows(rows) => {
            ensure!(!rows.is_empty(), "輸入 CSV 沒有可加總的密文列");
            for (_, compressed) in rows {
                let value = compressed_to_summand(compressed);
                summed = Some(match summed {
                    Some(acc) => acc + value,
                    None => value,
                });
                count += 1;
                if count.is_multiple_of(10) {
                    println!("已同態加總 {count} 筆...");
                }
            }
        }
        EncryptedInput::Batches(batches) => {
            ensure!(!batches.is_empty(), "輸入 CSV 沒有可加總的 batch");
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
                    summed = Some(match summed {
                        Some(acc) => acc + value,
                        None => value,
                    });
                    count += 1;
                }
                println!("已同態加總 batch {}，累計 {count} 筆...", batch_index + 1);
            }
        }
    }

    let summed = summed.context("沒有可加總的密文")?;
    ensure_parent_dir(out)?;
    let mut writer = WriterBuilder::new()
        .from_path(out)
        .with_context(|| format!("無法建立輸出檔案 {}", out.display()))?;
    writer
        .write_record(["cipher"])
        .context("寫入加總密文表頭失敗")?;
    writer
        .write_record([serialize_sum(&summed)?])
        .context("寫入加總密文失敗")?;
    writer.flush().context("flush 加總密文失敗")?;

    let encoded_sum: u64 = summed.decrypt(&client_key);
    let celsius_sum = (encoded_sum as f64 - TEMP_OFFSET_CENTI_C as f64 * count as f64) / 100.0;

    println!("同態加總完成：{count} 筆（SUM 位於 FheUint64）");
    println!("明文總和（編碼整數）= {encoded_sum}");
    println!("明文總和（°C）      = {celsius_sum:.2}");
    println!("加總密文已寫入 {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tfhe::{ConfigBuilder, generate_keys};

    #[test]
    fn encode_matches_cold_chain_examples() {
        assert_eq!(encode_temperature(2.10).unwrap(), 5210u16);
        assert_eq!(encode_temperature(-1.25).unwrap(), 4875u16);
        assert_eq!(encode_temperature(MIN_TEMPERATURE_C).unwrap(), 0u16);
        assert_eq!(encode_temperature(MAX_TEMPERATURE_C).unwrap(), u16::MAX);
        assert!(encode_temperature(MIN_TEMPERATURE_C - 0.01).is_err());
        assert!(encode_temperature(MAX_TEMPERATURE_C + 0.01).is_err());
    }

    #[test]
    fn compressed_sum_uses_u64_space() {
        let config = ConfigBuilder::default().build();
        let (client_key, server_key) = generate_keys(config);
        set_server_key(server_key);

        let left = encode_temperature(2.10).unwrap();
        let right = encode_temperature(3.45).unwrap();
        let compressed_left = CompressedFheUint16::try_encrypt(left, &client_key).unwrap();
        let compressed_right = CompressedFheUint16::try_encrypt(right, &client_key).unwrap();
        let encrypted_sum =
            compressed_to_summand(compressed_left) + compressed_to_summand(compressed_right);
        let decrypted: u64 = encrypted_sum.decrypt(&client_key);
        assert_eq!(decrypted, u64::from(left) + u64::from(right));
    }

    #[test]
    fn compact_list_expand_and_sum() {
        let config = ConfigBuilder::default().build();
        let (client_key, server_key) = generate_keys(config);
        let public_key = CompactPublicKey::new(&client_key);
        set_server_key(server_key);

        let left = encode_temperature(2.10).unwrap();
        let right = encode_temperature(3.45).unwrap();
        let mut builder = CompactCiphertextList::builder(&public_key);
        builder.push_with_num_bits(left, 16).unwrap();
        builder.push_with_num_bits(right, 16).unwrap();
        let list = builder.build_packed();

        let expanded = expand_compact_list(&list).unwrap();
        assert_eq!(expanded.len(), 2);
        let sum: FheUint64 = expanded
            .into_iter()
            .map(|ct16| {
                let value: FheUint64 = ct16.cast_into();
                value
            })
            .reduce(|acc, value| acc + value)
            .unwrap();
        let decrypted: u64 = sum.decrypt(&client_key);
        assert_eq!(decrypted, u64::from(left) + u64::from(right));
    }
}
