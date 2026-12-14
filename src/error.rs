use thiserror::Error;

/// Public failures contain no request URL, response text or transport diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum Error {
    #[error("invalid client configuration")]
    InvalidConfiguration,
    #[error("invalid request parameters")]
    InvalidInput,
    #[error("HTTP transport failed")]
    Transport,
    #[error("request timed out")]
    Timeout,
    #[error("HTTP status {0}")]
    HttpStatus(u16),
    #[error("unexpected response media type")]
    UnexpectedContentType,
    #[error("response exceeds the size limit")]
    ResponseTooLarge,
    #[error("invalid or excessively nested JSON")]
    InvalidJson,
    #[error("JSON does not match the API schema")]
    Schema,
}
