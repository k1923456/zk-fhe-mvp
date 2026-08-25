use anyhow::{Result, ensure};
use std::path::Path;
use tfhe::prelude::*;
use tfhe::{FheInt64, FheUint64};

use crate::arithmetic::for_each_encoded_u64;
use crate::encrypt::{
    enable_server_key, load_client_key, load_encrypted_csv, load_fhe_u64_csv, write_fhe_u64_csv,
};

/// 母體變異數：sum((x_i - avg)²) / N，在編碼空間（centi-degree）計算後再換算 °C²。
pub fn var_csv(file: &Path, key_path: &Path, avg_path: &Path, out: &Path) -> Result<()> {
    let client_key = load_client_key(key_path)?;
    let input = load_encrypted_csv(file)?;
    let avg = load_fhe_u64_csv(avg_path)?;
    enable_server_key(&client_key);

    let avg_int: FheInt64 = avg.cast_into();
    let mut sum_sq: Option<FheUint64> = None;
    let count = for_each_encoded_u64(input, |value| {
        let value_int: FheInt64 = value.cast_into();
        let diff = value_int - &avg_int;
        let square = &diff * &diff;
        let square_u64: FheUint64 = square.cast_into();
        sum_sq = Some(match sum_sq.take() {
            Some(acc) => acc + square_u64,
            None => square_u64,
        });
        Ok(())
    })?;
    ensure!(count > 0, "沒有可計算變異數的密文");

    let variance = sum_sq.ok_or_else(|| anyhow::anyhow!("沒有可累計的平方差"))? / count as u64;
    write_fhe_u64_csv(out, &variance)?;

    let encoded_var: u64 = variance.decrypt(&client_key);
    let celsius_var = encoded_var as f64 / 10_000.0;

    println!("同態變異數完成：{count} 筆（VAR 位於 FheUint64）");
    println!("明文變異數（編碼空間）= {encoded_var}");
    println!("明文變異數（°C²）    = {celsius_var:.4}");
    println!("變異數密文已寫入 {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encrypt::encode_temperature;
    use tfhe::{ConfigBuilder, generate_keys, set_server_key};

    #[test]
    fn encoded_variance_matches_plaintext() {
        let config = ConfigBuilder::default().build();
        let (client_key, server_key) = generate_keys(config);
        set_server_key(server_key);

        let left = u64::from(encode_temperature(2.10).unwrap());
        let right = u64::from(encode_temperature(3.45).unwrap());
        let avg = (left + right) / 2;
        let expected = {
            let d0 = left as i64 - avg as i64;
            let d1 = right as i64 - avg as i64;
            ((d0 * d0 + d1 * d1) as u64) / 2
        };

        let enc_left = FheUint64::try_encrypt(left, &client_key).unwrap();
        let enc_right = FheUint64::try_encrypt(right, &client_key).unwrap();
        let enc_avg = FheUint64::try_encrypt(avg, &client_key).unwrap();
        let avg_int: FheInt64 = enc_avg.cast_into();

        let sq = |value: FheUint64| {
            let value_int: FheInt64 = value.cast_into();
            let diff = value_int - &avg_int;
            let square = &diff * &diff;
            let square_u64: FheUint64 = square.cast_into();
            square_u64
        };

        let variance = (sq(enc_left) + sq(enc_right)) / 2u64;
        let decrypted: u64 = variance.decrypt(&client_key);
        assert_eq!(decrypted, expected);
    }
}
