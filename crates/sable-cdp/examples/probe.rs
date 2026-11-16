//! Measure raw page-capture cost on real sites.
//!
//! ```text
//! cargo run --release -p sable-cdp --example probe            # default site list
//! cargo run --release -p sable-cdp --example probe -- https://example.com
//! SABLE_SCREENSHOTS=out cargo run ...                          # also save PNGs
//! ```
//!
//! For each URL: load time, DOMSnapshot + AX tree + layout capture time
//! (pipelined vs. sequential), raw payload size and node counts. These raw
//! payloads are what the observation compiler (week 2) has to shrink.

use std::time::Duration;

use sable_cdp::{Browser, CaptureMode, LaunchOptions};

const DEFAULT_SITES: &[&str] = &[
    "https://example.com",
    "https://en.wikipedia.org/wiki/Rust_(programming_language)",
    "https://news.ycombinator.com",
    "https://github.com/rust-lang/rust",
    "https://docs.rs/tokio/latest/tokio/",
    "https://developer.mozilla.org/en-US/docs/Web/HTML",
    "https://www.python.org",
    "https://react.dev",
    "https://stackoverflow.com/questions",
    "https://www.bbc.com/news",
];

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

#[tokio::main]
async fn main() -> sable_cdp::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let sites: Vec<&str> = if args.is_empty() {
        DEFAULT_SITES.to_vec()
    } else {
        args.iter().map(String::as_str).collect()
    };
    let shots = std::env::var("SABLE_SCREENSHOTS").ok();
    if let Some(dir) = &shots {
        std::fs::create_dir_all(dir)?;
    }

    let t = std::time::Instant::now();
    let browser = Browser::launch(LaunchOptions::default()).await?;
    let launch = t.elapsed();
    let v = browser.version().await?;
    println!("{} — launched in {:.0} ms\n", v.product, ms(launch));

    println!(
        "{:<48} {:>8} {:>9} {:>9} {:>8} {:>8} {:>8} {:>7} {:>9}",
        "url", "load ms", "cap ms", "seq ms", "raw KB", "dom", "layout", "ax", "page ms"
    );
    let (mut par, mut seq, mut pages) = (Vec::new(), Vec::new(), Vec::new());
    for (i, url) in sites.iter().enumerate() {
        let t = std::time::Instant::now();
        let page = browser.new_page().await?;
        let page_ms = ms(t.elapsed());
        let short: String = url
            .trim_start_matches("https://")
            .chars()
            .take(47)
            .collect();
        let nav = match page.navigate(url).await {
            Ok(n) => n,
            Err(e) => {
                println!("{short:<48} error: {e}");
                let _ = page.close().await;
                continue;
            }
        };
        // Warm-up capture (first snapshot pays one-time style/layout costs).
        let _ = page.capture().await?;
        let cap = page.capture_with(CaptureMode::Parallel).await?;
        let sq = page.capture_with(CaptureMode::Sequential).await?;
        println!(
            "{:<48} {:>8.0} {:>9.1} {:>9.1} {:>8.0} {:>8} {:>8} {:>7} {:>9.1}",
            short,
            ms(nav.elapsed),
            ms(cap.timings.total),
            ms(sq.timings.total),
            cap.timings.bytes as f64 / 1024.0,
            cap.dom_node_count(),
            cap.layout_node_count(),
            cap.ax_node_count(),
            page_ms,
        );
        par.push(ms(cap.timings.total));
        seq.push(ms(sq.timings.total));
        pages.push(page_ms);
        if let Some(dir) = &shots {
            std::fs::write(format!("{dir}/{i:02}.png"), page.screenshot().await?)?;
        }
        page.close().await?;
    }

    let (p, s) = (median(par), median(seq));
    println!(
        "\nmedian capture: pipelined {p:.1} ms vs sequential {s:.1} ms ({:.2}x); median new isolated page {:.1} ms",
        s / p,
        median(pages)
    );
    browser.close().await
}
