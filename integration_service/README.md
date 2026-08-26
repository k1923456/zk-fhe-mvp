# Integration Service

用 **Rust Axum** 接收 `encrypter` 逐筆加密 CSV 對應的 JSON，寫入 **PostgreSQL**；**Worker** 以租約每次撈 10 筆密文，做與 encrypter 相同的同態 **sum / avg / var**，再把密文結果寫回資料庫。

```text
                    PostgreSQL
                         ▲
              ┌──────────┴──────────┐
              │                     │
         Rust Axum             Rust Worker
          Web API              Calculator
              │                     │
         接收新資料            批次取資料
         寫入 DB               長時間計算
                               更新結果
```

本機只要準備好與加密時相同的 `fhe_key`，即可：

```bash
cd integration_service
docker compose up --build
```

## 環境需求

- Rust **1.91.1** 以上（與 encrypter / TFHE-rs 1.6.3 相同）
- Docker Compose（一鍵啟動 API、Worker、PostgreSQL）
- 與密文對應的 FHE client key（預設讀 `../encrypter/fhe_key`）

Worker 與 encrypter 一樣請用 **release** 編譯；debug 的 TFHE 極慢。

## 資料表

### `raw_data`

| 欄位 | 型別 | 說明 |
| --- | --- | --- |
| `id` | `BIGSERIAL` | 主鍵 |
| `recorded_at` | `TIMESTAMPTZ` | JSON `timestamp`（encrypter 的 BIGINT unix 秒） |
| `value` | `BYTEA` | JSON `cipher` hex 解碼後的 `CompressedFheUint16` |
| `created_at` | `TIMESTAMPTZ` | 寫入時間 |

`recorded_at` 是為了保留感測時間，並填入結果表的 `start_timestamp` / `end_timestamp`。`cipher` 不存 TEXT hex，改存 `BYTEA` 以減少空間與 I/O。

### `calculation_jobs`

| 欄位 | 型別 | 說明 |
| --- | --- | --- |
| `id` | `BIGSERIAL` | 主鍵 |
| `raw_data_id` | `BIGINT` | 對應 `raw_data.id`（一列一 job） |
| `status` | `TEXT` | `pending` / `leased` / `succeeded` / `failed` |
| `attempts` | `INTEGER` | 租用次數 |
| `locked_by` | `TEXT` | worker 識別 |
| `lease_until` | `TIMESTAMPTZ` | 租約到期；過期可被其他 worker 回收 |
| `created_at` | `TIMESTAMPTZ` | |
| `started_at` | `TIMESTAMPTZ` | 首次租用時間 |
| `finished_at` | `TIMESTAMPTZ` | 成功或放棄時間 |

### `calculation_results`

| 欄位 | 型別 | 說明 |
| --- | --- | --- |
| `id` | `BIGSERIAL` | 主鍵 |
| `sum` | `BYTEA` | `FheUint64` 同態總和 |
| `average` | `BYTEA` | `FheUint64` 同態平均（整數除法 `SUM / 10`） |
| `variance` | `BYTEA` | `FheUint64` 同態變異數 |
| `start_timestamp` | `TIMESTAMPTZ` | 本批 10 筆中最早的 `recorded_at` |
| `end_timestamp` | `TIMESTAMPTZ` | 本批 10 筆中最晚的 `recorded_at` |
| `created_at` | `TIMESTAMPTZ` | |

統計流程與 encrypter 相同：

```text
CompressedFheUint16 → decompress → FheUint16 → cast → FheUint64 → SUM
AVG = SUM / N
VAR = sum((x_i − avg)²) / N   （差值在 FheInt64）
```

## API

| 方法 | 路徑 | 說明 |
| --- | --- | --- |
| `GET` | `/health` | 連線檢查（含 PostgreSQL） |
| `POST` | `/v1/records` | 寫入 JSON array，最多 **100** 筆 |
| `GET` | `/v1/results` | 列出解密後的 `calculation_results`（JSON object array） |

Request body 對齊 encrypter 逐筆輸出 `timestamp,cipher`：

```json
[
  {"timestamp": "1787675762", "cipher": "03000000..."},
  {"timestamp": 1787675822, "cipher": "03000000..."}
]
```

- `timestamp`：unix 秒（字串或數字），也接受 RFC3339
- `cipher`：`CompressedFheUint16` 的 hex（與 `out_10.csv` 相同）

成功 `201`：

```json
{"inserted": 2, "raw_data_ids": [1, 2]}
```

超過 100 筆、空陣列、或 hex 不合法會回 `400`。

### GET `/v1/results`

用與 Worker 相同的 `fhe_key` 解密表中的 `FheUint64` 密文，換算成攝氏後回傳 **JSON object array**：

```json
[
  {
    "id": 1,
    "count": 10,
    "sum": 39.4,
    "average": 3.94,
    "variance": 2.0236,
    "start_timestamp": "2026-08-26T04:36:02Z",
    "end_timestamp": "2026-08-26T04:45:02Z",
    "created_at": "2026-08-26T05:22:11.123456Z"
  }
]
```

換算與 encrypter 相同：`sum = (encoded_sum - 5000 × N) / 100`，`average = (encoded_avg - 5000) / 100`，`variance = encoded_var / 10000`。尚無結果時回 `[]`。

```bash
curl -sS http://localhost:8080/v1/results
```

從 encrypter 逐筆 CSV 測試 POST：

```bash
./scripts/test_post_csv.sh ../encrypter/out_10.csv
./scripts/test_post_csv.sh ../encrypter/out_10.csv http://127.0.0.1:8080
```

腳本會讀 `timestamp` / `cipher`，每批最多 100 筆以 curl POST 到 `/v1/records`。

Worker 會等到累積 **剛好 10 筆** `pending` job 才計算一筆 `calculation_results`。少於 10 筆會繼續等待。

## Docker Compose

預設掛載 `../encrypter/fhe_key`。**請先確認該檔存在**（若路徑不存在，Docker 會建成目錄，worker 會無法讀 key）：

```bash
cd ../encrypter
cargo build --release
./target/release/encrypter genkey -out ./fhe_key
# 或沿用已用來加密 out_10.csv 的同一把 key
cd ../integration_service
docker compose up --build -d
```

自訂 key 路徑：

```bash
FHE_KEY_FILE=/absolute/path/to/fhe_key docker compose up --build -d
```

服務：

| 服務 | 位址 |
| --- | --- |
| API | http://localhost:8080 |
| PostgreSQL | localhost:5432（`fhe` / `fhe` / `fhe`） |

第一次 build worker 會編譯 TFHE-rs，可能要數分鐘。`api` 與 `worker` 映像會並行編譯；Cargo registry cache 已設 `sharing=locked`，避免同時解壓同一個 crate。

## 本機不靠 Docker 跑 API / Worker

```bash
# 另開 postgres 後
export DATABASE_URL=postgres://fhe:fhe@localhost:5432/fhe
export FHE_KEY_PATH=../encrypter/fhe_key
cargo run --release --bin api --no-default-features
cargo run --release --bin worker
```

## 編譯與測試

```bash
cargo fmt
cargo test --release --no-default-features   # domain / API 相關，不含 TFHE
cargo test --release                         # 含 worker 同態單元測試（較慢）
```
