use crate::{
    Error,
    models::*,
    validation::{Endpoint, country, parse},
};
use reqwest::{
    Url,
    header::{ACCEPT, ACCEPT_ENCODING},
    redirect,
};
use std::{
    net::IpAddr,
    sync::{OnceLock, mpsc},
    time::Duration,
};
use tokio::{
    runtime::{Builder, Runtime},
    time::{Instant, timeout_at},
};

// A shared executor independent of any runtime on the caller's thread.
// A synchronous caller waits for cancellation to finish before returning.
fn executor() -> Result<&'static Runtime, Error> {
    static EXECUTOR: OnceLock<Result<Runtime, Error>> = OnceLock::new();
    EXECUTOR
        .get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|_| Error::InvalidConfiguration)
        })
        .as_ref()
        .map_err(|e| *e)
}

/// A reusable, thread-safe blocking HTTP connection pool.
#[derive(Clone)]
pub struct Client {
    base: Url,
    http: reqwest::Client,
    timeout: Duration,
}

fn base_url(raw: &str) -> Result<Url, Error> {
    let bad = Error::InvalidConfiguration;
    if raw.contains(['?', '#', '\\']) || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(bad);
    }
    let (_, rest) = raw.split_once("://").ok_or(bad)?;
    let authority = rest.split('/').next().ok_or(bad)?;
    if authority.is_empty() || authority.contains('@') {
        return Err(bad);
    }
    let mut url = Url::parse(raw).map_err(|_| bad)?;
    match url.scheme() {
        "https" if url.has_host() => {}
        "http" => {
            let host = if let Some(tail) = authority.strip_prefix('[') {
                tail.split_once(']').ok_or(bad)?.0
            } else {
                authority.split(':').next().ok_or(bad)?
            };
            let ip = host.parse::<IpAddr>().map_err(|_| bad)?;
            if !ip.is_loopback() {
                return Err(bad);
            }
        }
        _ => return Err(bad),
    }
    if !url.path().ends_with('/') {
        url.path_segments_mut().map_err(|_| bad)?.push("");
    }
    Ok(url)
}

impl Client {
    /// Connect to the production origin with a ten second timeout.
    pub fn new() -> Result<Self, Error> {
        Self::with_config("https://api.2wpower.com", Duration::from_secs(10))
    }
    /// Preserve any base path prefix. Only literal loopback IPs may use plain HTTP.
    pub fn with_config(base: &str, timeout: Duration) -> Result<Self, Error> {
        let base = base_url(base)?;
        if timeout.is_zero() || std::time::Instant::now().checked_add(timeout).is_none() {
            return Err(Error::InvalidConfiguration);
        }
        let http = reqwest::Client::builder()
            .use_rustls_tls()
            .timeout(timeout)
            .no_proxy()
            .redirect(redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .build()
            .map_err(|_| Error::InvalidConfiguration)?;
        Ok(Self {
            http,
            base,
            timeout,
        })
    }
    /// Fetch the country reference snapshot.
    pub fn get_geo_profile(&self, code: &str) -> Result<GeoResponse, Error> {
        self.send(GEO, Some(("country", &country(code)?)), None)
    }
    /// List provider, brand and software records.
    pub fn list_providers(&self) -> Result<ProviderListResponse, Error> {
        self.send(PROVIDERS, None, None)
    }
    /// Return the website catalog, including categories.
    pub fn get_catalog(&self) -> Result<CatalogResponse, Error> {
        self.send(CATALOG, None, None)
    }
    /// Search the sample directory. None uses the default empty query.
    pub fn search_games(&self, q: Option<&str>) -> Result<GameSearchResponse, Error> {
        self.send(SEARCH, q.map(|s| ("q", s)), None)
    }
    /// Submit the calculation to the API.
    pub fn calculate_wagering(
        &self,
        request: &WageringRequest,
    ) -> Result<WageringCalculationResponse, Error> {
        request.validate()?;
        self.send(WAGERING, None, Some(request))
    }
    /// Fetch a regulatory snapshot for informational use only.
    pub fn get_compliance_report(&self, code: &str) -> Result<ComplianceReport, Error> {
        self.send(REPORT, Some(("country", &country(code)?)), None)
    }

    fn send<T: TryFrom<serde_json::Value, Error = Error>>(
        &self,
        ep: Endpoint<T>,
        query: Option<(&str, &str)>,
        body: Option<&WageringRequest>,
    ) -> Result<T, Error> {
        let mut url = self
            .base
            .join(ep.path.trim_start_matches('/'))
            .map_err(|_| Error::InvalidConfiguration)?;
        if let Some((key, value)) = query {
            url.query_pairs_mut().append_pair(key, value);
        }
        let mut req = match ep.method {
            "get" => self.http.get(url),
            "post" => self.http.post(url),
            _ => return Err(Error::InvalidConfiguration),
        };
        if let Some(data) = body {
            req = req.json(data)
        }

        let runtime = executor()?;
        let mime = ep.mime;
        let deadline = Instant::now()
            .checked_add(self.timeout)
            .ok_or(Error::InvalidConfiguration)?;
        let (tx, rx) = mpsc::sync_channel(1);
        runtime.spawn(async move {
            let result = if Instant::now() >= deadline {
                Err(Error::Timeout)
            } else {
                timeout_at(deadline, receive(req, mime, deadline))
                    .await
                    .unwrap_or(Err(Error::Timeout))
            };
            let _ = tx.send(result);
        });
        let bytes = rx.recv().map_err(|_| Error::Transport)??;
        parse(&bytes)
    }
}
fn transport(e: reqwest::Error) -> Error {
    if e.is_timeout() {
        Error::Timeout
    } else {
        Error::Transport
    }
}
async fn receive(
    req: reqwest::RequestBuilder,
    mime: &str,
    deadline: Instant,
) -> Result<Vec<u8>, Error> {
    let mut response = req
        .header(ACCEPT, mime)
        .header(ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(transport)?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(Error::HttpStatus(status));
    }
    crate::headers::validate(response.headers(), mime)?;
    const MAX: usize = 2 * 1024 * 1024;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if Instant::now() >= deadline {
            return Err(Error::Timeout);
        }
        if chunk.len() > MAX - bytes.len() {
            return Err(Error::ResponseTooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    if Instant::now() >= deadline {
        return Err(Error::Timeout);
    }
    Ok(bytes)
}
