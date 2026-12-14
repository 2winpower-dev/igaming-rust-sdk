//! Blocking client for version 1.2.0 of the 2WinPower directory API.
//!
//! Create one [Client] and reuse it across calls or threads. Clones share the pool.
//! Use [Client::with_config] for a custom HTTPS origin and timeout. Calls block the caller.
//! In async applications use a blocking task to keep the event loop responsive.
//!
//! ```no_run
//! use igaming_market_sdk::{Client, Error, WageringRequest};
//! fn main() -> Result<(), Error> {
//!     let api = Client::new()?;
//!     let geo = api.get_geo_profile("br")?;
//!     let providers = api.list_providers()?;
//!     let catalog = api.get_catalog()?;
//!     let games = api.search_games(None)?;
//!     let calculation = api.calculate_wagering(&WageringRequest::new(100., 50., 35., 96.2))?;
//!     let report = api.get_compliance_report("BR")?;
//!     println!("{}: {}", geo.country_name, report.notice);
//!     Ok(())
//! }
//! ```
//!
//! Responses use the types in [models]. Nullable response fields must be
//! present. Open objects retain extensions in their extra map. The client
//! detects duplicate names before conversion to JSON values. Direct TryFrom
//! conversions of pre-parsed values cannot recover duplicate keys or lost digits.
//! Integer fields accept exact integral decimals and exponents in i64 range.
//! Numeric bounds apply before f64 rounding. Nonzero values that round to zero
//! and non-finite conversions are rejected. Subnormal values are allowed.
//!
//! One monotonic deadline covers DNS, connection, TLS, send, headers and body.
//! Local preparation and subsequent JSON validation are outside that deadline.
//! The shared Tokio executor cancels timed-out HTTP futures. Application retries
//! and redirects are disabled. The transport can replace a stale connection
//! before request serialization starts. A timeout cannot undo server-side work.
//! Responses require one matching Content-Type with optional UTF-8 charset.
//! Only identity encoding or an absent Content-Encoding is supported.
//! The body limit excludes headers, transport buffers and model allocations.
//! There is no SDK-controlled header byte limit.
//!
//! Wagers must have finite nonnegative amounts with at least one positive,
//! positive multiplier, RTP in (0, 100] and finite base and turnover. These
//! checks include rules from the local service in addition to OpenAPI keywords.
//! The contract script compares local mock captures and JSON Schema cases.
//!
//! The minimum supported Rust version (MSRV) is 1.85. Compilation, integration
//! tests and doctests have been verified with Rust 1.85.0 on Windows using the
//! locked dependencies.
//!
//! [Error] distinguishes configuration and input failures from transport,
//! status, media type, size, syntax and schema failures. Error messages omit
//! URLs and response data. Successful bodies are limited to 2 MiB. URLs from
//! the service are untrusted strings. Regulatory snapshots may be outdated
//! and provide neither legal advice nor certification.
#![forbid(unsafe_code)]
mod client;
mod decimal;
mod error;
mod headers;
pub mod models;
mod validation;
pub use client::Client;
pub use error::Error;
pub use models::*;
