//! Test helpers: a tiny local HTTP server and a skip-if-no-Chrome guard.

#![allow(dead_code)]

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// Serve `html` for every request on 127.0.0.1; returns the base URL.
pub async fn serve(html: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    html.len(),
                    html
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}/")
}

/// Generate a page with `n` list items and some interactive controls.
pub fn big_page(n: usize) -> String {
    let mut s = String::from(
        "<!doctype html><html><head><title>big</title></head><body><main><h1>Orders</h1><input placeholder=search><ul>",
    );
    for i in 0..n {
        s.push_str(&format!(
            "<li><span>Order #{i}</span> <button>View</button></li>"
        ));
    }
    s.push_str("</ul></main></body></html>");
    s
}

pub fn chrome_available() -> bool {
    let ok = sable_cdp::find_chrome().is_some();
    if !ok {
        eprintln!("skipping: no Chrome found (set SABLE_CHROME)");
    }
    ok
}
