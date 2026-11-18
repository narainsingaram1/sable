//! "Is the page done reacting?" — replaces fixed sleeps.
//!
//! A page is settled when (a) no network request has been in flight or
//! started/finished for `net_quiet`, ignoring long-lived connections, and
//! (b) the DOM has not mutated for `dom_quiet`. Both signals are cheap: the
//! network side is fed by CDP events on a background task; the DOM side is a
//! `MutationObserver` that just stamps `performance.now()`.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use sable_cdp::{Page, Result, cdp::network, cdp::page as cdp_page};
use serde::Deserialize;

/// Installed on every document (including the current one).
pub const MUTATION_SCRIPT: &str = r#"(() => {
  if (window.__sable) return;
  const s = window.__sable = { n: 0, last: performance.now() };
  const mo = new MutationObserver(() => { s.n++; s.last = performance.now(); });
  mo.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
})()"#;

/// Requests open longer than this are treated as long-polls / streams.
const LONG_LIVED: Duration = Duration::from_secs(5);
const IGNORED_TYPES: &[&str] = &[
    "WebSocket",
    "EventSource",
    "Ping",
    "Media",
    "Manifest",
    "CSPViolationReport",
];

#[derive(Debug, Clone, Copy)]
pub struct Profile {
    pub net_quiet: Duration,
    pub dom_quiet: Duration,
    pub max: Duration,
}

impl Profile {
    /// After clicks, Enter, navigation: things that usually trigger work.
    pub fn full(max: Duration) -> Self {
        Self {
            net_quiet: Duration::from_millis(150),
            dom_quiet: Duration::from_millis(100),
            max,
        }
    }
    /// After typing / hovering: usually only local re-renders.
    pub fn light(max: Duration) -> Self {
        Self {
            net_quiet: Duration::from_millis(60),
            dom_quiet: Duration::from_millis(50),
            max: max.min(Duration::from_secs(1)),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SettleReport {
    pub waited: Duration,
    pub timed_out: bool,
}

#[derive(Default)]
struct NetState {
    inflight: HashMap<String, Instant>,
    last_activity: Option<Instant>,
    navigations: u64,
}

#[derive(Deserialize)]
struct ReqId {
    #[serde(rename = "requestId")]
    request_id: String,
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct FrameNav {
    frame: FrameInfo,
}
#[derive(Deserialize)]
struct FrameInfo {
    #[serde(default, rename = "parentId")]
    parent_id: Option<String>,
}

/// Tracks network + navigation activity for one page.
#[derive(Clone)]
pub struct Tracker {
    state: Arc<Mutex<NetState>>,
}

impl Tracker {
    pub async fn attach(page: &Page) -> Result<Self> {
        let state = Arc::new(Mutex::new(NetState::default()));
        let mut events = page.session().events();
        let st = state.clone();
        tokio::spawn(async move {
            while let Ok(ev) = events.next().await {
                let now = Instant::now();
                let params = ev.params.get();
                let mut s = st.lock().expect("tracker lock");
                match ev.method.as_str() {
                    "Network.requestWillBeSent" => {
                        if let Ok(r) = serde_json::from_str::<ReqId>(params) {
                            if !r
                                .kind
                                .as_deref()
                                .is_some_and(|k| IGNORED_TYPES.contains(&k))
                            {
                                s.inflight.insert(r.request_id, now);
                            }
                        }
                        s.last_activity = Some(now);
                    }
                    "Network.loadingFinished" | "Network.loadingFailed" => {
                        if let Ok(r) = serde_json::from_str::<ReqId>(params) {
                            s.inflight.remove(&r.request_id);
                        }
                        s.last_activity = Some(now);
                    }
                    "Page.frameNavigated" => {
                        if serde_json::from_str::<FrameNav>(params)
                            .is_ok_and(|f| f.frame.parent_id.is_none())
                        {
                            s.navigations += 1;
                        }
                        s.last_activity = Some(now);
                    }
                    "Page.loadEventFired" | "Page.domContentEventFired" => {
                        s.last_activity = Some(now)
                    }
                    _ => {}
                }
            }
        });
        let s = page.session();
        let enable = network::EnableParams::default();
        let mut script =
            cdp_page::AddScriptToEvaluateOnNewDocumentParams::new(MUTATION_SCRIPT.into());
        script.run_immediately = Some(true);
        tokio::try_join!(s.execute(&enable), s.execute(&script))?;
        Ok(Self { state })
    }

    pub fn navigations(&self) -> u64 {
        self.state.lock().expect("tracker lock").navigations
    }

    /// Mark "something just happened" (e.g. we dispatched input).
    pub fn poke(&self) {
        self.state.lock().expect("tracker lock").last_activity = Some(Instant::now());
    }

    fn net_quiet_for(&self) -> Option<Duration> {
        let s = self.state.lock().expect("tracker lock");
        let now = Instant::now();
        let busy = s
            .inflight
            .values()
            .any(|&t| now.duration_since(t) < LONG_LIVED);
        if busy {
            return None;
        }
        Some(
            s.last_activity
                .map_or(Duration::MAX, |t| now.duration_since(t)),
        )
    }

    /// Wait until the page is quiet (or `profile.max` elapses).
    pub async fn settle(&self, page: &Page, profile: Profile) -> SettleReport {
        let t0 = Instant::now();
        loop {
            let net_ok = self.net_quiet_for().is_some_and(|d| d >= profile.net_quiet);
            if net_ok {
                // Ask the page how long the DOM has been still. Errors mean a
                // navigation is swapping documents: not quiet yet.
                let dom_ms: Option<f64> = page
                    .evaluate("window.__sable ? performance.now() - window.__sable.last : 1e9")
                    .await
                    .ok();
                if dom_ms.is_some_and(|ms| ms >= profile.dom_quiet.as_secs_f64() * 1e3) {
                    return SettleReport {
                        waited: t0.elapsed(),
                        timed_out: false,
                    };
                }
            }
            if t0.elapsed() >= profile.max {
                return SettleReport {
                    waited: t0.elapsed(),
                    timed_out: true,
                };
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}
