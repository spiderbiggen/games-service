//! Retrying of failed IGDB requests.

use std::fmt::Display;
use std::time::Duration;
use tracing::warn;

/// Waits before each retry, so a request gets one more attempt than there are delays.
const IGDB_RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];

/// Makes an IGDB request, and makes it again if it fails temporarily: up to 3
/// attempts, waiting 1 and then 2 seconds between them.
///
/// `request` must be safe to repeat.
pub async fn igdb_request<T, F>(request: impl FnMut() -> F) -> Result<T, igdb::error::Error>
where
    F: Future<Output = Result<T, igdb::error::Error>>,
{
    retry(
        &IGDB_RETRY_DELAYS,
        igdb::error::Error::is_temporary,
        request,
    )
    .await
}

/// Runs `attempt` until it succeeds, it fails with an error that isn't temporary,
/// or it has been retried once after each of the `delays`.
async fn retry<T, E, F>(
    delays: &[Duration],
    is_temporary: impl Fn(&E) -> bool,
    mut attempt: impl FnMut() -> F,
) -> Result<T, E>
where
    E: Display,
    F: Future<Output = Result<T, E>>,
{
    let mut delays = delays.iter();
    loop {
        let error = match attempt().await {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        match delays.next() {
            Some(&delay) if is_temporary(&error) => {
                warn!("IGDB request failed, retrying in {delay:?}: {error}");
                tokio::time::sleep(delay).await;
            }
            _ => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::Instant;

    /// Retries attempts that give `results` in order, treating `"temporary"` errors
    /// as temporary. Returns the result and the second each attempt was made at.
    async fn run(results: &[Result<u32, &'static str>]) -> (Result<u32, &'static str>, Vec<u64>) {
        let started = Instant::now();
        let mut results = results.iter().copied();
        let mut attempts = Vec::new();
        let result = retry(
            &IGDB_RETRY_DELAYS,
            |error| *error == "temporary",
            || {
                attempts.push(started.elapsed().as_secs());
                std::future::ready(results.next().unwrap())
            },
        )
        .await;
        (result, attempts)
    }

    #[tokio::test(start_paused = true)]
    async fn success_is_not_retried() {
        assert_eq!(run(&[Ok(1)]).await, (Ok(1), vec![0]));
    }

    #[tokio::test(start_paused = true)]
    async fn temporary_failures_are_retried_after_each_delay() {
        let results = [Err("temporary"), Err("temporary"), Ok(1)];

        assert_eq!(run(&results).await, (Ok(1), vec![0, 1, 3]));
    }

    #[tokio::test(start_paused = true)]
    async fn third_temporary_failure_is_returned() {
        let results = [Err("temporary"), Err("temporary"), Err("temporary"), Ok(1)];

        assert_eq!(run(&results).await, (Err("temporary"), vec![0, 1, 3]));
    }

    #[tokio::test(start_paused = true)]
    async fn permanent_failure_is_not_retried() {
        let results = [Err("permanent"), Ok(1)];

        assert_eq!(run(&results).await, (Err("permanent"), vec![0]));
    }

    #[tokio::test(start_paused = true)]
    async fn permanent_failure_after_a_retry_is_returned() {
        let results = [Err("temporary"), Err("permanent"), Ok(1)];

        assert_eq!(run(&results).await, (Err("permanent"), vec![0, 1]));
    }
}
