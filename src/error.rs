//! Typed error definitions for OpenScraper.

use thiserror::Error;

/// Top-level error returned by scraping workflows.
#[derive(Debug, Error)]
pub enum ScrapeError {
    /// Failure while fetching or validating a remote URL.
    #[error(transparent)]
    Fetch(#[from] FetchError),

    /// Failure while converting HTML into Markdown.
    #[error(transparent)]
    Convert(#[from] ConvertError),

    /// Failure while running or reading from the interactive WebView preview.
    #[error(transparent)]
    Preview(#[from] PreviewError),
}

/// Errors produced during URL normalization and HTTP fetching.
#[derive(Debug, Error)]
pub enum FetchError {
    /// The user supplied an empty or whitespace-only URL.
    #[error("URL cannot be empty")]
    EmptyUrl,

    /// The URL could not be parsed.
    #[error("invalid URL: {0}")]
    InvalidUrl(#[from] url::ParseError),

    /// Failed to construct or execute the HTTP request.
    #[error("HTTP request failed: {0}")]
    Request(#[from] reqwest::Error),

    /// The server responded with a non-success HTTP status code.
    #[error("HTTP {status} for {url}")]
    HttpStatus {
        /// The HTTP status code returned by the server.
        status: reqwest::StatusCode,
        /// The final URL that returned the error status.
        url: String,
    },
}

/// Errors produced while parsing or converting HTML to Markdown.
#[derive(Debug, Error)]
pub enum ConvertError {
    /// The base URL provided for resolving relative links was invalid.
    #[error("invalid base URL: {0}")]
    InvalidBaseUrl(#[from] url::ParseError),

    /// A built-in CSS selector failed to compile.
    #[error("invalid CSS selector '{selector}': {reason}")]
    InvalidSelector {
        /// The selector string that failed to parse.
        selector: &'static str,
        /// The parser error message.
        reason: String,
    },
}

/// Errors produced by the interactive WebView preview process.
#[derive(Debug, Error)]
pub enum PreviewError {
    /// Could not locate the current executable to spawn the preview subprocess.
    #[error("failed to resolve current executable path: {0}")]
    ExecutablePath(#[source] std::io::Error),

    /// Could not spawn the preview subprocess.
    #[error("failed to spawn preview process: {0}")]
    Spawn(#[source] std::io::Error),

    /// The preview subprocess exited with a non-zero status code.
    #[error("preview process exited with status {status:?}")]
    ProcessFailed {
        /// Process exit code, if available.
        status: Option<i32>,
    },

    /// The user closed the preview window without clicking Done.
    #[error("preview closed before scraping")]
    Cancelled,

    /// The preview subprocess finished without writing captured HTML.
    #[error("preview returned empty output")]
    EmptyOutput,

    /// Filesystem I/O failure while reading or writing preview output.
    #[error("preview I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Failed to create the native OS window for the preview.
    #[error("failed to create preview window: {0}")]
    WindowBuild(String),

    /// Failed to initialize the WebView inside the preview window.
    #[error("failed to create preview WebView: {0}")]
    WebViewBuild(String),
}
