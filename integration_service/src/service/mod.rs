mod http;
mod ingest;

#[cfg(feature = "fhe")]
mod calculator;
#[cfg(feature = "fhe")]
mod results;
#[cfg(feature = "fhe")]
mod worker;

pub use http::{AppState, serve};
pub use ingest::ingest_records;

#[cfg(feature = "fhe")]
pub use worker::run_worker;
