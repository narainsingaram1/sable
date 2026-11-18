//! End-to-end tests for the action VM against real Chrome and a local server.

use std::time::Duration;

use sable_act::{ActError, Actor, ActorOptions, Expect, Op, Program};
use sable_cdp::Browser;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const APP: &str = r#"<!doctype html><html><head><title>App</title></head><body>
<h1>App</h1>
<button id=go onclick="document.getElementById('out').textContent='Clicked!'">Go</button>
<div id=out></div>
<label>Name <input id=name oninput="document.getElementById('echo').textContent='Hello '+this.value"></label>
<span id=echo></span>
<label for=size>Size</label>
<select id=size onchange="document.getElementById('sz').textContent='Size: '+this.value">
  <option value=s>Small</option><option value=m>Medium</option><option value=l>Large</option></select>
<span id=sz></span>
<label><input type=checkbox id=agree> I agree</label>
<form onsubmit="event.preventDefault(); document.getElementById('res').textContent='Submitted '+document.getElementById('q').value">
  <input id=q aria-label=Query><button>Search</button></form>
<div id=res></div>
<button onclick="fetch('/api/slow').then(r=>r.text()).then(t=>{document.getElementById('slow').textContent=t})">Load data</button>
<div id=slow></div>
<button onclick="document.getElementById('list').innerHTML=document.getElementById('list').innerHTML">Rerender</button>
<ul id=list>
  <li>Alpha <button onclick="document.getElementById('out').textContent='Edit Alpha'">Edit</button></li>
  <li>Beta <button onclick="document.getElementById('out').textContent='Edit Beta'">Edit</button></li>
</ul>
<button onclick="document.getElementById('out').textContent='Deleted'">Delete everything</button>
<a href="/page2">Next page</a>
<iframe srcdoc="<button onclick=&quot;parent.document.getElementById('out').textContent='Frame clicked'&quot;>In frame</button>" style="border:0;height:60px"></iframe>
<div style="height:2500px"></div>
<button onclick="document.getElementById('out').textContent='Far clicked'">Far away</button>
</body></html>"#;

const PAGE2: &str = "<!doctype html><title>Page two</title><h1>Page two</h1>";

const MODAL: &str = r#"<!doctype html><title>Modal</title><body>
<button onclick="document.title='bg'">Background action</button>
<div style="position:fixed;inset:0;background:rgba(0,0,0,.4)"></div>
<div role=dialog aria-modal=true style="position:fixed;top:40px;left:40px;background:#fff;padding:20px">
<button onclick="document.title='closed'">Close dialog</button></div></body>"#;

async fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (body, ctype) = match path.as_str() {
                    "/page2" => (PAGE2.to_string(), "text/html"),
                    "/modal" => (MODAL.to_string(), "text/html"),
                    "/api/slow" => {
                        tokio::time::sleep(Duration::from_millis(400)).await;
                        ("Loaded 42 rows".to_string(), "text/plain")
                    }
                    _ => (APP.to_string(), "text/html"),
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {ctype}; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}")
}

macro_rules! need_chrome {
    () => {
        if sable_cdp::find_chrome().is_none() {
            eprintln!("skipping: no Chrome");
            return;
        }
    };
}

async fn setup(path: &str) -> (Browser, Actor, String) {
    let base = serve().await;
    let browser = Browser::launch(Default::default()).await.unwrap();
    let page = browser.new_page().await.unwrap();
    let mut actor = Actor::attach(page, ActorOptions::default()).await.unwrap();
    actor.navigate(&format!("{base}{path}")).await.unwrap();
    actor.observe().await.unwrap();
    (browser, actor, base)
}

fn id_of(actor: &Actor, name: &str) -> String {
    let ir = actor.ir().expect("observed");
    ir.controls
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| {
            panic!(
                "no control {name:?} in:\n{}",
                ir.render(&Default::default()).text()
            )
        })
        .id
        .clone()
}

fn prog(ops: Vec<Op>) -> Program {
    Program { ops }
}

fn text(t: &str) -> Expect {
    Expect {
        text: Some(t.into()),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn forms_clicks_and_keyboard() {
    need_chrome!();
    let (browser, mut actor, _) = setup("/").await;
    let (go, name, size, agree, query) = (
        id_of(&actor, "Go"),
        id_of(&actor, "Name"),
        id_of(&actor, "Size"),
        id_of(&actor, "I agree"),
        id_of(&actor, "Query"),
    );

    let r = actor
        .run(&prog(vec![
            Op::Click {
                id: go,
                confirm: false,
            },
            Op::Assert {
                expect: text("Clicked!"),
            },
            Op::Fill {
                id: name.clone(),
                text: "Ada".into(),
            },
            Op::Assert {
                expect: text("Hello Ada"),
            },
            Op::Fill {
                id: name,
                text: "Bo".into(),
            },
            Op::Assert {
                expect: Expect {
                    text: Some("Hello Bo".into()),
                    gone: Some("Hello Ada".into()),
                    ..Default::default()
                },
            },
            Op::Select {
                id: size,
                value: "Large".into(),
            },
            Op::Assert {
                expect: text("Size: l"),
            },
            Op::Check {
                id: agree.clone(),
                checked: true,
            },
            Op::Check {
                id: agree,
                checked: true,
            },
            Op::Fill {
                id: query,
                text: "rust".into(),
            },
            Op::Press {
                key: "Enter".into(),
            },
            Op::Assert {
                expect: text("Submitted rust"),
            },
        ]))
        .await;
    assert!(r.ok(), "{}\n{:#?}", r.summary(), r.steps);
    assert_eq!(r.completed, 13);
    assert_eq!(r.steps[9].note.as_deref(), Some("already in that state"));
    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn settles_on_network_instead_of_sleeping() {
    need_chrome!();
    let (browser, mut actor, _) = setup("/").await;
    let load = id_of(&actor, "Load data");
    // No wait_for: the click's quiescence wait must cover the 400 ms fetch.
    let r = actor
        .run(&prog(vec![
            Op::Click {
                id: load,
                confirm: false,
            },
            Op::Assert {
                expect: text("Loaded 42 rows"),
            },
        ]))
        .await;
    assert!(r.ok(), "{}", r.summary());
    assert!(
        r.steps[0].ms >= 400.0,
        "click returned before the fetch finished: {:?}",
        r.steps[0]
    );
    assert!(r.steps[0].ms < 2500.0, "settle overshot: {:?}", r.steps[0]);
    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn stable_ids_survive_rerender_offscreen_and_frames() {
    need_chrome!();
    let (browser, mut actor, _) = setup("/").await;
    let ir = actor.ir().unwrap();
    let edit_beta = ir
        .controls
        .iter()
        .find(|c| c.name == "Edit" && c.context.contains("Beta"))
        .unwrap()
        .id
        .clone();
    let (rerender, far, frame) = (
        id_of(&actor, "Rerender"),
        id_of(&actor, "Far away"),
        id_of(&actor, "In frame"),
    );

    let r = actor
        .run(&prog(vec![
            Op::Click {
                id: rerender,
                confirm: false,
            },
            // The old <button> node is gone; the stable id must still resolve.
            Op::Click {
                id: edit_beta,
                confirm: false,
            },
            Op::Assert {
                expect: text("Edit Beta"),
            },
            Op::Click {
                id: far,
                confirm: false,
            },
            Op::Assert {
                expect: text("Far clicked"),
            },
            Op::Click {
                id: frame,
                confirm: false,
            },
            Op::Assert {
                expect: text("Frame clicked"),
            },
        ]))
        .await;
    assert!(r.ok(), "{}\n{:#?}", r.summary(), r.steps);
    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn guards_and_failures_are_precise() {
    need_chrome!();
    let (browser, mut actor, base) = setup("/").await;
    let del = id_of(&actor, "Delete everything");

    let r = actor
        .run(&prog(vec![Op::Click {
            id: del.clone(),
            confirm: false,
        }]))
        .await;
    assert!(
        r.failure.as_ref().unwrap().message.contains("confirm"),
        "{}",
        r.summary()
    );
    let r = actor
        .run(&prog(vec![
            Op::Click {
                id: del,
                confirm: true,
            },
            Op::Assert {
                expect: text("Deleted"),
            },
        ]))
        .await;
    assert!(r.ok(), "{}", r.summary());

    let r = actor
        .run(&prog(vec![
            Op::Assert {
                expect: text("Deleted"),
            },
            Op::Click {
                id: "bzzzz".into(),
                confirm: false,
            },
            Op::Assert {
                expect: text("never reached"),
            },
        ]))
        .await;
    assert_eq!(r.completed, 1);
    let f = r.failure.unwrap();
    assert_eq!((f.index, f.op), (1, "click"));
    assert!(f.message.contains("unknown id"), "{}", f.message);

    let r = actor
        .run(&prog(vec![Op::WaitFor {
            expect: text("nope"),
            timeout_ms: Some(300),
        }]))
        .await;
    assert!(r.failure.unwrap().message.contains("expectation"));

    // Covered target: the modal backdrop intercepts the click.
    actor.navigate(&format!("{base}/modal")).await.unwrap();
    actor.observe().await.unwrap();
    let bg = id_of(&actor, "Background action");
    let close = id_of(&actor, "Close dialog");
    let r = actor
        .run(&prog(vec![Op::Click {
            id: bg,
            confirm: false,
        }]))
        .await;
    let msg = r.failure.unwrap().message;
    assert!(msg.contains("covered by div"), "{msg}");
    let r = actor
        .run(&prog(vec![Op::Click {
            id: close,
            confirm: false,
        }]))
        .await;
    assert!(r.ok(), "{}", r.summary());
    assert_eq!(
        actor
            .page()
            .evaluate::<String>("document.title")
            .await
            .unwrap(),
        "closed"
    );
    browser.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn navigation_and_history() {
    need_chrome!();
    let (browser, mut actor, _) = setup("/").await;
    let next = id_of(&actor, "Next page");
    let r = actor
        .run(&prog(vec![
            Op::Click {
                id: next,
                confirm: false,
            },
            Op::Assert {
                expect: Expect {
                    title_contains: Some("Page two".into()),
                    url_contains: Some("/page2".into()),
                    ..Default::default()
                },
            },
            Op::Back,
            Op::Assert {
                expect: Expect {
                    title_contains: Some("App".into()),
                    ..Default::default()
                },
            },
        ]))
        .await;
    assert!(r.ok(), "{}\n{:#?}", r.summary(), r.steps);
    assert!(r.navigated);
    browser.close().await.unwrap();
}

#[test]
fn error_display_is_model_friendly() {
    let e = ActError::NeedsConfirm {
        id: "b1234".into(),
        name: "Delete".into(),
    };
    assert!(e.to_string().contains("\"confirm\": true"));
}
