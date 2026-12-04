//! URL normalization, filename derivation, and HTTP fetching.

use std::time::Duration;

use reqwest::Client;
use tracing::{debug, instrument};
use url::Url;

use crate::error::FetchError;

const CHROME_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
    AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Normalizes a user-provided URL string, prepending `https://` if no scheme
/// is present and validating it with [`Url::parse`].
pub fn fix_url(raw: &str) -> Result<String, FetchError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(FetchError::EmptyUrl);
    }

    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };

    let parsed = Url::parse(&with_scheme)?;
    Ok(parsed.to_string())
}

/// Returns `true` if the URL path points directly to a Markdown (`.md` or `.mdx`) file.
pub fn is_raw_md(url: &str) -> bool {
    let path = Url::parse(url)
        .map(|parsed| parsed.path().to_ascii_lowercase())
        .unwrap_or_else(|_| {
            url.split(['?', '#'])
                .next()
                .unwrap_or(url)
                .to_ascii_lowercase()
        });

    path.ends_with(".md") || path.ends_with(".mdx")
}

/// Derives a sanitized `.md` filename from a URL for the Save dialog.
pub fn file_name(url: &str) -> String {
    let raw_stem = Url::parse(url)
        .ok()
        .and_then(|parsed| {
            let last_seg = parsed
                .path_segments()
                .and_then(|segments| segments.filter(|s| !s.is_empty()).next_back())
                .map(str::to_string);

            last_seg.or_else(|| parsed.host_str().map(str::to_string))
        })
        .unwrap_or_else(|| "page".to_string());

    let without_ext = raw_stem
        .strip_suffix(".html")
        .or_else(|| raw_stem.strip_suffix(".htm"))
        .or_else(|| raw_stem.strip_suffix(".mdx"))
        .or_else(|| raw_stem.strip_suffix(".md"))
        .unwrap_or(&raw_stem);

    let sanitized: String = without_ext
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();

    let trimmed = sanitized.trim_matches('-');
    if trimmed.is_empty() {
        "page.md".to_string()
    } else {
        format!("{trimmed}.md")
    }
}

/// Fetches the given URL over HTTP(S) using a Chrome User-Agent.
///
/// Returns `(final_url, response_body)` after following redirects.
#[instrument(skip_all, fields(url = %url))]
pub async fn fetch_html(url: &str) -> Result<(String, String), FetchError> {
    let client = Client::builder()
        .user_agent(CHROME_USER_AGENT)
        .timeout(REQUEST_TIMEOUT)
        .build()?;

    debug!("sending HTTP GET request");
    let response = client.get(url).send().await?;
    let final_url = response.url().to_string();
    let status = response.status();

    if !status.is_success() {
        return Err(FetchError::HttpStatus {
            status,
            url: final_url,
        });
    }

    let body = response.text().await?;
    debug!(bytes = body.len(), final_url = %final_url, "fetched response body");
    Ok((final_url, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fix_url_prepends_https_when_missing() {
        let fixed = fix_url("example.com/blog").unwrap();
        assert_eq!(fixed, "https://example.com/blog");
    }

    #[test]
    fn fix_url_preserves_http_and_https() {
        assert_eq!(
            fix_url("http://localhost:3000/test").unwrap(),
            "http://localhost:3000/test"
        );
        assert_eq!(
            fix_url("  https://rust-lang.org  ").unwrap(),
            "https://rust-lang.org/"
        );
    }

    #[test]
    fn fix_url_rejects_empty_and_invalid() {
        assert!(matches!(fix_url("   "), Err(FetchError::EmptyUrl)));
        assert!(matches!(
            fix_url("http://[::1"),
            Err(FetchError::InvalidUrl(_))
        ));
    }

    #[test]
    fn is_raw_md_detects_md_and_mdx() {
        assert!(is_raw_md("https://example.com/README.md"));
        assert!(is_raw_md("https://example.com/docs/intro.MDX?raw=1#top"));
        assert!(!is_raw_md("https://example.com/docs/intro.html"));
        assert!(!is_raw_md("https://example.com/md"));
    }

    #[test]
    fn file_name_derives_clean_md_name() {
        assert_eq!(file_name("https://example.com/blog/my-post/"), "my-post.md");
        assert_eq!(file_name("https://example.com/guide.html"), "guide.md");
        assert_eq!(file_name("https://example.com/"), "example-com.md");
        assert_eq!(file_name("https://example.com/README.md"), "README.md");
    }
}
