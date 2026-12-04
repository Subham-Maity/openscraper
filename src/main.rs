#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod converter;
mod error;
mod fetcher;
mod preview;

use std::sync::Arc;

use slint::ComponentHandle;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use crate::error::ScrapeError;

slint::include_modules!();

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    // intentionally ignored: subscriber may already be initialized in tests
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

async fn scrape_page(
    raw_url: String,
    use_preview: bool,
    main_only: bool,
) -> Result<(String, String), ScrapeError> {
    let url = fetcher::fix_url(&raw_url)?;

    if fetcher::is_raw_md(&url) {
        let (final_url, body) = fetcher::fetch_html(&url).await?;
        return Ok((final_url, body));
    }

    let (final_url, html) = if use_preview {
        preview::preview_html(&url).await?
    } else {
        fetcher::fetch_html(&url).await?
    };

    let markdown = converter::html_to_markdown(&html, &final_url, main_only)?;
    Ok((final_url, markdown))
}

fn main() {
    init_tracing();

    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--preview") {
        if let (Some(url), Some(out_path)) = (args.get(2), args.get(3)) {
            info!(url = %url, "starting WebView preview");
            preview::run_preview(url, out_path);
        }
        error!("--preview requires <url> and <out_path> arguments");
        std::process::exit(2);
    }

    let runtime =
        Arc::new(tokio::runtime::Runtime::new().expect("failed to initialize Tokio runtime"));

    let ui = App::new().expect("failed to initialize Slint UI");

    {
        let ui_weak = ui.as_weak();
        let rt = Arc::clone(&runtime);
        ui.on_scrape(move |raw_url, use_preview| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };

            let main_only = ui.get_main_only();
            ui.set_busy(true);
            ui.set_has_error(false);
            ui.set_status(if use_preview {
                "Opening browser preview…".into()
            } else {
                "Fetching page…".into()
            });

            let ui_weak_done = ui.as_weak();
            let url_owned = raw_url.to_string();

            rt.spawn(async move {
                let result = scrape_page(url_owned, use_preview, main_only).await;
                // intentionally ignored: UI may have been closed before task completed
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = ui_weak_done.upgrade() else {
                        return;
                    };
                    ui.set_busy(false);
                    match result {
                        Ok((final_url, md)) => {
                            let chars = md.len();
                            ui.set_has_error(false);
                            ui.set_output(md.into());
                            ui.set_status(format!("Scraped {chars} chars from {final_url}").into());
                        }
                        Err(err) => {
                            error!(error = %err, "scrape failed");
                            ui.set_has_error(true);
                            ui.set_status(format!("Error: {err}").into());
                        }
                    }
                });
            });
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_save(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };

            let content = ui.get_output().to_string();
            if content.is_empty() {
                return;
            }

            let suggested = fetcher::file_name(&ui.get_url());
            let Some(path) = rfd::FileDialog::new()
                .set_file_name(&suggested)
                .add_filter("Markdown", &["md"])
                .save_file()
            else {
                return;
            };

            match std::fs::write(&path, content) {
                Ok(()) => {
                    ui.set_has_error(false);
                    ui.set_status(format!("Saved to {}", path.display()).into());
                }
                Err(err) => {
                    error!(error = %err, path = %path.display(), "failed to save markdown");
                    ui.set_has_error(true);
                    ui.set_status(format!("Save failed: {err}").into());
                }
            }
        });
    }

    ui.run().expect("failed to run Slint event loop");
}
