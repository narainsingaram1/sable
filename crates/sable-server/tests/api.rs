//! HTTP API round trip, in-process, against real Chrome.

use axum::{
    body::Body,
    http::{Method, Request},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn call(app: &axum::Router, method: Method, uri: &str, body: Option<Value>) -> (u16, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

const PAGE: &str = "<title>T</title><h1>Counter</h1><p id=n>Count: 0</p>\
<button onclick=\"n.textContent='Count: '+(++window.c||(window.c=1))\">Increment</button>";

#[tokio::test(flavor = "multi_thread")]
async fn session_lifecycle() {
    if sable_cdp::find_chrome().is_none() {
        eprintln!("skipping: no Chrome");
        return;
    }
    let browser = sable_cdp::Browser::launch(Default::default())
        .await
        .unwrap();
    let app = sable_server::router(sable_server::AppState::new(browser, Default::default()));

    let (s, v) = call(&app, Method::POST, "/v1/sessions", None).await;
    assert_eq!(s, 200);
    let sid = v["session_id"].as_str().unwrap().to_string();
    let url = format!("data:text/html,{}", PAGE.replace('#', "%23"));
    let (s, obs) = call(
        &app,
        Method::POST,
        &format!("/v1/sessions/{sid}/navigate"),
        Some(json!({ "url": url })),
    )
    .await;
    assert_eq!(s, 200, "{obs}");
    assert_eq!(obs["kind"], "full");
    let text = obs["text"].as_str().unwrap();
    assert!(text.contains("Count: 0"), "{text}");
    let start = text.find("[b").unwrap();
    let id = &text[start + 1..start + 6];

    let (s, r) = call(
        &app,
        Method::POST,
        &format!("/v1/sessions/{sid}/act"),
        Some(json!({ "ops": [ { "op": "click", "id": id } ] })),
    )
    .await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(r["report"]["completed"], 1, "{r}");
    assert_eq!(r["observation"]["kind"], "delta", "{r}");
    assert_eq!(r["targets"][id]["name"], "Increment", "{r}");
    let (s, c) = call(
        &app,
        Method::GET,
        &format!("/v1/sessions/{sid}/controls"),
        None,
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(c["controls"][0]["role"], "button", "{c}");
    let d = r["observation"]["text"].as_str().unwrap();
    assert!(d.contains("+ Count: 1") && d.contains("- Count: 0"), "{d}");

    let (s, r) = call(
        &app,
        Method::POST,
        &format!("/v1/sessions/{sid}/act"),
        Some(json!({ "ops": [ { "op": "click", "id": "bnope" } ] })),
    )
    .await;
    assert_eq!(s, 200);
    assert!(r["summary"].as_str().unwrap().contains("unknown id"), "{r}");

    let (s, shot) = call(
        &app,
        Method::GET,
        &format!("/v1/sessions/{sid}/screenshot"),
        None,
    )
    .await;
    assert_eq!(s, 200);
    assert!(
        shot["width"].as_u64().unwrap() > 0 && shot["png_base64"].as_str().unwrap().len() > 100
    );

    let (s, _) = call(
        &app,
        Method::POST,
        &format!("/v1/sessions/{sid}/raw"),
        Some(json!({ "type": "key", "key": "Tab" })),
    )
    .await;
    assert_eq!(s, 200);
    let (s, look) = call(
        &app,
        Method::POST,
        &format!("/v1/sessions/{sid}/look"),
        Some(json!({ "id": id })),
    )
    .await;
    assert_eq!(s, 200, "{look}");
    assert!(look["width"].as_u64().unwrap() >= 40);

    let (s, _) = call(&app, Method::DELETE, &format!("/v1/sessions/{sid}"), None).await;
    assert_eq!(s, 200);
    let (s, _) = call(
        &app,
        Method::GET,
        &format!("/v1/sessions/{sid}/observe"),
        None,
    )
    .await;
    assert_eq!(s, 404);
}
