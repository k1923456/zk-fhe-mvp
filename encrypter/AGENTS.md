# Encrypter agent notes

在此 crate 修改程式、CLI、FHE 流程或 README 時遵守下列約定。細節工作流見 [SKILL.md](SKILL.md)，使用方式見 [README.md](README.md)。

## 模組

| 檔案 | 職責 |
| --- | --- |
| `src/main.rs` | 只宣告 module 並呼叫 `command::run()` |
| `src/command.rs` | clap 參數、`-out` / `-avg` 正規化、指令分派 |
| `src/encrypt.rs` | 逐筆加密、`batch`、編碼與密文 I/O |
| `src/decrypt.rs` | `decode`（逐筆與 batch） |
| `src/simulation.rs` | `genkey`、`genCSV` |
| `src/arithmetic/sum.rs` | 同態 `sum` |
| `src/arithmetic/avg.rs` | 同態 `avg` |
| `src/arithmetic/var.rs` | 同態 `var` |
| `src/arithmetic/mod.rs` | 展開密文為 `FheUint64`、共用加總 |

不要把 CLI 解析塞回 `main.rs`，也不要把 FHE 運算塞進 `command.rs`。

## 型別（不可退回舊設計）

- 單筆溫度明文編碼：`u16`
- 單筆密文：`CompressedFheUint16`（不要用 `FheUint64` 存單筆溫度）
- 批次密文：`CompactCiphertextList`（`push_with_num_bits(..., 16)` + `build_packed`）
- 加總／平均／變異數結果：只維持在 `FheUint64`

```text
CompressedFheUint16 → decompress → FheUint16 → cast → FheUint64 → SUM
CompactCiphertextList → server expand → FheUint16 → cast → FheUint64 → SUM
AVG = SUM / N（FheUint64 整數除法）
VAR = sum((x_i − avg)²) / N（差值用 FheInt64，結果回 FheUint64）
```

## 溫度編碼

```text
encoded = round(celsius × 100) + 5000
下限 -50.00°C（encoded = 0）
上限 605.35°C（encoded = 65535）
```

超出範圍必須拒絕。README 若改編碼或型別，必須同步更新上下限與 SUM 架構說明。

## CLI

- 預設無子命令：`-f` / `-k` / `-o` 逐筆加密
- 子命令：`genkey`、`genCSV`、`batch`、`decode`、`sum`、`avg`、`var`
- 同時支援 `-out`、`--out`、`-o`，以及 `var` 的 `-avg`（`command.rs` 的 `normalize_args`）
- `avg` 預設輸出 `./avg.csv`；`var` 預設輸出 `./var.csv`，且必須給 `-avg`
- 錯誤訊息與 README 使用繁體中文
- 密文與 key 用 `safe_serialize` + hex

## 編譯與測試

- 一律 `cargo build --release` / `cargo test --release`（debug 的 TFHE 極慢）
- Rust ≥ 1.91.1，`tfhe` ≥ 1.6.3、`features = ["integer"]`
- 改動加解密或 arithmetic 後，至少跑單元測試，並用小 CSV 驗證 encode → decode 與逐筆/batch sum／avg 明文一致
- 不要把 `fhe_key` 或大型密文 CSV 當成必要提交內容
