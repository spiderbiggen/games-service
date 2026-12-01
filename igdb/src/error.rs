use reqwest::StatusCode;
use reqwest::header::InvalidHeaderValue;
use std::borrow::Cow;

#[derive(Debug, thiserror::Error)]
pub enum BuilderError {
    #[error("Reqwest could not be initialized: {0}")]
    ReqwestBuilder(#[from] reqwest::Error),
    #[error("Invalid Client ID: {0}")]
    InvalidClientId(#[from] InvalidHeaderValue),
    #[error("Invalid address: {0}")]
    InvalidUrl(#[from] url::ParseError),
    #[error("Invalid address: expected an http or https URL without a query or fragment")]
    UnsupportedUrl,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Request failed: {0}")]
    Request(#[from] reqwest::Error),
    #[error("Failed to parse response: {0}")]
    DeserializeJson(#[from] serde_json::Error),
    #[error("Failed to parse url: {0}")]
    Url(#[from] url::ParseError),
}

impl Error {
    /// Whether the failure may pass, so that making the request again can help.
    ///
    /// True for network errors, timeouts, responses that can't be read in full,
    /// `429 Too Many Requests` and server errors, from the API or while getting an
    /// access token. False for other statuses and for responses that arrive but
    /// aren't the expected JSON.
    #[must_use]
    pub fn is_temporary(&self) -> bool {
        let Self::Request(error) = self else {
            return false;
        };
        match error.status() {
            Some(status) => status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error(),
            None => {
                error.is_timeout()
                    || error.is_connect()
                    || error.is_request()
                    || (error.is_decode() && !is_invalid_json(error))
            }
        }
    }
}

/// Whether `error` is from a response that arrived but isn't the expected JSON.
/// Failing to read a response is a decode error too.
fn is_invalid_json(error: &reqwest::Error) -> bool {
    std::error::Error::source(error)
        .and_then(|source| source.downcast_ref::<serde_json::Error>())
        .is_some()
}

// TODO implement nested fields
#[derive(Debug, thiserror::Error)]
#[error("Nested fields are currently unsupported: {0}")]
pub struct UnsupportedNestedField(pub Cow<'static, str>);
