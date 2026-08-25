use anyhow::{Result, ensure};
use std::path::Path;
use tfhe::prelude::*;

use crate::arithmetic::accumulate_sum;
use crate::encrypt::{
    TEMP_OFFSET_CENTI_C, enable_server_key, load_client_key, load_encrypted_csv, write_fhe_u64_csv,
};

pub fn avg_csv(file: &Path, key_path: &Path, out: &Path) -> Result<()> {
    let client_key = load_client_key(key_path)?;
    let input = load_encrypted_csv(file)?;
    enable_server_key(&client_key);

    let (summed, count) = accumulate_sum(input)?;
    ensure!(count > 0, "沒有可平均的密文");
    let average = summed / count as u64;
    write_fhe_u64_csv(out, &average)?;

    let encoded_avg: u64 = average.decrypt(&client_key);
    let celsius_avg = (encoded_avg as f64 - TEMP_OFFSET_CENTI_C as f64) / 100.0;

    println!("同態平均完成：{count} 筆（AVG 位於 FheUint64，整數除法）");
    println!("明文平均（編碼整數）= {encoded_avg}");
    println!("明文平均（°C）      = {celsius_avg:.2}");
    println!("平均密文已寫入 {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encrypt::encode_temperature;
    use tfhe::{ConfigBuilder, FheUint64, generate_keys, set_server_key};

    #[test]
    fn encoded_avg_uses_integer_division() {
        let config = ConfigBuilder::default().build();
        let (client_key, server_key) = generate_keys(config);
        set_server_key(server_key);

        let left = encode_temperature(2.10).unwrap();
        let right = encode_temperature(3.45).unwrap();
        let sum = u64::from(left) + u64::from(right);
        let expected = sum / 2;

        let encrypted_sum = FheUint64::try_encrypt(sum, &client_key).unwrap();
        let encrypted_avg = encrypted_sum / 2u64;
        let decrypted: u64 = encrypted_avg.decrypt(&client_key);
        assert_eq!(decrypted, expected);
    }
}
