//! Latency micro-benchmarks against a real headless Chrome.
//!
//! `cargo bench -p sable-cdp` — skipped automatically if no Chrome is found.

use criterion::{Criterion, criterion_group, criterion_main};
use sable_cdp::{Browser, CaptureMode, cdp::runtime};
use tokio::runtime::Runtime;

fn big_page_url(n: usize) -> String {
    let mut s = String::from(
        "<!doctype html><title>bench</title><main><h1>Orders</h1><input placeholder=search><ul>",
    );
    for i in 0..n {
        s.push_str(&format!(
            "<li><span>Order #{i}</span> <button>View</button></li>"
        ));
    }
    s.push_str("</ul></main>");
    // data: URL keeps the bench self-contained.
    format!("data:text/html;charset=utf-8,{}", s.replace('#', "%23"))
}

fn benches(c: &mut Criterion) {
    if sable_cdp::find_chrome().is_none() {
        eprintln!("skipping benches: no Chrome found (set SABLE_CHROME)");
        return;
    }
    let rt = Runtime::new().unwrap();
    let (browser, page) = rt.block_on(async {
        let b = Browser::launch(Default::default()).await.unwrap();
        let p = b.new_page().await.unwrap();
        p.navigate(&big_page_url(1000)).await.unwrap();
        (b, p)
    });

    let mut g = c.benchmark_group("cdp");
    g.bench_function("browser_get_version_rtt", |b| {
        b.to_async(&rt)
            .iter(|| async { browser.version().await.unwrap() })
    });
    let eval = runtime::EvaluateParams::new("1+1".into());
    g.bench_function("runtime_evaluate_rtt", |b| {
        b.to_async(&rt)
            .iter(|| async { page.session().execute(&eval).await.unwrap() })
    });
    g.sample_size(30);
    g.bench_function("capture_1000_items_pipelined", |b| {
        b.to_async(&rt)
            .iter(|| async { page.capture_with(CaptureMode::Parallel).await.unwrap() })
    });
    g.bench_function("capture_1000_items_sequential", |b| {
        b.to_async(&rt)
            .iter(|| async { page.capture_with(CaptureMode::Sequential).await.unwrap() })
    });
    g.bench_function("new_isolated_page", |b| {
        b.to_async(&rt)
            .iter(|| async { browser.new_page().await.unwrap().close().await.unwrap() })
    });
    g.finish();

    rt.block_on(async {
        page.close().await.unwrap();
        browser.close().await.unwrap();
    });
}

criterion_group!(cdp, benches);
criterion_main!(cdp);
