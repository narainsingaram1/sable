//! `sable-cdp`: a lean, typed Chrome DevTools Protocol client.
//!
//! ```no_run
//! # async fn demo() -> sable_cdp::Result<()> {
//! let browser = sable_cdp::Browser::launch(Default::default()).await?;
//! let page = browser.new_page().await?;
//! page.navigate("https://example.com").await?;
//! let cap = page.capture().await?;
//! println!("{} DOM nodes", cap.dom_node_count());
//! # Ok(()) }
//! ```

pub mod protocol;

/// Generated bindings, one module per CDP domain.
#[allow(
    clippy::all,
    clippy::pedantic,
    non_camel_case_types,
    non_snake_case,
    rustdoc::all,
    unused_imports
)]
pub mod cdp {
    include!(concat!(env!("OUT_DIR"), "/cdp.rs"));
}

mod browser;
mod conn;
mod error;
mod page;

pub use browser::{Browser, LaunchOptions, find_chrome};
pub use conn::{Connection, DEFAULT_TIMEOUT, EventStream, RawEvent, Session};
pub use error::{CdpError, Result};
pub use page::{CaptureMode, CaptureTimings, NavigateResult, Page, PageCapture, SNAPSHOT_STYLES};
pub use protocol::{Command, Event};
