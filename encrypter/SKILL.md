---
name: encrypter
description: >-
  Implements and modifies the zk-fhe-mvp encrypter crate (TFHE-rs CLI for
  temperature keygen, CSV, CompressedFheUint16 encrypt, CompactCiphertextList
  batch, decode, and FheUint64 homomorphic sum/avg/var). Use when working in
  encrypter/, editing genkey/genCSV/batch/decode/sum/avg/var, or changing TFHE
  temperature encoding.
---

# Encrypter

修改 `encrypter` 前先讀 [AGENTS.md](AGENTS.md) 與 [README.md](README.md)。回覆使用繁體中文。

## 何時套用

- 使用者提到 `encrypter`、`genkey`、`genCSV`、`batch`、`decode`、`sum`、`avg`、`var`
- 改 TFHE 溫度密文、`CompressedFheUint16`、`CompactCiphertextList`、同態統計
- 調整 CLI 旗標或 CSV 欄位

## 工作流程

1. 確認需求落在哪個模組：`command.rs`（CLI）、`simulation.rs`（genkey/genCSV）、`encrypt.rs`（加密/batch）、`decrypt.rs`（decode）、`arithmetic/`（sum/avg/var）。
2. 單筆溫度維持 `u16` + `CompressedFheUint16`。禁止改回用 `FheUint64` 存單筆溫度。
3. 統計必須走：

   ```text
   CompressedFheUint16 → decompress → FheUint16 → cast → FheUint64 → SUM
   CompactCiphertextList → server expand → FheUint16 → cast → FheUint64 → SUM
   AVG = SUM / N
   VAR = sum((x_i − avg)²) / N
   ```

   結果只留在 64-bit。攝氏總和：`(encoded_sum - 5000 × N) / 100`；攝氏平均：`(encoded_avg - 5000) / 100`；攝氏變異數：`encoded_var / 10000`。
4. `batch -b N`：每 N 筆 `push_with_num_bits(encoded, 16)`，`build_packed()` 後一次 serialize。最後一批可不足 N 筆。`sum` / `avg` / `var` / `decode` 都要能吃 batch CSV。
5. `var` 必須吃 `-f` 原始密文與 `-avg` 平均密文（`avg` 的輸出）。
6. 編碼：`encoded = round(celsius × 100) + 5000`。下限 **-50.00°C**，上限 **605.35°C**。改編碼時同步 README。
7. CLI 保持 `-out`（正規化成 `--out`）與 `-o`；`var` 的 `-avg` 正規化成 `--avg`。
8. Key / 密文：`tfhe::safe_serialization` + hex。
9. 驗證：`cargo test --release`。行為變更再用小 CSV 跑 encode/decode，以及逐筆與 batch 的 sum／avg 明文是否相同。
10. 編譯用 `--release`。不要提交 `fhe_key` 或大型密文檔。

## CSV 契約

| 模式 | 表頭 |
| --- | --- |
| 明文 / decode 輸出 | `timestamp,temperature` |
| 逐筆加密 | `timestamp,cipher` |
| batch | `count,timestamps,cipher`（timestamps 以 `;` 分隔） |
| sum / avg / var 輸出 | `cipher`（`FheUint64` hex） |

用 `timestamps`（複數）判斷 batch；`timestamp`（單數）判斷逐筆。

## 常見指令

```bash
cargo build --release
./target/release/encrypter genkey -out ./fhe_key
./target/release/encrypter genCSV -n 8 -out ./records.csv
./target/release/encrypter -f ./records.csv -k ./fhe_key -out ./encrypted.csv
./target/release/encrypter batch -f ./records.csv -b 4 -k ./fhe_key -o ./batched.csv
./target/release/encrypter decode -f ./encrypted.csv -k ./fhe_key -o ./decoded.csv
./target/release/encrypter sum -f ./batched.csv -k ./fhe_key -o ./sum.csv
./target/release/encrypter avg -f ./encrypted.csv -k ./fhe_key -o ./avg.csv
./target/release/encrypter var -f ./encrypted.csv -k ./fhe_key -avg ./avg.csv -o ./var.csv
```
