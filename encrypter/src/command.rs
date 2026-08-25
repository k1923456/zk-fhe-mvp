use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

use crate::arithmetic;
use crate::decrypt;
use crate::encrypt;
use crate::simulation;

#[derive(Parser)]
#[command(name = "encrypter")]
#[command(about = "使用 TFHE-rs 產生 FHE key、測試 CSV，並加解密溫度欄位")]
#[command(args_conflicts_with_subcommands = true)]
#[command(after_help = "\
範例:
  encrypter genkey -out ./fhe_key
  encrypter genCSV -n 100 -out ./records.csv
  encrypter -f ./records.csv -k ./fhe_key -out ./encrypted.csv
  encrypter batch -f ./records.csv -b 100 -k ./fhe_key -o ./batched.csv
  encrypter decode -f ./encrypted.csv -o ./decoded.csv
  encrypter sum -f ./encrypted.csv -k ./fhe_key -o ./sum.csv
  encrypter avg -f ./encrypted.csv -k ./fhe_key
  encrypter var -f ./encrypted.csv -k ./fhe_key -avg ./avg.csv
")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// 輸入 CSV 檔案（欄位：timestamp, temperature）
    #[arg(short = 'f', long = "file", value_name = "FILE")]
    file: Option<PathBuf>,

    /// FHE client key 檔案路徑
    #[arg(short = 'k', long = "key", value_name = "KEY_PATH")]
    key: Option<PathBuf>,

    /// 加密結果輸出路徑
    #[arg(short = 'o', long = "out", value_name = "OUT_PATH")]
    out: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// 產生同態加密使用的 FHE client key
    Genkey {
        /// key 輸出路徑
        #[arg(short = 'o', long = "out", default_value = "./fhe_key")]
        out: PathBuf,
    },
    /// 產生 timestamp/temperature 測試 CSV
    #[command(name = "genCSV")]
    GenCsv {
        /// 要產生的資料筆數
        #[arg(short = 'n', long = "n", value_name = "NUMBER")]
        n: usize,
        /// CSV 輸出路徑
        #[arg(short = 'o', long = "out", default_value = "./records.csv")]
        out: PathBuf,
    },
    /// 將加密 CSV 解密回溫度（支援逐筆 CompressedFheUint16 與 batch CompactCiphertextList）
    Decode {
        /// 輸入 CSV 檔案
        #[arg(short = 'f', long = "file", value_name = "FILE")]
        file: PathBuf,
        /// FHE client key 檔案路徑
        #[arg(short = 'k', long = "key", default_value = "./fhe_key")]
        key: PathBuf,
        /// 解密結果輸出路徑
        #[arg(short = 'o', long = "out", value_name = "OUT_PATH")]
        out: PathBuf,
    },
    /// 對 cipher 欄位做同態加總（支援逐筆與 batch）
    Sum {
        /// 輸入 CSV 檔案
        #[arg(short = 'f', long = "file", value_name = "FILE")]
        file: PathBuf,
        /// FHE client key 檔案路徑
        #[arg(short = 'k', long = "key", value_name = "KEY")]
        key: PathBuf,
        /// 加總密文輸出路徑
        #[arg(short = 'o', long = "out", value_name = "OUT_PATH")]
        out: PathBuf,
    },
    /// 對 cipher 欄位做同態平均（支援逐筆與 batch）
    Avg {
        /// 輸入 CSV 檔案
        #[arg(short = 'f', long = "file", value_name = "FILE")]
        file: PathBuf,
        /// FHE client key 檔案路徑
        #[arg(short = 'k', long = "key", value_name = "KEY")]
        key: PathBuf,
        /// 平均密文輸出路徑
        #[arg(short = 'o', long = "out", default_value = "./avg.csv")]
        out: PathBuf,
    },
    /// 對 cipher 欄位做同態變異數（需搭配加密平均）
    Var {
        /// 輸入密文 CSV（逐筆 out.csv 或 batch）
        #[arg(short = 'f', long = "file", value_name = "FILE")]
        file: PathBuf,
        /// FHE client key 檔案路徑
        #[arg(short = 'k', long = "key", value_name = "KEY")]
        key: PathBuf,
        /// `avg` 產出的平均密文 CSV
        #[arg(long = "avg", value_name = "FILE.csv")]
        avg: PathBuf,
        /// 變異數密文輸出路徑
        #[arg(short = 'o', long = "out", default_value = "./var.csv")]
        out: PathBuf,
    },
    /// 以 CompactCiphertextList 批次加密溫度
    Batch {
        /// 輸入 CSV 檔案（欄位：timestamp, temperature）
        #[arg(short = 'f', long = "file", value_name = "FILE")]
        file: PathBuf,
        /// 每個 CompactCiphertextList 打包的筆數
        #[arg(short = 'b', value_name = "NUMBER")]
        batch_size: usize,
        /// FHE client key 檔案路徑
        #[arg(short = 'k', long = "key", value_name = "KEY_PATH")]
        key: PathBuf,
        /// 批次加密結果輸出路徑
        #[arg(short = 'o', long = "out", value_name = "OUT_PATH")]
        out: PathBuf,
    },
}

fn normalize_args() -> Vec<String> {
    // clap 的 long flag 是 `--out` / `--avg`；需求寫的是 `-out` / `-avg`。
    std::env::args()
        .map(|arg| match arg.as_str() {
            "-out" => "--out".to_string(),
            "-avg" => "--avg".to_string(),
            other if other.starts_with("-out=") => format!("--out={}", &other[5..]),
            other if other.starts_with("-avg=") => format!("--avg={}", &other[5..]),
            _ => arg,
        })
        .collect()
}

pub fn run() -> Result<()> {
    let cli = Cli::parse_from(normalize_args());

    match cli.command {
        Some(Command::Genkey { out }) => simulation::genkey(&out),
        Some(Command::GenCsv { n, out }) => simulation::gen_csv(n, &out),
        Some(Command::Decode { file, key, out }) => decrypt::decrypt_csv(&file, &key, &out),
        Some(Command::Sum { file, key, out }) => arithmetic::sum::sum_csv(&file, &key, &out),
        Some(Command::Avg { file, key, out }) => arithmetic::avg::avg_csv(&file, &key, &out),
        Some(Command::Var {
            file,
            key,
            avg,
            out,
        }) => arithmetic::var::var_csv(&file, &key, &avg, &out),
        Some(Command::Batch {
            file,
            batch_size,
            key,
            out,
        }) => encrypt::batch_encrypt_csv(&file, batch_size, &key, &out),
        None => {
            let file = cli.file.context("加密模式需要 -f/--file 指定輸入 CSV")?;
            let key = cli.key.context("加密模式需要 -k/--key 指定 FHE key 路徑")?;
            let out = cli.out.context("加密模式需要 -o/--out 指定輸出路徑")?;
            encrypt::encrypt_csv(&file, &key, &out)
        }
    }
}
