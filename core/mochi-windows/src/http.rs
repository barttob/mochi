//! Plain HTTP GET for Custom Bits.

use std::sync::mpsc;
use std::time::Duration;

use windows::Foundation::Uri;
use windows::Web::Http::Filters::{HttpBaseProtocolFilter, HttpCacheReadBehavior};
use windows::Web::Http::HttpClient;
use windows::core::HSTRING;

/// A GET request in flight. Dropping it cancels the request; `done` then still runs, with an error.
pub struct Fetch {
    cancel: Box<dyn Fn()>,
}

impl Fetch {
    /// Starts fetching `url` as text, bypassing the cache. `done` runs once, on a Windows thread-pool thread, with
    /// the body or a short reason; it must not block.
    pub fn start(url: &str, done: impl FnOnce(Result<String, String>) + Send + 'static) -> Result<Self, String> {
        let scheme = url.split_once("://").map(|(scheme, _)| scheme.to_ascii_lowercase());
        if !matches!(scheme.as_deref(), Some("http" | "https")) {
            return Err(format!("not an http or https address: {url}"));
        }
        let start = || -> crate::Result<_> {
            let filter = HttpBaseProtocolFilter::new()?;
            filter.CacheControl()?.SetReadBehavior(HttpCacheReadBehavior::NoCache)?;
            let client = HttpClient::Create(&filter)?;
            client.DefaultRequestHeaders()?.UserAgent()?.TryParseAdd(&HSTRING::from("MochiShell"))?;
            let operation = client.GetStringAsync(&Uri::CreateUri(&HSTRING::from(url))?)?;
            operation.when(move |result| done(result.map(|body| body.to_string_lossy()).map_err(|e| reason(&e))))?;
            Ok(operation)
        };
        let operation = start().map_err(|e| reason(&e))?;
        Ok(Self {
            cancel: Box::new(move || {
                // Fails only when the request has already finished.
                let _ = operation.Cancel();
            }),
        })
    }
}

impl Drop for Fetch {
    fn drop(&mut self) {
        (self.cancel)();
    }
}

/// Fetches `url` as text, waiting at most `timeout`; cancels the request when time runs out.
pub fn get(url: &str, timeout: Duration) -> Result<String, String> {
    let (tx, rx) = mpsc::channel();
    let fetch = Fetch::start(url, move |result| {
        let _ = tx.send(result);
    })?;
    let result = rx.recv_timeout(timeout).unwrap_or_else(|_| Err(format!("no answer within {} s", timeout.as_secs())));
    drop(fetch);
    result
}

/// The first line of Windows' message, or the error code when there is none.
fn reason(error: &crate::Error) -> String {
    let message = error.message();
    match message.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(line) => line.to_string(),
        None => format!("error {:#010x}", error.code().0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_other_schemes() {
        assert!(get("file:///C:/Windows/win.ini", Duration::from_secs(1)).is_err());
        assert!(get("not a url", Duration::from_secs(1)).is_err());
    }
}
