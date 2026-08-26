#!/usr/bin/env bash
# 將 encrypter 逐筆加密 CSV（timestamp,cipher）POST 到 integration_service。
set -euo pipefail

usage() {
  cat <<EOF >&2
用法: $0 <csv路徑> [API_BASE_URL]

將 CSV 中的 timestamp / cipher 轉成 JSON array，以 curl POST 到
  {API_BASE_URL}/v1/records
單次最多 100 筆（與 API 上限相同）；超過會自動分批。

參數:
  csv路徑        encrypter 逐筆輸出（表頭須含 timestamp,cipher）
  API_BASE_URL   預設 http://localhost:8080，或環境變數 INTEGRATION_API_URL

範例:
  $0 ../encrypter/out_10.csv
  $0 ../encrypter/out_10.csv http://127.0.0.1:8080
EOF
  exit 2
}

if [[ $# -lt 1 || "${1:-}" == "-h" || "${1:-}" == "--help" ]]; then
  usage
fi

CSV_PATH="$1"
BASE_URL="${2:-${INTEGRATION_API_URL:-http://localhost:8080}}"
BASE_URL="${BASE_URL%/}"
ENDPOINT="${BASE_URL}/v1/records"
BATCH_SIZE="${BATCH_SIZE:-100}"

if [[ ! -f "$CSV_PATH" ]]; then
  echo "找不到 CSV：$CSV_PATH" >&2
  exit 1
fi

for cmd in curl python3; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "需要安裝 $cmd" >&2
    exit 1
  fi
done

WORKDIR="$(mktemp -d "${TMPDIR:-/tmp}/post-csv.XXXXXX")"
trap 'rm -rf "$WORKDIR"' EXIT

python3 - "$CSV_PATH" "$BATCH_SIZE" "$WORKDIR" <<'PY'
import csv
import json
import sys
from pathlib import Path

csv_path, batch_size_raw, out_dir = sys.argv[1], int(sys.argv[2]), Path(sys.argv[3])
if batch_size_raw <= 0:
    raise SystemExit("BATCH_SIZE 必須是正整數")

with open(csv_path, newline="") as handle:
    reader = csv.DictReader(handle)
    if reader.fieldnames is None:
        raise SystemExit("CSV 沒有表頭")
    headers = [name.strip() for name in reader.fieldnames]
    if "timestamps" in headers and "timestamp" not in headers:
        raise SystemExit("這是 batch CSV（timestamps），請改用逐筆 timestamp,cipher 輸出")
    if "timestamp" not in headers or "cipher" not in headers:
        raise SystemExit("CSV 表頭必須包含 timestamp 與 cipher")

    batch = []
    total = 0
    files = 0
    for row_number, row in enumerate(reader, start=2):
        timestamp = (row.get("timestamp") or "").strip()
        cipher = (row.get("cipher") or "").strip()
        if not timestamp or not cipher:
            raise SystemExit("第 {} 列 timestamp 或 cipher 為空".format(row_number))
        batch.append(dict(timestamp=timestamp, cipher=cipher))
        if len(batch) == batch_size_raw:
            files += 1
            (out_dir / "{:04d}.json".format(files)).write_text(
                json.dumps(batch, separators=(",", ":")),
                encoding="utf-8",
            )
            total += len(batch)
            batch = []
    if batch:
        files += 1
        (out_dir / "{:04d}.json".format(files)).write_text(
            json.dumps(batch, separators=(",", ":")),
            encoding="utf-8",
        )
        total += len(batch)

if total == 0:
    raise SystemExit("CSV 沒有資料列")
(out_dir / "meta.txt").write_text("{} {}\n".format(total, files), encoding="utf-8")
PY

read -r TOTAL FILES < "$WORKDIR/meta.txt"

echo "目標：$ENDPOINT"
echo "CSV ：$CSV_PATH"
echo "共 ${TOTAL} 筆，分 ${FILES} 批"

batch_index=0
for payload in "$WORKDIR"/*.json; do
  batch_index=$((batch_index + 1))
  echo "送出第 ${batch_index}/${FILES} 批..."
  response="$(mktemp "${WORKDIR}/resp.XXXXXX")"
  http_code="$(
    curl -sS -o "$response" -w '%{http_code}' \
      -X POST "$ENDPOINT" \
      -H 'content-type: application/json' \
      --data-binary "@${payload}"
  )"
  cat "$response"
  echo
  if [[ "$http_code" != "201" ]]; then
    echo "第 ${batch_index} 批失敗：HTTP ${http_code}" >&2
    exit 1
  fi
done

echo "完成：已送出 ${TOTAL} 筆"
