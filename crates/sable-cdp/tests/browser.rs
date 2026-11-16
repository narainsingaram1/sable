//! End-to-end tests against a real headless Chrome.

mod support;

use sable_cdp::{Browser, CaptureMode, CdpError, cdp::runtime};

const PAGE: &str = r#"<!doctype html><html><head><title>Sable test</title></head>
<body><main><h1>Hello</h1>
<label for=q>Search</label><input id=q value="abc">
<button id=go onclick="document.title='clicked'">Go</button>
<div style="display:none">hidden</div></main></body></html>"#;

#[tokio::test(flavor = "multi_thread")]
async fn launch_navigate_evaluate_capture_screenshot() {
    if !support::chrome_available() {
        return;
    }
    let url = support::serve(PAGE).await;
    let browser = Browser::launch(Default::default()).await.unwrap();

    let v = browser.version().await.unwrap();
    assert!(v.product.contains("Chrome"), "{}", v.product);

    let page = browser.new_page().await.unwrap();
    let nav = page.navigate(&url).await.unwrap();
    assert!(!nav.frame_id.is_empty());

    let title: String = page.evaluate("document.title").await.unwrap();
    assert_eq!(title, "Sable test");
    let sum: i64 = page.evaluate("Promise.resolve(20 + 22)").await.unwrap();
    assert_eq!(sum, 42);

    let cap = page.capture().await.unwrap();
    assert!(
        cap.dom_node_count() > 10,
        "dom nodes = {}",
        cap.dom_node_count()
    );
    assert!(cap.layout_node_count() > 0);
    assert!(
        cap.layout_node_count() < cap.dom_node_count(),
        "display:none nodes have no layout"
    );
    assert!(cap.ax_node_count() > 0);
    assert!(cap.timings.bytes > 0);
    assert!(cap.layout.css_layout_viewport.client_width > 0);

    let seq = page.capture_with(CaptureMode::Sequential).await.unwrap();
    assert_eq!(seq.dom_node_count(), cap.dom_node_count());

    let png = page.screenshot().await.unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");

    page.close().await.unwrap();
    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_are_isolated_contexts() {
    if !support::chrome_available() {
        return;
    }
    let url = support::serve(PAGE).await;
    let browser = Browser::launch(Default::default()).await.unwrap();
    let (a, b) = tokio::try_join!(browser.new_page(), browser.new_page()).unwrap();
    tokio::try_join!(a.navigate(&url), b.navigate(&url)).unwrap();

    let _: serde_json::Value = a
        .evaluate("localStorage.setItem('k', 'from-a')")
        .await
        .unwrap();
    let in_a: Option<String> = a.evaluate("localStorage.getItem('k')").await.unwrap();
    let in_b: Option<String> = b.evaluate("localStorage.getItem('k')").await.unwrap();
    assert_eq!(in_a.as_deref(), Some("from-a"));
    assert_eq!(in_b, None, "storage leaked across browser contexts");
    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn errors_are_typed() {
    if !support::chrome_available() {
        return;
    }
    let browser = Browser::launch(Default::default()).await.unwrap();
    let page = browser.new_page().await.unwrap();

    // Script exception.
    let err = page
        .evaluate::<serde_json::Value>("(() => { throw new Error('boom') })()")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, CdpError::Script(m) if m.contains("boom")),
        "{err:?}"
    );

    // Protocol error: bogus object id.
    let err = page
        .session()
        .execute(&runtime::ReleaseObjectParams::new("not-an-object".into()))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, CdpError::Protocol { method, .. } if method == "Runtime.releaseObject"),
        "{err:?}"
    );

    // Navigation error.
    let err = page.navigate("http://127.0.0.1:1/").await.unwrap_err();
    assert!(matches!(err, CdpError::Navigation(_)), "{err:?}");

    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn closed_connection_fails_fast() {
    if !support::chrome_available() {
        return;
    }
    let browser = Browser::launch(Default::default()).await.unwrap();
    let conn = browser.connection().clone();
    browser.close().await.unwrap();
    // Give the reader task a moment to observe the socket closing.
    for _ in 0..50 {
        if conn.is_closed() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let err = conn
        .execute(&sable_cdp::cdp::browser::GetVersionParams::default())
        .await
        .unwrap_err();
    assert!(matches!(err, CdpError::Closed), "{err:?}");
}
