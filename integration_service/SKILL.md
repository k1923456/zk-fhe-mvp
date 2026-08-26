---
name: integration-service
description: >-
  Implements and modifies the zk-fhe-mvp integration_service crate (Axum POST
  ingest, PostgreSQL raw_data/calculation_jobs/calculation_results, and TFHE
  worker sum/avg/var). Use when working in integration_service/, editing the
  ingest API, job lease worker, Dockerfiles, or docker-compose.
---

# Integration Service

修改 `integration_service` 前先讀 [AGENTS.md](AGENTS.md) 與 [README.md](README.md)。回覆使用繁體中文。

## 何時套用

- 使用者提到 `integration_service`、ingest API、`raw_data`、`calculation_jobs`、`calculation_results`
- 改 Axum POST、PostgreSQL schema、worker 租約或同態 sum/avg/var
- 調整 `Dockerfile.api`、`Dockerfile.worker`、`docker-compose.yaml`

## 工作流程

1. 確認落點：`service/http.rs`（路由）、`service/ingest.rs`（寫入）、`repository/`（SQL／租約）、`service/calculator.rs`（FHE）、`db/migrations/`（schema）。
2. POST `/v1/records` 只吃 JSON array，最多 100 筆。欄位對齊 encrypter 逐筆輸出：`timestamp` + `cipher` hex。
   GET `/v1/results` 用同一把 client key 解密 `calculation_results`，回傳 JSON object array（攝氏 sum/avg/var）。
3. `timestamp` → `raw_data.recorded_at`（`TIMESTAMPTZ`）。`cipher` hex → `raw_data.value`（`BYTEA`）。同一交易插入 `calculation_jobs`（`pending`）。
4. Worker 用 `SKIP LOCKED` 一次租 **剛好 10 筆**；不足則 rollback 等待。FHE 不在開啟的 DB transaction 內執行。
5. 統計必須與 encrypter 一致：

   ```text
   CompressedFheUint16 → decompress → FheUint16 → cast → FheUint64 → SUM
   AVG = SUM / N
   VAR = sum((x_i − avg)²) / N
   ```

   結果只存 `FheUint64` 的 `safe_serialize` 位元組。
6. `docker compose up` 要能起 postgres + api + worker。API 與 Worker 映像都編譯 `--features fhe`；API 也要掛載 `fhe_key` 才能解密 GET `/v1/results`。
7. 驗證：`cargo test --release --no-default-features`；改 FHE 再跑 `cargo test --release`。本機 ingest 用 `./scripts/test_post_csv.sh <逐筆CSV>` POST 到 `/v1/records`。
8. 不要提交 `fhe_key`。Compose 預設掛載 `../encrypter/fhe_key`，該檔必須事先存在。
