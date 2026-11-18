//! Print the compiled observation for a URL (or local HTML file).
//!
//! ```text
//! cargo run --release -p sable-observe --example observe -- https://news.ycombinator.com
//! cargo run --release -p sable-observe --example observe -- --full page.html
//! ```

use sable_cdp::Browser;
use sable_observe::{RenderOptions, Scope, compile, estimate_image_tokens, estimate_tokens};

#[tokio::main]
async fn main() -> sable_cdp::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let full = args.iter().any(|a| a == "--full");
    args.retain(|a| a != "--full");
    let target = args
        .first()
        .cloned()
        .unwrap_or_else(|| "https://example.com".into());
    let url = if std::path::Path::new(&target).exists() {
        format!("file://{}", std::fs::canonicalize(&target)?.display())
    } else {
        target
    };

    let browser = Browser::launch(Default::default()).await?;
    let page = browser.new_page().await?;
    page.navigate(&url).await?;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let cap = page.capture().await?;
    let ir = compile(&cap, &Default::default());
    let opts = RenderOptions {
        scope: if full {
            Scope::Full
        } else {
            Scope::Viewport { margin: 0.5 }
        },
        ..Default::default()
    };
    let r = ir.render(&opts);
    let text = r.text();
    println!("{text}\n");

    let ax_json = serde_json::to_string(&cap.ax)?.len();
    eprintln!(
        "compile {:.1} ms | {} dom nodes, {} controls | IR ≈{} tok ({} chars) vs raw AX JSON ≈{} tok vs screenshot ≈{} tok",
        ir.stats.compile.as_secs_f64() * 1e3,
        ir.stats.dom_nodes,
        ir.stats.controls,
        estimate_tokens(&text),
        text.len(),
        ax_json / 4,
        estimate_image_tokens(ir.viewport.0, ir.viewport.1),
    );
    browser.close().await
}
