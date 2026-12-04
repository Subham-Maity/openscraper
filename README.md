# OpenScraper (page2md)

A fast, native desktop web-to-Markdown scraper built in Rust with [Slint](https://slint.dev), `wry`, `tao`, and `scraper`.

## Features

- **Preview & Scrape**: Opens a native OS WebView (`WebView2` on Windows, `WKWebView` on macOS, `WebKitGTK` on Linux) in an isolated child process (`--preview`). Solve any CAPTCHA, login, or cookie wall manually, then click **"Done — scrape this page"** to auto-scroll lazy-loaded images and extract the rendered DOM.
- **Direct Fetch**: Plain HTTP fetch via `reqwest` for static pages or sites without anti-bot gates.
- **Raw Markdown Passthrough**: `.md` and `.mdx` URLs are returned as-is.
- **Clean Markdown Conversion**:
  - **Main content only** mode selects the primary content container (`main`, `article`, `[role=main]`, `.entry-content`, `.post-content`, `#content`, `.content`) and strips navigation/footer/aside chrome.
  - Resolves lazy-loaded images (`data-src`, `data-lazy-src`, `data-original`, `srcset` highest resolution) to absolute URLs.
  - Normalizes YouTube and Vimeo embeds to standard watch URLs.
  - Preserves headings, lists, blockquotes, code blocks with language tags, and Markdown tables.

## Prerequisites

- **Windows**: WebView2 runtime (preinstalled on Windows 11).
- **Linux**: `libwebkit2gtk-4.1-dev`, `libgtk-3-dev` (runtime: `libwebkit2gtk-4.1-0`, `libgtk-3-0`, `libfontconfig1`, `libxkbcommon0`, `libgl1`).
- **macOS**: Uses system `WKWebView` (no extra runtime needed).

## Building from Source

```bash
cargo build --release
```

Built with [Slint](https://slint.dev).

