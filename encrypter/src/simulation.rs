use anyhow::{Context, Result};
use csv::WriterBuilder;
use rand::Rng;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use tfhe::safe_serialization::safe_serialize;
use tfhe::{ConfigBuilder, generate_keys};

use crate::encrypt::{SERIALIZE_SIZE_LIMIT, ensure_parent_dir};

const SAMPLE_INTERVAL_SECONDS: u64 = 60;

pub fn genkey(out: &Path) -> Result<()> {
    println!("正在產生 TFHE client key...");
    let config = ConfigBuilder::default().build();
    let (client_key, _server_key) = generate_keys(config);

    let mut buffer = Vec::new();
    safe_serialize(&client_key, &mut buffer, SERIALIZE_SIZE_LIMIT)
        .context("序列化 FHE client key 失敗")?;

    ensure_parent_dir(out)?;
    let key_string = hex::encode(&buffer);
    fs::write(out, key_string.as_bytes())
        .with_context(|| format!("無法寫入 key 檔案 {}", out.display()))?;

    println!("已將 FHE key 寫入 {}", out.display());
    println!("此檔案含有可解密的秘密金鑰，請妥善保管。");
    Ok(())
}

pub fn gen_csv(n: usize, out: &Path) -> Result<()> {
    ensure_parent_dir(out)?;
    let mut writer = WriterBuilder::new()
        .from_path(out)
        .with_context(|| format!("無法建立 CSV 檔案 {}", out.display()))?;
    writer
        .write_record(["timestamp", "temperature"])
        .context("寫入 CSV 表頭失敗")?;

    let start = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("系統時間早於 UNIX epoch")?
        .as_secs();
    let mut rng = rand::thread_rng();

    for i in 0..n {
        let timestamp = start + i as u64 * SAMPLE_INTERVAL_SECONDS;
        // 模擬冷鏈常見區間（約 1.50°C ~ 6.50°C），保留兩位小數。
        let temperature = (rng.gen_range(1.50_f64..6.50) * 100.0).round() / 100.0;
        writer
            .write_record([timestamp.to_string(), format!("{temperature:.2}")])
            .context("寫入 CSV 資料列失敗")?;
    }
    writer.flush().context("flush CSV 失敗")?;

    println!("已產生 {n} 筆資料：{}", out.display());
    println!("欄位：timestamp (BIGINT), temperature (double)");
    Ok(())
}
