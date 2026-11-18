//! Golden + behavioural tests for the observation compiler against real Chrome.
//!
//! Snapshots live in `tests/snapshots/`. Review changes with `cargo insta review`.

use std::{path::PathBuf, time::Duration};

use sable_cdp::{Browser, Page};
use sable_observe::{BuildOptions, PageIr, RenderOptions, Scope, compile, delta};

fn fixture(name: &str) -> String {
    let p: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "fixtures", name]
        .iter()
        .collect();
    format!("file://{}", p.display())
}

fn full() -> RenderOptions {
    RenderOptions {
        scope: Scope::Full,
        ..Default::default()
    }
}

async fn observe(page: &Page) -> PageIr {
    // Let scripts that build the page finish.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let cap = page.capture().await.unwrap();
    compile(&cap, &BuildOptions::default())
}

/// Replace ids with stable placeholders so snapshots don't churn when the
/// hashing scheme changes; ids get their own stability tests below.
fn redact_ids(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let (mut i, mut copied) = (0, 0);
    while i < b.len() {
        if b[i] == b'['
            && i + 6 < b.len()
            && b"abfoc".contains(&b[i + 1])
            && b[i + 2..i + 6].iter().all(|c| c.is_ascii_alphanumeric())
            && matches!(b[i + 6], b' ' | b']')
        {
            out.push_str(&s[copied..i + 2]);
            out.push_str("____");
            i += 6;
            copied = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&s[copied..]);
    out
}

macro_rules! need_chrome {
    () => {
        if sable_cdp::find_chrome().is_none() {
            eprintln!("skipping: no Chrome");
            return;
        }
    };
}

async fn snapshot_of(file: &str) -> String {
    let browser = Browser::launch(Default::default()).await.unwrap();
    let page = browser.new_page().await.unwrap();
    page.navigate(&fixture(file)).await.unwrap();
    let ir = observe(&page).await;
    let r = ir.render(&full());
    browser.close().await.unwrap();
    // Drop the file:// path from the header (machine specific).
    let body = r.lines.join("\n");
    redact_ids(&format!("@page {:?}\n{body}", ir.title))
}

#[tokio::test(flavor = "multi_thread")]
async fn golden_form() {
    need_chrome!();
    insta::assert_snapshot!(snapshot_of("form.html").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn golden_table() {
    need_chrome!();
    insta::assert_snapshot!(snapshot_of("table.html").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn golden_hidden() {
    need_chrome!();
    insta::assert_snapshot!(snapshot_of("hidden.html").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn golden_modal() {
    need_chrome!();
    insta::assert_snapshot!(snapshot_of("modal.html").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn golden_composed() {
    need_chrome!();
    insta::assert_snapshot!(snapshot_of("composed.html").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn hidden_content_and_secrets_never_leak() {
    need_chrome!();
    let browser = Browser::launch(Default::default()).await.unwrap();
    let page = browser.new_page().await.unwrap();
    page.navigate(&fixture("hidden.html")).await.unwrap();
    let text = observe(&page).await.render(&full()).text();
    for leaked in [
        "DisplayNone",
        "VisibilityHidden",
        "OpacityZero",
        "InTemplate",
        "secret",
        "csrf",
    ] {
        assert!(!text.contains(leaked), "{leaked} leaked:\n{text}");
    }
    assert!(
        text.contains("Visible") && text.contains("Shown inside hidden"),
        "{text}"
    );

    page.navigate(&fixture("form.html")).await.unwrap();
    let text = observe(&page).await.render(&full()).text();
    assert!(!text.contains("hunter2"), "password leaked:\n{text}");
    assert!(text.contains("••••"));
    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn modal_scopes_observation_and_marks_background_covered() {
    need_chrome!();
    let browser = Browser::launch(Default::default()).await.unwrap();
    let page = browser.new_page().await.unwrap();
    page.navigate(&fixture("modal.html")).await.unwrap();
    let ir = observe(&page).await;

    let focused = ir.render(&full()).text();
    assert!(focused.contains("@modal"), "{focused}");
    assert!(
        focused.contains("\"Cancel\"") && !focused.contains("Delete project"),
        "{focused}"
    );

    let all = ir
        .render(&RenderOptions {
            focus_modal: false,
            ..full()
        })
        .text();
    let bg = ir
        .controls
        .iter()
        .find(|c| c.name == "Delete project")
        .unwrap();
    assert!(
        bg.covered,
        "background button should be covered by the backdrop:\n{all}"
    );
    let cancel = ir.controls.iter().find(|c| c.name == "Cancel").unwrap();
    assert!(!cancel.covered, "dialog button must not be covered");
    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn iframe_and_shadow_content_with_page_coordinates() {
    need_chrome!();
    let browser = Browser::launch(Default::default()).await.unwrap();
    let page = browser.new_page().await.unwrap();
    page.navigate(&fixture("composed.html")).await.unwrap();
    let ir = observe(&page).await;
    let frame_btn = ir
        .controls
        .iter()
        .find(|c| c.name == "Frame button")
        .expect("iframe button");
    // The iframe sits ~400px down the page; its button must be translated.
    assert!(frame_btn.bounds.y > 400.0, "{:?}", frame_btn.bounds);
    assert!(ir.controls.iter().any(|c| c.name == "Shadow button"));
    assert!(
        ir.controls.iter().any(|c| c.name == "Close"),
        "icon button named by aria-label"
    );
    let card = ir
        .controls
        .iter()
        .find(|c| c.name.starts_with("Clickable card"))
        .expect("generic clickable");
    assert_eq!(card.id.chars().next(), Some('c'));
    assert!(ir.controls.iter().any(|c| c.name == "Inner link wins"));
    assert!(
        !ir.controls.iter().any(|c| c.name.contains("and text")),
        "container with an inner link must not become a clickable itself"
    );
    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn ids_survive_reload_and_row_insertion() {
    need_chrome!();
    let browser = Browser::launch(Default::default()).await.unwrap();
    let page = browser.new_page().await.unwrap();
    page.navigate(&fixture("table.html")).await.unwrap();
    let before = observe(&page).await;
    let view_1043 = before
        .controls
        .iter()
        .find(|c| c.name == "View" && c.context == "1043")
        .unwrap()
        .id
        .clone();

    page.navigate(&fixture("table.html")).await.unwrap();
    let reloaded = observe(&page).await;
    let ids = |ir: &PageIr| ir.controls.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&before), ids(&reloaded), "ids changed across reload");

    let _: serde_json::Value = page
        .evaluate(
            "document.getElementById('rows').insertAdjacentHTML('afterbegin', \
             '<tr><td>1041</td><td>Zed Young</td><td>$1.00</td><td>Paid</td><td><button>View</button></td></tr>')",
        )
        .await
        .unwrap();
    let after = observe(&page).await;
    let still = after
        .controls
        .iter()
        .find(|c| c.name == "View" && c.context == "1043")
        .unwrap();
    assert_eq!(
        still.id, view_1043,
        "inserting a row above shifted an existing id"
    );
    assert_eq!(after.controls.len(), before.controls.len() + 1);
    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn delta_after_typing_is_tiny() {
    need_chrome!();
    let browser = Browser::launch(Default::default()).await.unwrap();
    let page = browser.new_page().await.unwrap();
    page.navigate(&fixture("table.html")).await.unwrap();
    let opts = RenderOptions::default();
    let r0 = observe(&page).await.render(&opts);
    let _: serde_json::Value = page
        .evaluate("(() => { const i = document.querySelector('input'); i.value = '1043'; })()")
        .await
        .unwrap();
    let r1 = observe(&page).await.render(&opts);
    let d = delta(&r0, &r1, 0.5).expect("small change → delta");
    assert_eq!((d.changed, d.added, d.removed), (1, 0, 0), "{}", d.text);
    assert!(d.text.contains("=\"1043\""), "{}", d.text);
    let body = d.text.split_once('\n').map_or("", |(_, b)| b);
    let full_body = r1.lines.join("\n");
    assert!(
        body.len() * 3 < full_body.len(),
        "delta should be much smaller than a full observation"
    );
    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn viewport_scope_collapses_offscreen_and_follows_scroll() {
    need_chrome!();
    let browser = Browser::launch(Default::default()).await.unwrap();
    let page = browser.new_page().await.unwrap();
    page.navigate(&fixture("long.html")).await.unwrap();
    let opts = RenderOptions {
        scope: Scope::Viewport { margin: 0.0 },
        ..Default::default()
    };
    let top = observe(&page).await.render(&opts).text();
    assert!(
        top.contains("Message 0 ") && !top.contains("Message 150 "),
        "{top}"
    );
    assert!(top.contains("lines below"), "{top}");

    let _: serde_json::Value = page.evaluate("window.scrollTo(0, 6000)").await.unwrap();
    let mid = observe(&page).await.render(&opts).text();
    assert!(
        mid.contains("Message 150 ") && !mid.contains("Message 0 "),
        "{mid}"
    );
    assert!(
        mid.contains("lines above") && !mid.contains("h1 Inbox"),
        "{mid}"
    );
    browser.close().await.unwrap();
}
