# Encrypter

使用 [TFHE-rs](https://github.com/zama-ai/tfhe-rs) 的命令列工具，可產生 FHE 金鑰、產生測試用溫度 CSV，以及將 CSV 中的溫度欄位加密、批次加密、解密與同態加總。

## 溫度編碼與型別

溫度以 **centi-degree + offset** 編碼成 **u16**，再以 **`CompressedFheUint16`** 加密（不再使用 `FheUint64` 儲存單筆溫度）：

```text
encoded = round(celsius × 100) + 5000
```

例如 `2.10°C` → `5210`。

| 項目 | 數值 |
| --- | --- |
| 編碼型別 | `u16`（0..=65535） |
| 密文型別 | `CompressedFheUint16` |
| **下限溫度** | **-50.00°C**（encoded = 0） |
| **上限溫度** | **605.35°C**（encoded = 65535） |

超出上下限會拒絕加密。加上固定 offset 是為了讓同態加密走無號整數，避免處理帶號整數。

## 同態加總架構

單筆溫度密文較窄（16-bit），加總時先升到 64-bit，避免多筆相加溢位。`SUM` **只維持在 64-bit 空間**（`FheUint64`）：

```text
逐筆加密：
CompressedFheUint16
        ↓ decompress
FheUint16
        ↓ cast
FheUint64
        ↓
SUM / AVG / VAR（皆為 FheUint64）

批次加密：
CompactCiphertextList
        ↓ server expand
FheUint16
        ↓ cast
FheUint64
        ↓
SUM / AVG / VAR（皆為 FheUint64）

AVG = SUM / N
VAR = sum((x_i − avg)²) / N
```

因為每筆編碼都加了 `5000` offset，印出攝氏總和時會扣回 `5000 × 筆數`：

```text
celsius_sum = (encoded_sum - 5000 × N) / 100
```

## 環境需求

- Rust **1.91.1** 以上（TFHE-rs 1.6.3 的最低版本）
- 建議使用 release 編譯；debug build 的 FHE 運算會非常慢

```bash
rustup update stable
rustc --version
```

## 編譯

在 `encrypter` 目錄下執行：

```bash
cd encrypter
cargo build --release
```

第一次編譯 TFHE-rs 會花較多時間。編譯完成後，可執行檔位於：

```text
./target/release/encrypter
```

可將該檔案複製到工作目錄後直接執行：

```bash
cp ./target/release/encrypter ./encrypter
./encrypter --help
```

## 使用方式

### 1. 產生 FHE key

```bash
./encrypter genkey
./encrypter genkey -out ./fhe_key
```

- 預設輸出路徑：`./fhe_key`
- 檔案內容為 hex 編碼的 TFHE `ClientKey` 字串
- 此金鑰可加密，也可解密，請勿公開外流
- `batch` 會由此 key 衍生 `CompactPublicKey`；`sum` / batch `decode` 會衍生 `ServerKey`

### 2. 產生測試 CSV

```bash
./encrypter genCSV -n 100
./encrypter genCSV -n 100 -out ./records.csv
```

- `-n` 為必填，表示產生筆數
- 預設輸出路徑：`./records.csv`
- 欄位：
  - `timestamp`：UNIX 秒（BIGINT）
  - `temperature`：攝氏溫度（double，兩位小數）
- 時間戳從執行當下開始，每筆間隔 60 秒
- 溫度隨機落在約 `1.50°C` ~ `6.50°C`（模擬冷鏈常見區間，落在 u16 編碼範圍內）

產生的 CSV 範例：

```csv
timestamp,temperature
1785715200,2.10
1785715260,3.45
```

### 3. 逐筆加密（CompressedFheUint16）

```bash
./encrypter -f ./records.csv -k ./fhe_key -out ./encrypted.csv
```

- `-f`：輸入 CSV，必須含 `timestamp`、`temperature` 兩欄
- `-k`：`genkey` 產生的 key 檔案
- `--out` / `-o`：輸出 CSV 路徑（必填）

輸出 CSV 欄位：

- `timestamp`：原 BIGINT 時間戳
- `cipher`：`CompressedFheUint16` 的 hex byte string

### 4. 批次加密（CompactCiphertextList）

```bash
./encrypter batch -f ./records.csv -b 100 -k ./fhe_key -o ./batched.csv
```

`-b` 表示每個 `CompactCiphertextList` 打包的筆數。流程：

```text
temperature[0]
temperature[1]
temperature[2]
...
temperature[b-1]
       ↓  push_with_num_bits(..., 16)
CompactCiphertextList（build_packed）
       ↓
一次 serialize（hex）
```

輸出 CSV：

```csv
count,timestamps,cipher
4,1785715200;1785715260;1785715320;1785715380,<CompactCiphertextList hex>
```

最後一批若不足 `-b` 筆，仍會打包成一個 list。`sum` 與 `decode` 會在 server 端 `expand` 還原成 `FheUint16`。

### 5. 解密 CSV 密文

```bash
./encrypter decode -f ./encrypted.csv -o ./decoded.csv
./encrypter decode -f ./encrypted.csv -k ./fhe_key -o ./decoded.csv
./encrypter decode -f ./batched.csv -k ./fhe_key -o ./decoded.csv
```

- `-f`：逐筆加密 CSV（`timestamp` / `cipher`）或 batch CSV（`count` / `timestamps` / `cipher`）
- `-k`：預設 `./fhe_key`
- `-o` / `-out`：解密結果輸出路徑（必填）

輸出與原始明文相同：`timestamp`（BIGINT）、`temperature`（double，兩位小數）。

### 6. 同態加總

```bash
./encrypter sum -f ./encrypted.csv -k ./fhe_key -o ./sum.csv
./encrypter sum -f ./batched.csv -k ./fhe_key -o ./sum.csv
```

- 支援逐筆 `CompressedFheUint16` 與 batch `CompactCiphertextList`
- 加總結果為 **`FheUint64`** 密文
- `-k` 必填（需衍生 server key 才能 decompress / expand / cast / add）

輸出檔只含一列加總密文：

```csv
cipher
a1b2c3d4...
```

同時在終端機印出明文總和：

```text
明文總和（編碼整數）= 41680
明文總和（°C）      = 16.80
```

### 7. 同態平均

參數與 `sum` 相同，預設輸出 `./avg.csv`：

```bash
./encrypter avg -f ./encrypted.csv -k ./fhe_key
./encrypter avg -f ./encrypted.csv -k ./fhe_key -o ./avg.csv
./encrypter avg -f ./batched.csv -k ./fhe_key -o ./avg.csv
```

- 先同態加總，再在 `FheUint64` 上做整數除法 `SUM / N`
- 輸出仍是加密的 `FheUint64`（`cipher` 欄）
- 明文攝氏平均：`(encoded_avg - 5000) / 100`

### 8. 同態變異數

```bash
./encrypter var -f ./encrypted.csv -k ./fhe_key -avg ./avg.csv
./encrypter var -f ./out.csv -k ./fhe_key -avg ./avg.csv -o ./var.csv
```

- `-f`：原始溫度密文（逐筆 `out.csv` 或 batch CSV）
- `-avg`：`avg` 指令產出的平均密文 CSV（必填）
- `-o`：預設 `./var.csv`

計算母體變異數（編碼空間）：

```text
VAR = sum((x_i − avg)²) / N
```

差值在 `FheInt64` 上計算（避免 unsigned underflow），平方後再回到 `FheUint64`。因為 `encoded = 100 × °C + 5000`，攝氏變異數為：

```text
var_celsius = encoded_var / 10000
```

完整流程：

```bash
./encrypter genkey -out ./fhe_key
./encrypter genCSV -n 8 -out ./records.csv
./encrypter -f ./records.csv -k ./fhe_key -out ./encrypted.csv
./encrypter batch -f ./records.csv -b 4 -k ./fhe_key -o ./batched.csv
./encrypter decode -f ./encrypted.csv -o ./decoded.csv
./encrypter sum -f ./encrypted.csv -k ./fhe_key -o ./sum.csv
./encrypter avg -f ./encrypted.csv -k ./fhe_key -o ./avg.csv
./encrypter var -f ./encrypted.csv -k ./fhe_key -avg ./avg.csv -o ./var.csv
```

## 參數對照

| 指令 | 參數 | 預設值 | 說明 |
| --- | --- | --- | --- |
| `genkey` | `-out` / `--out` / `-o` | `./fhe_key` | key 輸出路徑 |
| `genCSV` | `-n` | （必填） | 產生筆數 |
| `genCSV` | `-out` / `--out` / `-o` | `./records.csv` | CSV 輸出路徑 |
| 加密模式 | `-f` / `--file` | （必填） | 輸入 CSV |
| 加密模式 | `-k` / `--key` | （必填） | key 檔案路徑 |
| 加密模式 | `-out` / `--out` / `-o` | （必填） | 加密結果輸出路徑 |
| `batch` | `-f` / `--file` | （必填） | 輸入 CSV |
| `batch` | `-b` | （必填） | 每批打包筆數 |
| `batch` | `-k` / `--key` | （必填） | key 檔案路徑 |
| `batch` | `-out` / `--out` / `-o` | （必填） | 批次加密輸出路徑 |
| `decode` | `-f` / `--file` | （必填） | 輸入加密 CSV |
| `decode` | `-k` / `--key` | `./fhe_key` | key 檔案路徑 |
| `decode` | `-out` / `--out` / `-o` | （必填） | 解密結果輸出路徑 |
| `sum` | `-f` / `--file` | （必填） | 輸入加密 CSV（逐筆或 batch） |
| `sum` | `-k` / `--key` | （必填） | key 檔案路徑 |
| `sum` | `-out` / `--out` / `-o` | （必填） | 加總密文輸出路徑 |
| `avg` | `-f` / `--file` | （必填） | 輸入加密 CSV（逐筆或 batch） |
| `avg` | `-k` / `--key` | （必填） | key 檔案路徑 |
| `avg` | `-out` / `--out` / `-o` | `./avg.csv` | 平均密文輸出路徑 |
| `var` | `-f` / `--file` | （必填） | 輸入加密 CSV（逐筆或 batch） |
| `var` | `-k` / `--key` | （必填） | key 檔案路徑 |
| `var` | `-avg` / `--avg` | （必填） | `avg` 產出的平均密文 CSV |
| `var` | `-out` / `--out` / `-o` | `./var.csv` | 變異數密文輸出路徑 |

## 注意事項

- 請使用 `cargo build --release` 或 `cargo run --release`。FHE 金鑰產生與加密在 debug 模式下會明顯變慢。
- 舊版以 `FheUint64` 產出的密文與目前 `CompressedFheUint16` / `CompactCiphertextList` 格式不相容，需重新加密。
- 此工具是研究／MVP 用途，金鑰管理、密文格式與參數尚未針對生產環境審計。
