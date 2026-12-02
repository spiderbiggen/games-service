pub mod error;
pub mod filter;
pub mod models;

use crate::error::{BuilderError, Error};
use crate::models::AccessToken;
use governor::{DefaultDirectRateLimiter, Quota, RateLimiter};
use igdb_core::push_string_literal;
pub use igdb_core::{AsStr, Endpoint, Field, FieldType, Operand, QueryFields, kind};
use reqwest::StatusCode;
use rustc_hash::FxHashSet;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::borrow::Cow;
use std::marker::PhantomData;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use tracing::warn;
use url::Url;

pub use filter::{Condition, FieldPath, Filter};

/// 4 requests per second
pub const IGDB_RATE_LIMIT: Quota =
    Quota::per_second(NonZeroU32::new(4).expect("4 requests per second is a valid rate limit"));

const API_URL: &str = "https://api.igdb.com/v4";
const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Limit for a whole request, from connecting until the response body is read.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Starts building an HTTP client whose requests can't wait forever.
fn client_builder(connect_timeout: Duration, request_timeout: Duration) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .connect_timeout(connect_timeout)
        .timeout(request_timeout)
}

#[derive(Debug, Deserialize)]
struct AccessTokenResponse {
    access_token: Box<str>,
    expires_in: u64,
}

/// Requests an access token from the OAuth endpoint at `url`.
///
/// The credentials are sent in the body, and errors don't include the URL, so that
/// neither can put the client secret into an error message.
async fn request_token(
    client: &reqwest::Client,
    url: &str,
    client_id: &str,
    client_secret: &str,
) -> Result<AccessTokenResponse, reqwest::Error> {
    let credentials = [
        ("client_id", client_id),
        ("client_secret", client_secret),
        ("grant_type", "client_credentials"),
    ];
    async {
        let request = client.post(url).form(&credentials);
        request.send().await?.error_for_status()?.json().await
    }
    .await
    .map_err(reqwest::Error::without_url)
}

/// Parses `url`, rejecting it unless it's an `http` or `https` URL without a
/// query or fragment.
fn parse_address(url: &str) -> Result<Url, BuilderError> {
    let url = Url::parse(url)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(BuilderError::UnsupportedUrl);
    }
    Ok(url)
}

/// Returns the token in `cache` unless it's missing or expires within 5 seconds.
fn usable_token(cache: Option<&AccessToken>) -> Option<Arc<str>> {
    cache
        .filter(|token| token.expires_at > Instant::now() + Duration::from_secs(5))
        .map(|token| Arc::clone(&token.access_token))
}

/// Returns the cached token, or caches and returns the one from `request`.
///
/// `request` only runs if there's no usable token. One caller refreshes at a time,
/// and those waiting for it use its token. If it fails, the next one tries.
async fn cached_token<E>(
    cache: &RwLock<Option<AccessToken>>,
    request: impl Future<Output = Result<AccessTokenResponse, E>>,
) -> Result<Arc<str>, E> {
    if let Some(token) = usable_token(cache.read().await.as_ref()) {
        return Ok(token);
    }

    let mut cache = cache.write().await;
    // Another caller may have refreshed the token while this one waited for the lock.
    if let Some(token) = usable_token(cache.as_ref()) {
        return Ok(token);
    }

    let request_time = Instant::now();
    let response = request.await?;
    let access_token = Arc::from(response.access_token);
    *cache = Some(AccessToken {
        access_token: Arc::clone(&access_token),
        expires_at: request_time + Duration::from_secs(response.expires_in),
    });
    Ok(access_token)
}

/// Removes the `rejected` token from `cache`, unless another has replaced it.
async fn forget_token(cache: &RwLock<Option<AccessToken>>, rejected: &str) {
    let mut cache = cache.write().await;
    if cache
        .as_ref()
        .is_some_and(|token| &*token.access_token == rejected)
    {
        *cache = None;
    }
}

/// A client for the IGDB API.
///
/// If the API rejects the access token, the request is made once more with a new
/// one. Other failures are returned as they are. [`error::Error::is_temporary`]
/// tells whether making the request again can help.
#[derive(Clone)]
pub struct Igdb {
    client_id: Arc<str>,
    client_secret: Arc<str>,
    client: reqwest::Client,
    governor: Arc<DefaultDirectRateLimiter>,
    access_token: Arc<RwLock<Option<AccessToken>>>,
    api_url: Arc<str>,
    token_url: Arc<str>,
}

impl Igdb {
    /// Creates a client for the live API, with a rate limiter of its own that
    /// allows [`IGDB_RATE_LIMIT`].
    ///
    /// # Errors
    /// If the client ID can't be sent in a header, or the HTTP client can't be
    /// initialized.
    pub fn new(
        client_id: impl Into<Arc<str>>,
        client_secret: impl Into<Arc<str>>,
    ) -> Result<Self, BuilderError> {
        let client = client_builder(CONNECT_TIMEOUT, REQUEST_TIMEOUT);
        Self::build(client_id.into(), client_secret.into(), client)
    }

    fn build(
        client_id: Arc<str>,
        client_secret: Arc<str>,
        client: reqwest::ClientBuilder,
    ) -> Result<Self, BuilderError> {
        let mut header_map = reqwest::header::HeaderMap::with_capacity(1);
        header_map.insert("Client-ID", client_id.parse()?);
        let client = client.default_headers(header_map).build()?;

        Ok(Self {
            client_id,
            client_secret,
            client,
            governor: Arc::new(RateLimiter::direct(IGDB_RATE_LIMIT)),
            access_token: Arc::new(RwLock::new(None)),
            api_url: API_URL.into(),
            token_url: TOKEN_URL.into(),
        })
    }

    /// Limits API requests with `governor`, so that clients given the same one
    /// share its limit.
    #[must_use]
    pub fn with_governor(mut self, governor: Arc<DefaultDirectRateLimiter>) -> Self {
        self.governor = governor;
        self
    }

    /// Sends API requests to `url` instead of `https://api.igdb.com/v4`. The
    /// endpoint names, such as `games`, are appended to it.
    ///
    /// Those requests carry the client ID and the access token, so only use an
    /// address you trust with them.
    ///
    /// # Errors
    /// If `url` isn't an `http` or `https` URL, or has a query or fragment.
    ///
    /// # Example
    /// ```
    /// use ::igdb::Igdb;
    ///
    /// # fn main() -> Result<(), ::igdb::error::BuilderError> {
    /// let igdb = Igdb::new("client id", "client secret")?
    ///     .with_api_url("http://localhost:8080/v4")?
    ///     .with_token_url("http://localhost:8080/oauth2/token")?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_api_url(mut self, url: &str) -> Result<Self, BuilderError> {
        self.api_url = parse_address(url)?.as_str().trim_end_matches('/').into();
        Ok(self)
    }

    /// Requests access tokens from `url` instead of Twitch. The client then has
    /// a token cache of its own, which earlier clones don't share.
    ///
    /// The client ID and **client secret** are sent to this address, so only use
    /// one you trust with them.
    ///
    /// # Errors
    /// If `url` isn't an `http` or `https` URL, or has a query or fragment.
    pub fn with_token_url(mut self, url: &str) -> Result<Self, BuilderError> {
        self.token_url = parse_address(url)?.as_str().into();
        self.access_token = Arc::new(RwLock::new(None));
        Ok(self)
    }

    async fn ensure_authenticated(&self) -> Result<Arc<str>, reqwest::Error> {
        let request = request_token(
            &self.client,
            &self.token_url,
            &self.client_id,
            &self.client_secret,
        );
        cached_token(&self.access_token, request).await
    }

    /// Sends an API request with the current token. If the API rejects the token,
    /// it's removed from the cache.
    async fn send(
        &self,
        url: &str,
        body: Option<&str>,
    ) -> Result<reqwest::Response, reqwest::Error> {
        let access_token = self.ensure_authenticated().await?;
        self.governor.until_ready().await;

        let mut request = self.client.post(url).bearer_auth(&access_token);
        if let Some(body) = body {
            request = request.body(body.to_owned());
        }
        let response = request.send().await?;
        if response.status() == StatusCode::UNAUTHORIZED {
            forget_token(&self.access_token, &access_token).await;
        }
        Ok(response)
    }

    /// Makes a request to the API endpoint with the name `endpoint`.
    async fn post_json<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        body: Option<String>,
    ) -> Result<T, Error> {
        let url = format!("{}/{endpoint}", self.api_url);
        let mut response = self.send(&url, body.as_deref()).await?;
        if response.status() == StatusCode::UNAUTHORIZED {
            warn!("IGDB rejected the access token, trying again with a new one");
            response = self.send(&url, body.as_deref()).await?;
        }
        Ok(response.error_for_status()?.json().await?)
    }

    /// Fetches the records of the model `M` that match `query_builder`.
    ///
    /// # Errors
    ///
    /// Fails if the request is rejected or its response can't be read; see
    /// [`Error::is_temporary`].
    pub async fn query<M: Endpoint + DeserializeOwned>(
        &self,
        query_builder: &QueryBuilder<M>,
    ) -> Result<Vec<M>, Error> {
        self.post_json(M::PATH, Some(query_builder.build())).await
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Sort {
    field: &'static str,
    ascending: bool,
}

#[derive(Debug, Clone)]
pub struct SearchQuery {
    column: Option<&'static str>,
    query: String,
}

#[derive(Debug, Clone, Copy)]
pub struct Limit(NonZeroU16);

impl Limit {
    const MIN_VALUE: u16 = NonZeroU16::MIN.get();
    const MAX_VALUE: u16 = 500;
    pub const MAX: Self = Limit::new(Self::MAX_VALUE).unwrap();
    pub const MIN: Self = Limit::new(Self::MIN_VALUE).unwrap();

    /// Creates a new instance of the struct if the provided `limit` is greater than zero and less than or equal to 500.
    ///
    /// # Returns
    /// - `Option<Self>`:
    ///   - Returns `Some(Self)` if the `limit` is non-zero and within the allowable range (1 to 500, inclusive).
    ///   - Returns `None` if the `limit` is zero or exceeds 500.
    ///
    /// # Example
    /// ```
    /// use ::igdb::Limit;
    ///
    /// assert!(Limit::new(0).is_none());    // Invalid case: zero
    /// assert!(Limit::new(1).is_some());  // Valid case
    /// assert!(Limit::new(100).is_some());  // Valid case
    /// assert!(Limit::new(500).is_some());  // Valid case
    /// assert!(Limit::new(501).is_none());  // Invalid case: exceeds limit
    /// ```
    /// ```
    #[must_use]
    pub const fn new(limit: u16) -> Option<Self> {
        match NonZeroU16::new(limit) {
            Some(limit) if limit.get() <= Self::MAX_VALUE => Some(Self(limit)),
            _ => None,
        }
    }

    #[must_use]
    #[inline]
    pub const fn get(&self) -> u16 {
        self.0.get()
    }
}

#[derive(Debug)]
pub struct QueryBuilder<Q> {
    /// The fields to request, or `None` for the core fields of `Q`.
    fields: Option<FxHashSet<Cow<'static, str>>>,
    exclude: FxHashSet<Cow<'static, str>>,
    filter: Option<Cow<'static, str>>,
    limit: Option<Limit>,
    offset: Option<NonZeroU32>,
    sort: Option<Sort>,
    search: Option<SearchQuery>,
    _phantom: PhantomData<Q>,
}

impl<Q> Default for QueryBuilder<Q> {
    fn default() -> Self {
        Self {
            fields: None,
            exclude: FxHashSet::default(),
            filter: None,
            limit: None,
            offset: None,
            sort: None,
            search: None,
            _phantom: PhantomData,
        }
    }
}

impl<Q> Clone for QueryBuilder<Q> {
    fn clone(&self) -> Self {
        Self {
            fields: self.fields.clone(),
            exclude: self.exclude.clone(),
            filter: self.filter.clone(),
            limit: self.limit,
            offset: self.offset,
            sort: self.sort,
            search: self.search.clone(),
            _phantom: PhantomData,
        }
    }
}

impl<Q: QueryFields> QueryBuilder<Q> {
    /// A query for the core fields of `Q` ([`QueryFields::core_fields`]). The first
    /// call to [`fields`](Self::fields), [`field_path`](Self::field_path) or
    /// [`all_fields`](Self::all_fields) replaces them.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests every field, replacing any chosen so far.
    #[must_use]
    pub fn all_fields(mut self) -> Self {
        self.fields = Some(FxHashSet::from_iter([Cow::Borrowed("*")]));
        self
    }

    /// Adds `fields` to the requested ones. The first call replaces the core fields.
    #[must_use]
    pub fn fields(mut self, fields: &[Q::Field]) -> Self {
        self.fields
            .get_or_insert_with(FxHashSet::default)
            .extend(fields.iter().map(|f| Cow::Borrowed(f.as_str())));
        self
    }

    #[must_use]
    pub fn exclude(mut self, exclude: &[Q::Field]) -> Self {
        self.exclude
            .extend(exclude.iter().map(|f| Cow::Borrowed(f.as_str())));
        self
    }

    #[must_use]
    pub fn field_path(mut self, path: FieldPath) -> Self {
        self.fields
            .get_or_insert_with(FxHashSet::default)
            .insert(path.into_cow());
        self
    }

    #[must_use]
    pub fn exclude_path(mut self, path: FieldPath) -> Self {
        self.exclude.insert(path.into_cow());
        self
    }

    /// Sets a raw Apicalypse `where` clause string.
    ///
    /// Prefer the typed [`filter`](Self::filter) method when possible.
    /// A leading `"where "` prefix is stripped automatically.
    #[must_use]
    pub fn filter_raw(mut self, filter: impl Into<Cow<'static, str>>) -> Self {
        self.filter = Some(filter.into());
        self
    }

    /// Sets a type-safe filter built with [`Condition`].
    #[must_use]
    pub fn filter(mut self, filter: &Filter<Q>) -> Self {
        self.filter = Some(Cow::Owned(filter.render().into()));
        self
    }

    #[must_use]
    pub fn limit(mut self, limit: Limit) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Sets the pagination offset. An offset of `0` is treated as no offset (omitted from the query).
    #[must_use]
    pub fn offset(mut self, offset: u32) -> Self {
        self.offset = NonZeroU32::new(offset);
        self
    }

    #[must_use]
    pub fn sort(mut self, field: &Q::Field, ascending: bool) -> Self {
        self.sort = Some(Sort {
            field: field.as_str(),
            ascending,
        });
        self
    }

    #[must_use]
    pub fn sort_asc(self, field: &Q::Field) -> Self {
        self.sort(field, true)
    }

    #[must_use]
    pub fn sort_desc(self, field: &Q::Field) -> Self {
        self.sort(field, false)
    }

    /// Searches for `query`. It's escaped when the query is built, so pass the
    /// text as it is.
    #[must_use]
    pub fn search(mut self, query: impl Into<String>) -> Self {
        self.search = Some(SearchQuery {
            column: None,
            query: query.into(),
        });
        self
    }

    /// Like [`search`](Self::search), but names the `column` to search.
    #[must_use]
    pub fn search_column(mut self, column: &Q::Field, query: impl Into<String>) -> Self {
        self.search = Some(SearchQuery {
            column: Some(column.as_str()),
            query: query.into(),
        });
        self
    }

    #[must_use]
    pub fn build(&self) -> String {
        let mut query = String::new();
        let names: Vec<&str> = match &self.fields {
            Some(fields) => fields.iter().map(AsRef::as_ref).collect(),
            None => Q::core_fields().iter().map(AsStr::as_str).collect(),
        };
        if !names.is_empty() {
            query.push_str("fields ");
            query.push_str(&names.join(","));
            query.push(';');
        }
        if !self.exclude.is_empty() {
            query.push_str("exclude ");
            for (index, field) in self.exclude.iter().enumerate() {
                if index != 0 {
                    query.push(',');
                }
                query.push_str(field);
            }
            query.push(';');
        }

        if let Some(filter) = &self.filter {
            let filter = filter.strip_prefix("where ").unwrap_or(filter);
            if !filter.is_empty() {
                query.push_str("where ");
                query.push_str(filter);
                query.push(';');
            }
        }

        if let Some(limit) = self.limit {
            query.push_str("limit ");
            query.push_str(&limit.get().to_string());
            query.push(';');
        }
        if let Some(offset) = self.offset {
            query.push_str("offset ");
            query.push_str(&offset.get().to_string());
            query.push(';');
        }

        if let Some(sort) = self.sort {
            query.push_str("sort ");
            query.push_str(sort.field);
            query.push(' ');
            if sort.ascending {
                query.push_str("asc");
            } else {
                query.push_str("desc");
            }
            query.push(';');
        }

        if let Some(search) = &self.search {
            query.push_str("search ");
            if let Some(column) = search.column {
                query.push_str(column);
                query.push(' ');
            }
            push_string_literal(&mut query, &search.query);
            query.push(';');
        }

        query
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use igdb_types::{Game, GameFields, GameType, Genre, Platform, PopularityPrimitive};
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread::JoinHandle;

    const SECRET: &str = "secret&with=reserved+characters";

    /// Answers one request with `status` and `body`. Returns the URL to call and
    /// the request line and body it receives.
    fn token_server(status: &'static str, body: &'static str) -> (String, JoinHandle<Request>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            answer(stream, &Reply::new(status, body))
        });
        (url, server)
    }

    /// A response of a fake server.
    struct Reply {
        status: &'static str,
        body: &'static str,
        /// Closes the connection before all of the body is sent.
        cut_off: bool,
    }

    impl Reply {
        fn new(status: &'static str, body: &'static str) -> Self {
            Self {
                status,
                body,
                cut_off: false,
            }
        }
    }

    /// Reads one request, answers it with `reply` and closes the connection.
    fn answer(stream: TcpStream, reply: &Reply) -> Request {
        let mut reader = BufReader::new(stream);
        let request = read_request(&mut reader);
        respond(reader.get_mut(), reply);
        request
    }

    fn respond(stream: &mut TcpStream, reply: &Reply) {
        let length = reply.body.len() + if reply.cut_off { 100 } else { 0 };
        write!(
            stream,
            "HTTP/1.1 {}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{}",
            reply.status, reply.body
        )
        .unwrap();
    }

    /// Requests received by a fake server, in order.
    type Requests = Arc<Mutex<Vec<Request>>>;

    fn lines(requests: &Requests) -> Vec<String> {
        let requests = requests.lock().unwrap();
        requests
            .iter()
            .map(|request| request.line.clone())
            .collect()
    }

    /// A client for a fake server which gives `replies` to the requests it gets,
    /// for tokens and from the API, in order. Returns the client and the requests
    /// the server received.
    fn fake_api(replies: Vec<Reply>) -> (Igdb, Requests) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Requests::default();
        let received = Arc::clone(&requests);
        std::thread::spawn(move || {
            for reply in replies {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let request = read_request(&mut reader);
                // Recorded before answering, so the client can't finish first.
                received.lock().unwrap().push(request);
                respond(reader.get_mut(), &reply);
            }
        });

        let client = client_builder(CONNECT_TIMEOUT, REQUEST_TIMEOUT).no_proxy();
        // The strings are gone by the time the client makes a request.
        let (id, secret) = (String::from("id"), String::from(SECRET));
        let igdb = Igdb::build(id.as_str().into(), secret.as_str().into(), client)
            .unwrap()
            .with_api_url(&format!("http://{address}/v4"))
            .unwrap()
            .with_token_url(&format!("http://{address}/token"))
            .unwrap();
        (igdb, requests)
    }

    const TOKEN: &str = r#"{"access_token":"abc","expires_in":3600}"#;
    const API: &str = "POST /v4/games HTTP/1.1";
    const AUTH: &str = "POST /token HTTP/1.1";

    fn token_reply() -> Reply {
        Reply::new("200 OK", TOKEN)
    }

    async fn finished<T>(request: impl Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(10), request)
            .await
            .expect("the request should finish")
    }

    async fn ids(igdb: &Igdb) -> Result<Vec<u32>, Error> {
        finished(igdb.post_json("games", None)).await
    }

    fn status_of(error: &Error) -> Option<StatusCode> {
        let Error::Request(error) = error;
        error.status()
    }

    /// Makes a request that the server answers with `reply`, and checks that it's
    /// only made once.
    async fn failure_of(reply: Reply) -> Error {
        let (igdb, requests) = fake_api(vec![token_reply(), reply, Reply::new("200 OK", "[1]")]);

        let error = ids(&igdb).await.unwrap_err();

        assert_eq!(lines(&requests), [AUTH, API]);
        error
    }

    #[tokio::test]
    async fn rate_limit_and_server_errors_are_temporary() {
        for status in [
            "429 Too Many Requests",
            "500 Internal Server Error",
            "503 Service Unavailable",
        ] {
            let error = failure_of(Reply::new(status, "")).await;

            assert!(error.is_temporary(), "{status}");
        }
    }

    #[tokio::test]
    async fn rejected_request_is_not_temporary() {
        let error = failure_of(Reply::new("400 Bad Request", "")).await;

        assert_eq!(status_of(&error), Some(StatusCode::BAD_REQUEST));
        assert!(!error.is_temporary());
    }

    #[tokio::test]
    async fn broken_response_is_temporary() {
        let reply = Reply {
            cut_off: true,
            ..Reply::new("200 OK", "[1,")
        };

        let error = failure_of(reply).await;

        assert!(error.is_temporary(), "{error:?}");
    }

    #[tokio::test]
    async fn invalid_json_is_not_temporary() {
        let error = failure_of(Reply::new("200 OK", "not json")).await;

        assert!(!error.is_temporary(), "{error:?}");
    }

    #[tokio::test]
    async fn rejected_token_is_replaced() {
        let (igdb, requests) = fake_api(vec![
            token_reply(),
            Reply::new("401 Unauthorized", ""),
            token_reply(),
            Reply::new("200 OK", "[1]"),
        ]);

        let body = Some("limit 1;".to_owned());
        let ids: Vec<u32> = finished(igdb.post_json("games", body)).await.unwrap();

        assert_eq!(ids, [1]);
        assert_eq!(lines(&requests), [AUTH, API, AUTH, API]);
        let requests = requests.lock().unwrap();
        assert_eq!(requests[1].body, "limit 1;");
        assert_eq!(requests[3].body, "limit 1;");
    }

    #[tokio::test]
    async fn token_is_only_replaced_once_per_request() {
        let unauthorized = || Reply::new("401 Unauthorized", "");
        let (igdb, requests) = fake_api(vec![
            token_reply(),
            unauthorized(),
            token_reply(),
            unauthorized(),
            token_reply(),
        ]);

        let error = ids(&igdb).await.unwrap_err();

        assert_eq!(status_of(&error), Some(StatusCode::UNAUTHORIZED));
        assert!(!error.is_temporary());
        assert_eq!(lines(&requests), [AUTH, API, AUTH, API]);
        // The rejected token isn't left for the next request.
        assert!(igdb.access_token.read().await.is_none());
    }

    #[tokio::test]
    async fn token_failures_are_classified() {
        for (status, temporary) in [
            ("500 Internal Server Error", true),
            ("403 Forbidden", false),
        ] {
            let (igdb, requests) = fake_api(vec![Reply::new(status, ""), token_reply()]);

            let error = ids(&igdb).await.unwrap_err();

            assert_eq!(error.is_temporary(), temporary, "{status}");
            assert_eq!(lines(&requests), [AUTH]);
        }
    }

    #[tokio::test]
    async fn forgetting_a_token_keeps_its_replacement() {
        let cache = cache_expiring_in(Duration::from_secs(60));

        forget_token(&cache, "older").await;
        assert!(cache.read().await.is_some());

        forget_token(&cache, "cached").await;
        assert!(cache.read().await.is_none());
    }

    #[test]
    fn client_owns_its_credentials() {
        fn is_owned<T: Send + Sync + 'static>() {}
        is_owned::<Igdb>();

        let (id, secret) = (String::from("id"), String::from("secret"));
        let igdb = Igdb::new(id.as_str(), secret.as_str()).unwrap();
        drop((id, secret));
        // A clone shares the credentials and can be sent to another thread.
        std::thread::spawn(move || drop(igdb.clone()))
            .join()
            .unwrap();
    }

    #[tokio::test]
    async fn endpoints_post_their_query_with_the_credentials() {
        let empty = || Reply::new("200 OK", "[]");
        let (igdb, requests) = fake_api(vec![
            token_reply(),
            empty(),
            empty(),
            empty(),
            empty(),
            empty(),
        ]);
        let limit = |limit| Limit::new(limit).unwrap();

        let games = QueryBuilder::<Game>::new().limit(limit(1));
        finished(igdb.query(&games)).await.unwrap();
        let game_types = QueryBuilder::<GameType>::new().limit(limit(2));
        finished(igdb.query(&game_types)).await.unwrap();
        let genres = QueryBuilder::<Genre>::new().limit(limit(3));
        finished(igdb.query(&genres)).await.unwrap();
        let popularity = QueryBuilder::<PopularityPrimitive>::new().limit(limit(4));
        finished(igdb.query(&popularity)).await.unwrap();
        finished(igdb.query(&QueryBuilder::<Platform>::new()))
            .await
            .unwrap();

        let requests = requests.lock().unwrap();
        assert_eq!(requests[0].line, AUTH);
        let sent: Vec<_> = requests[1..]
            .iter()
            .map(|request| (request.line.as_str(), request.body.as_str()))
            .collect();
        assert_eq!(
            sent,
            [
                (
                    "POST /v4/games HTTP/1.1",
                    "fields name,slug,url,created_at,updated_at,checksum;limit 1;"
                ),
                (
                    "POST /v4/game_types HTTP/1.1",
                    "fields type,created_at,updated_at,checksum;limit 2;"
                ),
                ("POST /v4/genres HTTP/1.1", "fields name,checksum;limit 3;"),
                (
                    "POST /v4/popularity_primitives HTTP/1.1",
                    "fields game_id,popularity_type,value,calculated_at;limit 4;"
                ),
                ("POST /v4/platforms HTTP/1.1", "fields name,checksum;"),
            ]
        );
        for request in &requests[1..] {
            for header in ["client-id: id", "authorization: bearer abc"] {
                assert!(
                    request.headers.iter().any(|sent| sent == header),
                    "{:?}",
                    request.headers
                );
            }
        }
    }

    #[test]
    fn only_clients_given_the_same_governor_share_it() {
        let governor = Arc::new(RateLimiter::direct(IGDB_RATE_LIMIT));
        let client = || Igdb::new("id", SECRET).unwrap();

        let first = client().with_governor(Arc::clone(&governor));
        let second = client().with_governor(Arc::clone(&governor));

        assert!(Arc::ptr_eq(&first.governor, &governor));
        assert!(Arc::ptr_eq(&second.governor, &governor));
        assert!(!Arc::ptr_eq(&client().governor, &client().governor));
    }

    #[test]
    fn live_addresses_are_the_default() {
        let igdb = Igdb::new("id", SECRET).unwrap();

        assert_eq!(&*igdb.api_url, "https://api.igdb.com/v4");
        assert_eq!(&*igdb.token_url, "https://id.twitch.tv/oauth2/token");
    }

    #[test]
    fn only_the_api_address_loses_trailing_slashes() {
        for (url, api_url) in [
            ("http://localhost/v4", "http://localhost/v4"),
            ("http://localhost/v4//", "http://localhost/v4"),
            ("https://localhost:8080/", "https://localhost:8080"),
        ] {
            let igdb = Igdb::new("id", SECRET).unwrap();

            let igdb = igdb.with_api_url(url).unwrap();

            assert_eq!(&*igdb.api_url, api_url);
        }
        let igdb = Igdb::new("id", SECRET).unwrap();

        let igdb = igdb.with_token_url("http://localhost/token/").unwrap();

        assert_eq!(&*igdb.token_url, "http://localhost/token/");
    }

    #[test]
    fn unusable_addresses_are_rejected() {
        let igdb = Igdb::new("id", SECRET).unwrap();
        for url in ["", "/v4", "api.igdb.com/v4", "http://"] {
            for result in [
                igdb.clone().with_api_url(url),
                igdb.clone().with_token_url(url),
            ] {
                assert!(matches!(result, Err(BuilderError::InvalidUrl(_))), "{url}");
            }
        }
        for url in [
            "localhost:8080",
            "ftp://localhost/v4",
            "http://localhost/v4?key=value",
            "http://localhost/v4#part",
        ] {
            for result in [
                igdb.clone().with_api_url(url),
                igdb.clone().with_token_url(url),
            ] {
                assert!(matches!(result, Err(BuilderError::UnsupportedUrl)), "{url}");
            }
        }
    }

    #[tokio::test]
    async fn another_token_address_gets_its_own_token_cache() {
        let mut igdb = Igdb::new("id", SECRET).unwrap();
        igdb.access_token = Arc::new(cache_expiring_in(Duration::from_secs(60)));

        let other_api = igdb.clone().with_api_url("http://localhost/v4").unwrap();
        let other_tokens = igdb
            .clone()
            .with_token_url("http://localhost/token")
            .unwrap();

        assert!(Arc::ptr_eq(&other_api.access_token, &igdb.access_token));
        assert!(other_tokens.access_token.read().await.is_none());
        assert!(igdb.access_token.read().await.is_some());
    }

    /// A request received by a fake server.
    struct Request {
        /// Such as `POST /token HTTP/1.1`.
        line: String,
        /// In lowercase.
        headers: Vec<String>,
        body: String,
    }

    /// Reads one request.
    fn read_request(reader: &mut impl BufRead) -> Request {
        let mut request_line = String::new();
        reader.read_line(&mut request_line).unwrap();
        let mut headers = Vec::new();
        let mut length = 0;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            if header == "\r\n" {
                break;
            }
            let header = header.trim_end().to_ascii_lowercase();
            if let Some(value) = header.strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
            headers.push(header);
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        Request {
            line: request_line.trim_end().to_owned(),
            headers,
            body: String::from_utf8(body).unwrap(),
        }
    }

    /// Requests a token with a short request timeout, from a client that would
    /// otherwise wait for as long as the server keeps the connection open.
    async fn token_with_short_timeout(url: &str) -> reqwest::Error {
        let client = client_builder(CONNECT_TIMEOUT, Duration::from_millis(500))
            .no_proxy()
            .build()
            .unwrap();
        let request = request_token(&client, url, "id", SECRET);
        tokio::time::timeout(Duration::from_secs(10), request)
            .await
            .expect("the client should time out by itself")
            .unwrap_err()
    }

    async fn token_from(url: &str) -> Result<AccessTokenResponse, reqwest::Error> {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        request_token(&client, url, "id", SECRET).await
    }

    /// Checks that the error of a token request reveals nothing, and returns
    /// whether it's temporary.
    fn assert_reveals_nothing(error: reqwest::Error) -> bool {
        assert!(error.url().is_none(), "{error:?}");
        let error = Error::from(error);
        let message = error.to_string();
        assert!(!message.contains("secret"), "{message}");
        assert!(!message.contains("/token"), "{message}");
        error.is_temporary()
    }

    #[tokio::test]
    async fn token_credentials_are_sent_in_the_body() {
        let (url, server) = token_server("200 OK", r#"{"access_token":"abc","expires_in":60}"#);

        let token = token_from(&url).await.unwrap();

        assert_eq!(&*token.access_token, "abc");
        assert_eq!(token.expires_in, 60);
        let request = server.join().unwrap();
        assert_eq!(request.line, AUTH);
        assert_eq!(
            request.body,
            "client_id=id&client_secret=secret%26with%3Dreserved%2Bcharacters\
             &grant_type=client_credentials"
        );
    }

    #[tokio::test]
    async fn rejected_token_request_does_not_reveal_the_secret_or_url() {
        let (url, server) = token_server("403 Forbidden", "");

        let error = token_from(&url).await.unwrap_err();

        server.join().unwrap();
        assert!(error.is_status());
        assert!(!assert_reveals_nothing(error));
    }

    #[tokio::test]
    async fn unreadable_token_response_does_not_reveal_the_secret_or_url() {
        let (url, server) = token_server("200 OK", "not json");

        let error = token_from(&url).await.unwrap_err();

        server.join().unwrap();
        assert!(error.is_decode());
        assert!(!assert_reveals_nothing(error));
    }

    #[tokio::test]
    async fn unreachable_token_endpoint_does_not_reveal_the_secret_or_url() {
        // The listener is dropped at once, so nothing accepts connections here.
        let address = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();

        let error = token_from(&format!("http://{address}/token"))
            .await
            .unwrap_err();

        assert!(assert_reveals_nothing(error));
    }

    #[tokio::test]
    async fn unanswered_request_times_out() {
        // The system accepts connections for the listener, but nothing answers.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());

        let error = token_with_short_timeout(&url).await;

        assert!(error.is_timeout(), "{error:?}");
        assert!(assert_reveals_nothing(error));
    }

    #[tokio::test]
    async fn stalled_response_body_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        let (finish, finished) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            read_request(&mut reader);
            write!(
                reader.get_mut(),
                "HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{{\"access_token\":"
            )
            .unwrap();
            // Keeps the connection open until the sender is dropped.
            let _ = finished.recv();
        });

        let error = token_with_short_timeout(&url).await;

        drop(finish);
        server.join().unwrap();
        // A decode error shows that the headers arrived and reading the body timed out.
        assert!(error.is_decode() && error.is_timeout(), "{error:?}");
        assert!(assert_reveals_nothing(error));
    }

    /// A token request that takes a while. The first `failures` requests made fail.
    async fn slow_token_request(
        requests: &AtomicUsize,
        failures: usize,
    ) -> Result<AccessTokenResponse, &'static str> {
        let earlier = requests.fetch_add(1, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_secs(1)).await;
        if earlier < failures {
            return Err("unavailable");
        }
        Ok(AccessTokenResponse {
            access_token: "new".into(),
            expires_in: 3600,
        })
    }

    /// Calls for a token three times at once. All callers find the cache empty
    /// before any of them can refresh it.
    async fn concurrent_calls(
        requests: &AtomicUsize,
        failures: usize,
    ) -> [Result<Arc<str>, &'static str>; 3] {
        let cache = RwLock::new(None);
        let call = || cached_token(&cache, slow_token_request(requests, failures));
        // Makes the callers wait to read, so that releasing it lets them all read.
        let held = cache.write().await;
        let (first, second, third, ()) =
            tokio::join!(call(), call(), call(), async move { drop(held) });
        [first, second, third]
    }

    fn cache_expiring_in(lifetime: Duration) -> RwLock<Option<AccessToken>> {
        RwLock::new(Some(AccessToken {
            access_token: "cached".into(),
            expires_at: Instant::now() + lifetime,
        }))
    }

    #[tokio::test(start_paused = true)]
    async fn concurrent_callers_share_one_token_refresh() {
        let requests = AtomicUsize::new(0);

        let tokens = concurrent_calls(&requests, 0).await;

        for token in tokens {
            assert_eq!(token.as_deref(), Ok("new"));
        }
        assert_eq!(requests.load(Ordering::Relaxed), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_caller_tries_again_after_a_failed_refresh() {
        let requests = AtomicUsize::new(0);

        let tokens = concurrent_calls(&requests, 1).await;

        let (successes, failures): (Vec<_>, Vec<_>) = tokens.into_iter().partition(Result::is_ok);
        assert_eq!(failures, [Err("unavailable")]);
        assert_eq!(successes, [Ok("new".into()), Ok("new".into())]);
        assert_eq!(requests.load(Ordering::Relaxed), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn usable_cached_token_is_reused() {
        let cache = cache_expiring_in(Duration::from_secs(60));
        let requests = AtomicUsize::new(0);

        let token = cached_token(&cache, slow_token_request(&requests, 0)).await;

        assert_eq!(token.as_deref(), Ok("cached"));
        assert_eq!(requests.load(Ordering::Relaxed), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn token_about_to_expire_is_replaced() {
        let cache = cache_expiring_in(Duration::from_secs(4));
        let requests = AtomicUsize::new(0);

        let token = cached_token(&cache, slow_token_request(&requests, 0)).await;

        assert_eq!(token.as_deref(), Ok("new"));
        assert_eq!(requests.load(Ordering::Relaxed), 1);
    }

    /// The core fields of `Game`, which a query without chosen fields requests.
    const GAME_CORE_FIELDS: &str = "fields name,slug,url,created_at,updated_at,checksum;";

    /// The query for `builder` without its leading core fields, which tests of other
    /// clauses don't care about.
    fn after_core_fields(builder: &QueryBuilder<Game>) -> String {
        let query = builder.build();
        query
            .strip_prefix(GAME_CORE_FIELDS)
            .unwrap_or_else(|| panic!("{query:?} doesn't start with the core fields"))
            .to_owned()
    }

    #[test]
    fn query_builder_new_requests_the_core_fields() {
        let builder = QueryBuilder::<Game>::new();
        assert_eq!(builder.build(), GAME_CORE_FIELDS);
        assert_eq!(QueryBuilder::<Game>::default().build(), GAME_CORE_FIELDS);
    }

    #[test]
    fn query_builder_chosen_fields_replace_the_core_fields() {
        let name = QueryBuilder::<Game>::new().fields(&[GameFields::Name]);
        assert_eq!(name.build(), "fields name;");

        let more = name
            .clone()
            .fields(&[GameFields::Name])
            .field_path(FieldPath::nested(&GameFields::Cover, "url"));
        let query = more.build();
        assert!(query.starts_with("fields "), "{query}");
        assert!(
            query.contains("name") && query.contains("cover.url"),
            "{query}"
        );
        assert!(!query.contains("slug"), "{query}");

        let path =
            QueryBuilder::<Game>::new().field_path(FieldPath::nested(&GameFields::Cover, "url"));
        assert_eq!(path.build(), "fields cover.url;");
        assert_eq!(
            QueryBuilder::<Game>::new().all_fields().build(),
            "fields *;"
        );
    }

    #[test]
    fn query_builder_clone_keeps_the_core_fields() {
        assert_eq!(
            QueryBuilder::<Game>::new().clone().build(),
            GAME_CORE_FIELDS
        );
    }

    #[test]
    fn query_builder_all_fields() {
        let builder = QueryBuilder::<Game>::new().all_fields();
        assert_eq!(builder.build(), "fields *;");
    }

    #[test]
    fn query_builder_specific_fields() {
        let builder = QueryBuilder::<Game>::new().fields(&[
            GameFields::Id,
            GameFields::Name,
            GameFields::Rating,
        ]);
        let query = builder.build();
        assert!(query.starts_with("fields "));
        assert!(query.contains("id"));
        assert!(query.contains("name"));
        assert!(query.contains("rating"));
        assert!(query.ends_with(';'));
    }

    #[test]
    fn query_builder_exclude_fields() {
        let builder =
            QueryBuilder::<Game>::new().exclude(&[GameFields::Screenshots, GameFields::Videos]);
        let query = after_core_fields(&builder);
        assert!(query.starts_with("exclude "));
        assert!(query.contains("screenshots"));
        assert!(query.contains("videos"));
        assert!(query.ends_with(';'));
    }

    #[test]
    fn query_builder_filter_with_where_prefix() {
        let builder = QueryBuilder::<Game>::new().filter_raw("where id = 55");
        assert_eq!(after_core_fields(&builder), "where id = 55;");
    }

    #[test]
    fn query_builder_filter_without_where_prefix() {
        let builder = QueryBuilder::<Game>::new().filter_raw("id = 55");
        assert_eq!(after_core_fields(&builder), "where id = 55;");
    }

    #[test]
    fn query_builder_filter_complex() {
        let builder = QueryBuilder::<Game>::new()
            .filter_raw("first_release_date < 1234567890 & game_type = (0,4,8,9)");
        assert_eq!(
            after_core_fields(&builder),
            "where first_release_date < 1234567890 & game_type = (0,4,8,9);"
        );
    }

    #[test]
    fn query_builder_filter_typed() {
        use crate::filter::Condition;
        let id = igdb_types::GameId(std::num::NonZeroU32::new(55).unwrap());
        let f = Condition::<Game>::eq(GameFields::id, id);
        let builder = QueryBuilder::<Game>::new().filter(&f);
        assert_eq!(after_core_fields(&builder), "where id = 55;");
    }

    #[test]
    fn query_builder_field_path() {
        use crate::filter::FieldPath;
        let builder = QueryBuilder::<Game>::new()
            .field_path(FieldPath::nested(&GameFields::Cover, "image_id"));
        let query = builder.build();
        assert!(query.contains("cover.image_id"), "query: {query}");
    }

    #[test]
    fn query_builder_limit() {
        let builder = QueryBuilder::<Game>::new().limit(Limit::new(100).unwrap());
        assert_eq!(after_core_fields(&builder), "limit 100;");
    }

    #[test]
    fn query_builder_offset() {
        let builder = QueryBuilder::<Game>::new().offset(50);
        assert_eq!(after_core_fields(&builder), "offset 50;");
    }

    #[test]
    fn query_builder_sort_asc() {
        let builder = QueryBuilder::<Game>::new().sort_asc(&GameFields::Id);
        assert_eq!(after_core_fields(&builder), "sort id asc;");
    }

    #[test]
    fn query_builder_sort_desc() {
        let builder = QueryBuilder::<Game>::new().sort_desc(&GameFields::Rating);
        assert_eq!(after_core_fields(&builder), "sort rating desc;");
    }

    #[test]
    fn query_builder_search_without_column() {
        let builder = QueryBuilder::<Game>::new().search("Zelda");
        assert_eq!(after_core_fields(&builder), "search \"Zelda\";");
    }

    #[test]
    fn query_builder_search_with_column() {
        let builder = QueryBuilder::<Game>::new().search_column(&GameFields::Name, "Zelda");
        assert_eq!(after_core_fields(&builder), "search name \"Zelda\";");
    }

    #[test]
    fn query_builder_search_escapes_quotes_and_backslashes() {
        for (text, rendered) in [
            (r#"a "quoted" name"#, r#"search "a \"quoted\" name";"#),
            (r"Evo\Wave", r#"search "Evo\\Wave";"#),
            (r"trailing\", r#"search "trailing\\";"#),
            // Text that looks escaped already is still taken as it is.
            (r#"a\"b"#, r#"search "a\\\"b";"#),
            (
                r#"zelda"; offset 3; search "zelda"#,
                r#"search "zelda\"; offset 3; search \"zelda";"#,
            ),
        ] {
            let builder = QueryBuilder::<Game>::new().search(text);

            assert_eq!(after_core_fields(&builder), rendered, "{text}");
        }
    }

    #[test]
    fn query_builder_search_keeps_other_characters() {
        let text = "Pokémon: 'A' & B | (C); *~%\n\t";

        let builder = QueryBuilder::<Game>::new().search(text);

        assert_eq!(after_core_fields(&builder), format!("search \"{text}\";"));
    }

    #[test]
    fn query_builder_search_column_escapes_text() {
        let builder = QueryBuilder::<Game>::new().search_column(&GameFields::Name, r#"a"\b"#);

        assert_eq!(after_core_fields(&builder), r#"search name "a\"\\b";"#);
    }

    #[test]
    fn query_builder_complex_query() {
        let builder = QueryBuilder::<Game>::new()
            .fields(&[GameFields::Id, GameFields::Name, GameFields::Rating])
            .exclude(&[GameFields::Screenshots])
            .filter_raw("rating > 80")
            .limit(Limit::new(50).unwrap())
            .offset(10)
            .sort_desc(&GameFields::Rating);
        let query = builder.build();

        assert!(query.contains("fields "));
        assert!(query.contains("id"));
        assert!(query.contains("name"));
        assert!(query.contains("rating"));
        assert!(query.contains("exclude screenshots;"));
        assert!(query.contains("where rating > 80;"));
        assert!(query.contains("limit 50;"));
        assert!(query.contains("offset 10"));
        assert!(query.contains("sort rating desc;"));
    }

    #[test]
    fn query_builder_all_fields_overrides_specific_fields() {
        let builder = QueryBuilder::<Game>::new()
            .fields(&[GameFields::Id, GameFields::Name])
            .all_fields();
        assert_eq!(builder.build(), "fields *;");
    }

    #[test]
    fn limit_new_zero_is_none() {
        assert!(Limit::new(0).is_none());
    }

    #[test]
    fn limit_new_one_is_some() {
        assert!(Limit::new(1).is_some());
        assert_eq!(Limit::new(1).unwrap().get(), 1);
    }

    #[test]
    fn limit_new_max_is_some() {
        assert!(Limit::new(500).is_some());
        assert_eq!(Limit::new(500).unwrap().get(), 500);
    }

    #[test]
    fn limit_new_above_max_is_none() {
        assert!(Limit::new(501).is_none());
    }

    #[test]
    fn limit_constants() {
        assert_eq!(Limit::MIN.get(), 1);
        assert_eq!(Limit::MAX.get(), 500);
    }
}
