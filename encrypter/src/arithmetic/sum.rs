use anyhow::Result;
use std::path::Path;
use tfhe::prelude::*;

use crate::arithmetic::accumulate_sum;
use crate::encrypt::{
    TEMP_OFFSET_CENTI_C, enable_server_key, load_client_key, load_encrypted_csv, write_fhe_u64_csv,
};

pub fn sum_csv(file: &Path, key_path: &Path, out: &Path) -> Result<()> {
    let client_key = load_client_key(key_path)?;
    let input = load_encrypted_csv(file)?;
    enable_server_key(&client_key);

    let (summed, count) = accumulate_sum(input)?;
    write_fhe_u64_csv(out, &summed)?;

    let encoded_sum: u64 = summed.decrypt(&client_key);
    let celsius_sum = (encoded_sum as f64 - TEMP_OFFSET_CENTI_C as f64 * count as f64) / 100.0;

    println!("同態加總完成：{count} 筆（SUM 位於 FheUint64）");
    println!("明文總和（編碼整數）= {encoded_sum}");
    println!("明文總和（°C）      = {celsius_sum:.2}");
    println!("加總密文已寫入 {}", out.display());
    Ok(())
}
