# Integration Service agent notes

在此 crate 修改 API、Worker、schema 或文件時遵守下列約定。細節工作流見 [SKILL.md](SKILL.md)，使用方式見 [README.md](README.md)。

## 模組

| 路徑 | 職責 |
| --- | --- |
| `src/lib.rs` | 函式庫入口 |
| `src/config.rs` | 環境變數 |
| `src/domain/` | JSON schema、job 狀態、錯誤 |
| `src/db/` | 連線池、sqlx migrations |
| `src/repository/` | PostgreSQL 存取與 job 租約 |
| `src/service/http.rs` | Axum router |
| `src/service/ingest.rs` | POST 寫入 raw_data + jobs |
| `src/service/calculator.rs` | 同態 sum/avg/var、FheUint64 解密 |
| `src/service/results.rs` | GET 解密 calculation_results |
| `src/service/worker.rs` | 輪詢、租約、寫入 results |
| `bins/api/main.rs` | API 行程 |
| `bins/worker/main.rs` | Worker 行程（`current_thread`，配合 TFHE server key） |
| `scripts/test_post_csv.sh` | 把逐筆 CSV 的 timestamp/cipher 用 curl POST 到 API |

不要把 SQL 或 FHE 塞進 `bins/*/main.rs`。

## 契約（不可退回）

- POST `/v1/records` 吃 JSON **array**，最多 **100** 筆
- GET `/v1/results` 回傳解密後的 `calculation_results` JSON **object array**
- 單筆 `{ "timestamp": "...", "cipher": "..." }`，對齊 encrypter 逐筆 `timestamp,cipher`
- `timestamp` 存 `TIMESTAMPTZ`（欄位名 `recorded_at`）
- `cipher` hex 解碼後存 `BYTEA`（欄位名 `value`）
- Worker **一次剛好 10 筆**；不足 10 筆不計算
- 統計密文存 `BYTEA` 的 `FheUint64`（與目前 encrypter 相同），不是 hex TEXT
- job 用 `FOR UPDATE SKIP LOCKED` + `lease_until`，不要長時間佔著 DB transaction 做 FHE

```text
CompressedFheUint16 → decompress → FheUint16 → cast → FheUint64 → SUM
AVG = SUM / N
VAR = sum((x_i − avg)²) / N
```

## 功能開關

- 預設 feature `fhe`：編譯 worker、API 解密與同態測試
- API 與 Worker Docker 映像都編譯 `--features fhe`（GET `/v1/results` 需要 client key）

## 編譯與測試

- 一律 `cargo build --release` / `cargo test --release`（有 FHE 時）
- 純 API／domain：`cargo test --release --no-default-features`
- 錯誤訊息與 README 使用繁體中文
- 不要把 `fhe_key` 或大型密文提交進 git
