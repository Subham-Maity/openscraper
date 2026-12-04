//! Interactive WebView preview window for JS-rendered pages.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use tokio::process::Command;
use tracing::{debug, error, info};
use wry::WebViewBuilder;

use crate::error::PreviewError;

const PREVIEW_JS: &str = r#"
(function() {
  if (window.__openscraperInjected) return;
  window.__openscraperInjected = true;

  function ensureButton() {
    if (document.getElementById('__openscraper_done_btn')) return;
    if (!document.body) return;

    const btn = document.createElement('button');
    btn.id = '__openscraper_done_btn';
    btn.type = 'button';
    btn.textContent = '✅ Done — scrape this page';
    Object.assign(btn.style, {
      position: 'fixed',
      bottom: '20px',
      right: '20px',
      zIndex: '2147483647',
      padding: '12px 18px',
      backgroundColor: '#16a34a',
      color: '#ffffff',
      border: '2px solid #22c55e',
      borderRadius: '10px',
      fontSize: '14px',
      fontWeight: '600',
      fontFamily: 'system-ui, -apple-system, sans-serif',
      cursor: 'pointer',
      boxShadow: '0 8px 24px rgba(0, 0, 0, 0.35)'
    });

    btn.addEventListener('click', async function() {
      btn.disabled = true;
      btn.textContent = '⏳ Capturing page…';
      try {
        const step = Math.max(window.innerHeight || 600, 400);
        const maxY = Math.max(document.body.scrollHeight, document.documentElement.scrollHeight);
        for (let y = 0; y <= maxY; y += step) {
          window.scrollTo(0, y);
          await new Promise(r => setTimeout(r, 80));
        }
        window.scrollTo(0, 0);
        await new Promise(r => setTimeout(r, 150));
      } catch (_) {}

      btn.remove();
      window.ipc.postMessage(location.href + "\n" + document.documentElement.outerHTML);
    });

    document.body.appendChild(btn);
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', ensureButton);
  } else {
    ensureButton();
  }
  setInterval(ensureButton, 1000);
})();
"#;

/// Spawns a subprocess running `--preview <url> <tmp_path>` and waits for the
/// user to capture the rendered DOM.
///
/// Returns `(final_url, html)` on success.
pub async fn preview_html(url: &str) -> Result<(String, String), PreviewError> {
    let exe = std::env::current_exe().map_err(PreviewError::ExecutablePath)?;
    let tmp_path = unique_temp_path();

    info!(url = %url, tmp = %tmp_path.display(), "spawning preview subprocess");
    let status = Command::new(exe)
        .arg("--preview")
        .arg(url)
        .arg(&tmp_path)
        .status()
        .await
        .map_err(PreviewError::Spawn)?;

    let raw = match tokio::fs::read_to_string(&tmp_path).await {
        Ok(contents) => {
            // intentionally ignored: best-effort temp file cleanup
            let _ = tokio::fs::remove_file(&tmp_path).await;
            contents
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if status.success() {
                return Err(PreviewError::Cancelled);
            }
            return Err(PreviewError::ProcessFailed {
                status: status.code(),
            });
        }
        Err(err) => {
            // intentionally ignored: best-effort temp file cleanup
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(PreviewError::Io(err));
        }
    };

    if !status.success() {
        return Err(PreviewError::ProcessFailed {
            status: status.code(),
        });
    }

    if raw.trim().is_empty() {
        return Err(PreviewError::EmptyOutput);
    }

    let (final_url, html) = raw
        .split_once('\n')
        .map(|(u, h)| (u.trim().to_string(), h.to_string()))
        .unwrap_or_else(|| (url.to_string(), raw));

    debug!(final_url = %final_url, bytes = html.len(), "received preview HTML");
    Ok((final_url, html))
}

fn unique_temp_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    std::env::temp_dir().join(format!("openscraper_preview_{pid}_{nanos}.html"))
}

/// Runs the native WebView preview window for `url` and writes the captured
/// `location.href + "\n" + outerHTML` to `out_path` when the user clicks Done.
pub fn run_preview(url: &str, out_path: &str) -> ! {
    let event_loop = EventLoopBuilder::<()>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = match WindowBuilder::new()
        .with_title("OpenScraper Preview — Click Done when ready")
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(err) => {
            error!(error = %err, "failed to create preview window");
            std::process::exit(1);
        }
    };

    let out_path_owned = out_path.to_string();
    let builder = WebViewBuilder::new()
        .with_url(url)
        .with_initialization_script(PREVIEW_JS)
        .with_ipc_handler(move |req| {
            let body = req.body();
            if let Err(err) = std::fs::write(&out_path_owned, body) {
                error!(error = %err, path = %out_path_owned, "failed to write preview output");
                std::process::exit(1);
            }
            // intentionally ignored: event loop may already be exiting
            let _ = proxy.send_event(());
        });

    #[cfg(target_os = "linux")]
    let _webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().unwrap_or_else(|| {
            error!("GTK window missing default vbox");
            std::process::exit(1);
        });
        match builder.build_gtk(vbox) {
            Ok(wv) => wv,
            Err(err) => {
                error!(error = %err, "failed to build GTK WebView");
                std::process::exit(1);
            }
        }
    };

    #[cfg(not(target_os = "linux"))]
    let _webview = match builder.build(&window) {
        Ok(wv) => wv,
        Err(err) => {
            error!(error = %err, "failed to build WebView");
            std::process::exit(1);
        }
    };

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::UserEvent(()) => {
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    })
}
