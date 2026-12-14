# igaming-market-sdk

A synchronous Rust client for the 2WinPower iGaming Market and Game Directory API
1.2.0. The [local OpenAPI 3.1 document](openapi.yaml) defines the wire contract.
The library uses a synchronous facade over async reqwest with rustls and serde_json.
It performs no work until the application constructs a client.

## Installation

Use a local checkout. Adjust the relative path in the consuming Cargo.toml.

```toml
[dependencies]
igaming-market-sdk = { path = "../igaming-rust-sdk" }
```

## Quick start

```rust
use igaming_market_sdk::{Client, Error};

fn main() -> Result<(), Error> {
    let client = Client::new()?;
    let profile = client.get_geo_profile("br")?;
    println!("{} uses {}", profile.country_name, profile.currency.code);
    Ok(())
}
```

The [directory example](examples/directory.rs) uses all six operations.
Running it explicitly contacts production. Local tests only use loopback.

| Method | HTTP | Return value on success |
| --- | --- | --- |
| `get_geo_profile("BR")` | GET /v1/geo | GeoResponse |
| `list_providers()` | GET /v1/providers | ProviderListResponse |
| `get_catalog()` | GET /v1/catalog | CatalogResponse |
| `search_games(Some("fruit"))` | GET /v1/games/search | GameSearchResponse |
| `calculate_wagering(&request)` | POST /v1/calculate/wagering | WageringCalculationResponse |
| `get_compliance_report("BR")` | GET /v1/compliance-report | ComplianceReport |

Country codes must contain two ASCII letters. The client uppercases them.
Search accepts a single substring q. None omits q and lets the service use
its empty default. An empty query requests the full game sample.

`WageringRequest::new(100.0, 50.0, 35.0, 96.2)` sets deposit, bonus,
multiplier and RTP percentage. Use one currency for both amounts.
The default is `WageringType::BonusOnly`. The alternative is
`WageringType::DepositPlusBonus`. All numbers must be finite.
The RTP description gives (0, 100] and the HTTP 400 example specifies
nonnegative amounts. These rules are absent from the numeric schema keywords.
The local service also rejects two zero amounts, a nonpositive multiplier
and a nonfinite turnover. The SDK checks the base (bonus alone or deposit
plus bonus) and its product with the multiplier for finiteness before sending.
These checks reflect the reviewed local Python source. Production deployment
parity has not been verified. The service performs the actual calculation.
Theoretical results do not guarantee outcomes.

## Client configuration and timeouts

`Client::new()` selects https://api.2wpower.com and a ten second timeout.
For a local mock use
`Client::with_config("http://127.0.0.1:8080", std::time::Duration::from_secs(3))?`.
A base path prefix is retained. Reuse a client or clone it across threads
to share connections. Calls block their calling thread. Async applications should
use a blocking task. An internal shared Tokio runtime with two workers avoids
nesting a runtime on the caller's thread. It is initialized on first use.

Each request has a monotonic deadline starting after local preparation.
It covers DNS, connect, TLS negotiation, request transmission, headers and
reading the entire response. Incremental reads do not restart the timer.
Deadline expiry drops the HTTP future. OS resolver work may finish later.
Scheduling may delay observation of expiry. JSON decoding and schema checks
run on the caller after receipt and are outside the network deadline.

## Error handling

```rust
use igaming_market_sdk::{Client, Error};

fn lookup(client: &Client) -> Result<Option<String>, Error> {
    match client.get_geo_profile("BR") {
        Ok(profile) => Ok(Some(profile.country_name)),
        Err(Error::HttpStatus(404)) => Ok(None),
        Err(e) => Err(e),
    }
}
```

InvalidConfiguration and InvalidInput are local errors. Transport and Timeout
signal I/O failures. HttpStatus carries the numeric status for every response
other than 200. The SDK discards error bodies without reading them, including
ErrorResponse, HTTPValidationError and bodyless 406 responses.
UnexpectedContentType, ResponseTooLarge, InvalidJson and Schema distinguish
media type, size, JSON syntax or nesting, and model validation failures.

## Security considerations

Use trusted HTTPS origins. Certificate verification is enabled. Plain HTTP
requires a literal loopback IP. Credentials, queries and fragments are
forbidden in base URLs. The SDK disables redirects, proxies, reqwest retries
and automatic decompression. It stores no cookies, sends no telemetry and
never follows links in returned records. Treat returned data as untrusted.

The SDK never resubmits a failed HTTP operation. In the locked HTTP/1 stack,
hyper-util can replace a stale connection if Hyper returns an unstarted request
before serialization. An ambiguous POST result is returned to the caller.
Timeout or disconnect cannot establish whether the server committed work.

Successful bodies are streamed with a 2 MiB cap. An overflowing chunk is
rejected before appending it. The SDK has no separate header byte cap.
Transport buffers, the JSON tree, strings and typed models require additional
memory. Objects and arrays are consumed during model conversion.

Requests send Accept-Encoding identity. Responses must omit Content-Encoding
or specify a single identity coding. Content-Type must occur once. The SDK
accepts ASCII token or quoted parameters with unique names. An explicit
charset must be UTF-8, case insensitive. Malformed headers and unsupported
encodings return UnexpectedContentType.
Compliance uses application/vnd.2wpower.compliance-report+json for both
Accept and response validation. Other operations use application/json.

Duplicate decoded keys, trailing documents, invalid Unicode and excessive
nesting are rejected during parsing. Closed compliance objects reject unknown
fields. Open objects retain extensions in `extra`. Known request keys are
reserved. Required nullable fields must be present even when null.
Wire parsing retains numeric literals with serde_json arbitrary precision.
Integers are checked as exact decimals, including exponent notation, and must
fit i64. Numeric bounds are checked before conversion. Number fields use
ordinary f64 rounding. Finite subnormals are supported. Overflow and nonzero
values rounding to zero are rejected. Model TryFrom<Value> validates only
the supplied tree. It cannot recover lost digits, duplicate names or syntax
errors discarded by a previous parser.

## API and reference data limitations

The directory has no provider-detail endpoint or pagination. Catalog categories
and individual games have different scopes. The game sample is selective.
The service may exclude entries with broken links. Coverage metadata describes
the original export. Country and compliance records are informational snapshots
that may be outdated or incomplete. They provide neither legal advice nor
official certification. Verify regulatory facts independently.

## Local checks and MSRV

Rust 2024 edition.

The minimum supported Rust version (MSRV) is 1.85. Compilation, integration
tests and doctests have been verified with Rust 1.85.0 on Windows using the
locked dependencies.

With the locked dependency cache available, run the following offline.

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked --offline
cargo clippy --all-targets --all-features --locked --offline -- -D warnings
cargo test --all-targets --locked --offline
cargo test --doc --locked --offline
python scripts/contract.py
```

The contract check uses Python 3.11, PyYAML 6.0.2, jsonschema 4.25.0 and
rustfmt from the tested toolchain. It checks generated decoders and fixtures,
mutates numeric and array constraints in memory, and independently checks
actual loopback requests against operation metadata. Draft 2020-12 validation
with format checks supplies expected results for nested response mutations
and request conversions. Query mutations are checked against captured
requests. These cases sample the contract and cannot prove all inputs.
Error schemas are tracked as metadata. Only HTTP status is exposed.
Regenerate reviewed model changes with python scripts/contract.py --write,
then run the full check without arguments. Cargo builds require no Python.

## License

[MIT](LICENSE). Copyright (c) 2026 2WinPower.
