//! One WebSocket per browser, many flattened target sessions on top of it.
//!
//! * Requests get a monotonically increasing id; the reader task routes each
//!   response to its waiting `oneshot` via a lock-free map.
//! * Responses are parsed once: the envelope is decoded with borrowed
//!   `RawValue`s and the `result` is deserialized straight into the command's
//!   typed `Returns`.
//! * Events are routed to a per-session broadcast channel. Sessions with no
//!   subscribers cost nothing beyond the envelope parse.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use dashmap::DashMap;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_tungstenite::tungstenite::{Message, protocol::WebSocketConfig};

use crate::{
    error::{CdpError, Result},
    protocol::{Command, Event},
};

/// Default per-command timeout.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const EVENT_BUFFER: usize = 4096;
/// Key used for events not attached to any session (browser target).
const BROWSER_KEY: &str = "";

/// An event as received from the wire. `params` is kept raw until a consumer
/// asks for a typed view, so unobserved events are never fully decoded.
#[derive(Debug)]
pub struct RawEvent {
    pub method: String,
    pub params: Box<RawValue>,
    pub session_id: Option<String>,
}

impl RawEvent {
    /// Decode as `E` if this is that event.
    pub fn parse<E: Event>(&self) -> Option<Result<E>> {
        (self.method == E::METHOD)
            .then(|| serde_json::from_str(self.params.get()).map_err(Into::into))
    }
}

#[derive(Debug, Deserialize)]
struct WireError {
    code: i64,
    message: String,
    #[serde(default)]
    data: Option<String>,
}

#[derive(Deserialize)]
struct Incoming<'a> {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default, borrow)]
    result: Option<&'a RawValue>,
    #[serde(default)]
    error: Option<WireError>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default, borrow)]
    params: Option<&'a RawValue>,
    #[serde(default, rename = "sessionId")]
    session_id: Option<String>,
}

#[derive(Serialize)]
struct Outgoing<'a, P: Serialize> {
    id: u64,
    method: &'a str,
    params: &'a P,
    #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
    session_id: Option<&'a str>,
}

type Reply = std::result::Result<Box<RawValue>, WireError>;

struct Inner {
    next_id: AtomicU64,
    pending: DashMap<u64, oneshot::Sender<Reply>>,
    routes: DashMap<String, broadcast::Sender<Arc<RawEvent>>>,
    out: mpsc::UnboundedSender<Message>,
    closed: AtomicBool,
}

impl Inner {
    fn dispatch(&self, text: &str) {
        let msg: Incoming<'_> = match serde_json::from_str(text) {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!(error = %e, "unparseable CDP message");
                return;
            }
        };
        if let Some(id) = msg.id {
            if let Some((_, tx)) = self.pending.remove(&id) {
                let reply = match (msg.error, msg.result) {
                    (Some(err), _) => Err(err),
                    (None, Some(r)) => Ok(r.to_owned()),
                    (None, None) => Ok(RawValue::from_string("{}".into()).expect("valid json")),
                };
                let _ = tx.send(reply);
            }
            return;
        }
        let Some(method) = msg.method else { return };
        let key = msg.session_id.as_deref().unwrap_or(BROWSER_KEY);
        let Some(route) = self.routes.get(key) else {
            return;
        };
        if route.receiver_count() == 0 {
            return;
        }
        let params = msg
            .params
            .map(|p| p.to_owned())
            .unwrap_or_else(|| RawValue::from_string("{}".into()).expect("valid json"));
        let _ = route.send(Arc::new(RawEvent {
            method,
            params,
            session_id: msg.session_id,
        }));
    }

    fn shutdown(&self) {
        self.closed.store(true, Ordering::SeqCst);
        // Dropping the senders wakes every waiter with `Closed`.
        self.pending.clear();
        self.routes.clear();
    }
}

/// A connection to a browser's DevTools endpoint. Cheap to clone.
#[derive(Clone)]
pub struct Connection {
    inner: Arc<Inner>,
}

impl Connection {
    pub async fn connect(ws_url: &str) -> Result<Self> {
        let mut cfg = WebSocketConfig::default();
        // DOM snapshots of large pages are tens of MB in a single frame.
        cfg.max_message_size = Some(512 << 20);
        cfg.max_frame_size = Some(512 << 20);
        let (ws, _) = tokio_tungstenite::connect_async_with_config(ws_url, Some(cfg), true).await?;
        let (mut sink, mut stream) = ws.split();
        let (out, mut rx) = mpsc::unbounded_channel::<Message>();

        let inner = Arc::new(Inner {
            next_id: AtomicU64::new(1),
            pending: DashMap::new(),
            routes: DashMap::new(),
            out,
            closed: AtomicBool::new(false),
        });

        tokio::spawn(async move {
            while let Some(m) = rx.recv().await {
                if sink.send(m).await.is_err() {
                    break;
                }
            }
            let _ = sink.close().await;
        });

        let weak = Arc::downgrade(&inner);
        tokio::spawn(async move {
            while let Some(msg) = stream.next().await {
                let Some(inner) = weak.upgrade() else { return };
                match msg {
                    Ok(Message::Text(t)) => inner.dispatch(t.as_str()),
                    Ok(Message::Binary(b)) => match std::str::from_utf8(&b) {
                        Ok(s) => inner.dispatch(s),
                        Err(_) => tracing::warn!("non-utf8 binary CDP frame"),
                    },
                    Ok(Message::Close(_)) => break,
                    Ok(_) => {}
                    Err(e) => {
                        tracing::debug!(error = %e, "CDP socket error");
                        break;
                    }
                }
            }
            if let Some(inner) = weak.upgrade() {
                inner.shutdown();
            }
        });

        Ok(Self { inner })
    }

    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::SeqCst)
    }

    /// Send any method with any params and get the raw result.
    pub async fn call_raw<P: Serialize>(
        &self,
        method: &str,
        params: &P,
        session_id: Option<&str>,
        timeout: Duration,
    ) -> Result<Box<RawValue>> {
        if self.is_closed() {
            return Err(CdpError::Closed);
        }
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let text = serde_json::to_string(&Outgoing {
            id,
            method,
            params,
            session_id,
        })?;
        let (tx, rx) = oneshot::channel();
        self.inner.pending.insert(id, tx);
        if self.is_closed() || self.inner.out.send(Message::Text(text.into())).is_err() {
            self.inner.pending.remove(&id);
            return Err(CdpError::Closed);
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(raw))) => Ok(raw),
            Ok(Ok(Err(e))) => Err(CdpError::Protocol {
                method: method.to_string(),
                code: e.code,
                message: e.message,
                data: e.data,
            }),
            Ok(Err(_)) => Err(CdpError::Closed),
            Err(_) => {
                self.inner.pending.remove(&id);
                Err(CdpError::Timeout {
                    after: timeout,
                    what: method.to_string(),
                })
            }
        }
    }

    /// Execute a typed command on the browser target.
    pub async fn execute<C: Command>(&self, cmd: &C) -> Result<C::Returns> {
        self.session(None).execute(cmd).await
    }

    /// A handle for a target session (`None` = the browser itself).
    pub fn session(&self, session_id: Option<String>) -> Session {
        Session {
            conn: self.clone(),
            id: session_id.map(Arc::from),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    fn subscribe(&self, key: &str) -> broadcast::Receiver<Arc<RawEvent>> {
        self.inner
            .routes
            .entry(key.to_string())
            .or_insert_with(|| broadcast::channel(EVENT_BUFFER).0)
            .subscribe()
    }

    /// Stop routing events for a session that has gone away.
    pub fn forget_session(&self, session_id: &str) {
        self.inner.routes.remove(session_id);
    }
}

/// A target session multiplexed over a [`Connection`].
#[derive(Clone)]
pub struct Session {
    conn: Connection,
    id: Option<Arc<str>>,
    timeout: Duration,
}

impl Session {
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    pub fn with_timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }

    pub async fn execute<C: Command>(&self, cmd: &C) -> Result<C::Returns> {
        let raw = self
            .conn
            .call_raw(C::METHOD, cmd, self.id(), self.timeout)
            .await?;
        Ok(serde_json::from_str(raw.get())?)
    }

    /// Like [`execute`](Self::execute) but returns the undecoded JSON, useful
    /// for measuring payload sizes or deferring decode.
    pub async fn execute_raw<C: Command>(&self, cmd: &C) -> Result<Box<RawValue>> {
        self.conn
            .call_raw(C::METHOD, cmd, self.id(), self.timeout)
            .await
    }

    /// Subscribe to this session's events. Subscribe *before* triggering the
    /// action whose events you want, to avoid races.
    pub fn events(&self) -> EventStream {
        EventStream {
            rx: self.conn.subscribe(self.id().unwrap_or(BROWSER_KEY)),
        }
    }
}

/// Events for one session.
pub struct EventStream {
    rx: broadcast::Receiver<Arc<RawEvent>>,
}

impl EventStream {
    pub async fn next(&mut self) -> Result<Arc<RawEvent>> {
        loop {
            match self.rx.recv().await {
                Ok(ev) => return Ok(ev),
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!(skipped = n, "event subscriber lagged");
                }
                Err(broadcast::error::RecvError::Closed) => return Err(CdpError::Closed),
            }
        }
    }

    /// Wait for the next event of type `E` that satisfies `pred`.
    pub async fn wait_for<E: Event>(
        &mut self,
        timeout: Duration,
        pred: impl Fn(&E) -> bool,
    ) -> Result<E> {
        let fut = async {
            loop {
                let ev = self.next().await?;
                if let Some(parsed) = ev.parse::<E>() {
                    let e = parsed?;
                    if pred(&e) {
                        return Ok(e);
                    }
                }
            }
        };
        tokio::time::timeout(timeout, fut)
            .await
            .map_err(|_| CdpError::Timeout {
                after: timeout,
                what: E::METHOD.to_string(),
            })?
    }
}
