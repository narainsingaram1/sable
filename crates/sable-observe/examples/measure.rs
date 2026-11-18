//! Compare observation sizes across representations on real sites.
//!
//! `cargo run --release -p sable-observe --example measure [urls…]`
//!
//! Prints a markdown table: raw HTML, raw accessibility-tree JSON, a
//! screenshot, Sable IR (viewport) and Sable IR (full page), in estimated
//! tokens, plus compile time.

use sable_cdp::Browser;
use sable_observe::{
    RenderOptions, Scope, compile, estimate_image_tokens as img_tok, estimate_tokens as tok,
};

const SITES: &[&str] = &[
    "https://example.com",
    "https://en.wikipedia.org/wiki/Rust_(programming_language)",
    "https://news.ycombinator.com",
    "https://github.com/rust-lang/rust",
    "https://docs.rs/tokio/latest/tokio/",
    "https://developer.mozilla.org/en-US/docs/Web/HTML",
    "https://www.python.org",
    "https://react.dev",
    "https://www.bbc.com/news",
    "https://www.gov.uk",
];

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
}

#[tokio::main]
async fn main() -> sable_cdp::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sites: Vec<&str> = if args.is_empty() {
        SITES.to_vec()
    } else {
        args.iter().map(String::as_str).collect()
    };
    let browser = Browser::launch(Default::default()).await?;

    println!(
        "| site | HTML | AX JSON | screenshot | **IR (viewport)** | IR (full page) | controls | compile ms |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|");
    let (mut r_html, mut r_ax, mut r_shot) = (Vec::new(), Vec::new(), Vec::new());
    for url in sites {
        let page = browser.new_page().await?;
        if let Err(e) = page.navigate(url).await {
            eprintln!("{url}: {e}");
            continue;
        }
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        let cap = page.capture().await?;
        let ir = compile(&cap, &Default::default());
        let vp = ir.render(&RenderOptions::default()).text();
        let full = ir
            .render(&RenderOptions {
                scope: Scope::Full,
                ..Default::default()
            })
            .text();
        let html: String = page.evaluate("document.documentElement.outerHTML").await?;
        let ax = serde_json::to_string(&cap.ax)?;
        let (h, a, s, v, f) = (
            tok(&html),
            tok(&ax),
            img_tok(ir.viewport.0, ir.viewport.1),
            tok(&vp),
            tok(&full),
        );
        r_html.push(h as f64 / v as f64);
        r_ax.push(a as f64 / v as f64);
        r_shot.push(s as f64 / v as f64);
        let host = url
            .trim_start_matches("https://")
            .split('/')
            .next()
            .unwrap_or(url);
        println!(
            "| {host} | {h} | {a} | {s} | **{v}** | {f} | {} | {:.1} |",
            ir.stats.controls,
            ir.stats.compile.as_secs_f64() * 1e3
        );
        page.close().await?;
    }
    println!(
        "\nMedian ratio vs IR (viewport): HTML {:.0}×, AX JSON {:.0}×, screenshot {:.1}×",
        median(r_html),
        median(r_ax),
        median(r_shot)
    );
    println!("(tokens are estimates: text ≈ chars/4, image = ⌈w/28⌉·⌈h/28⌉)");
    browser.close().await
}
