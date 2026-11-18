//! `sable-act`: execute agent action programs against a live page.
//!
//! An [`Actor`] owns a page, its latest compiled observation and a
//! [`settle::Tracker`]. [`Actor::run`] executes a [`Program`] op by op with
//! **zero model round trips in between**: element ids from the observation
//! are resolved locally, every input is preceded by an actionability check
//! (in view, stable, enabled, not covered) and followed by a quiescence wait
//! instead of a fixed sleep. The first failing op stops the program and is
//! reported with a precise reason, so the model can recover in one turn.

pub mod keys;
pub mod program;
pub mod settle;

use std::time::{Duration, Instant};

use sable_cdp::{
    CdpError, Page,
    cdp::{dom, input, page as cdp_page, runtime},
};
use sable_observe::{BuildOptions, Control, CtrlClass, PageIr, compile};
use serde::Deserialize;
use serde_json::{Value, json};

fn base64_decode(s: &str) -> Result<Vec<u8>, ActError> {
    // Minimal standard-alphabet decoder (avoids a dependency for one call).
    fn val(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a' + 26) as u32,
            b'0'..=b'9' => (c - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    }
    let bytes: Vec<u8> = s
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c).ok_or_else(|| ActError::Invalid("bad base64".into()))? << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

pub use program::{Expect, Op, Program};
pub use settle::{Profile, SettleReport, Tracker};

#[derive(Debug, thiserror::Error)]
pub enum ActError {
    #[error("unknown id {0:?} (not in the current page)")]
    UnknownId(String),
    #[error("element {0} is gone from the page")]
    Detached(String),
    #[error("{id} is not actionable: {reason}")]
    NotActionable { id: String, reason: String },
    #[error("{0} is disabled")]
    Disabled(String),
    #[error(
        "{id} ({name:?}) looks destructive; resend with \"confirm\": true if the task requires it"
    )]
    NeedsConfirm { id: String, name: String },
    #[error("{0}")]
    Invalid(String),
    #[error("expectation not met: {0}")]
    Expectation(String),
    #[error("browser: {0}")]
    Cdp(#[from] CdpError),
}

#[derive(Debug, Clone)]
pub struct ActorOptions {
    /// Upper bound on quiescence waits after each op.
    pub settle_max: Duration,
    /// How long to wait for an element to become actionable.
    pub actionable_timeout: Duration,
    /// Require `confirm: true` on clicks whose target looks destructive.
    pub confirm_destructive: bool,
    pub build: BuildOptions,
}

impl Default for ActorOptions {
    fn default() -> Self {
        Self {
            settle_max: Duration::from_secs(3),
            actionable_timeout: Duration::from_secs(2),
            confirm_destructive: true,
            build: BuildOptions::default(),
        }
    }
}

const DESTRUCTIVE: &[&str] = &[
    "delete",
    "remove",
    "destroy",
    "erase",
    "pay",
    "purchase",
    "buy",
    "place order",
    "transfer",
    "withdraw",
    "refund",
    "unsubscribe",
    "cancel subscription",
    "send",
];

fn looks_destructive(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    DESTRUCTIVE.iter().any(|w| {
        n.match_indices(w).any(|(i, _)| {
            let before = n[..i].chars().next_back();
            let after = n[i + w.len()..].chars().next();
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
    })
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct StepLog {
    pub op: &'static str,
    pub target: Option<String>,
    pub ms: f64,
    pub note: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Failure {
    pub index: usize,
    pub op: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ActReport {
    pub completed: usize,
    pub total: usize,
    pub failure: Option<Failure>,
    pub steps: Vec<StepLog>,
    pub navigated: bool,
    pub elapsed_ms: f64,
}

impl ActReport {
    pub fn ok(&self) -> bool {
        self.failure.is_none()
    }
    /// One-line summary for the model.
    pub fn summary(&self) -> String {
        match &self.failure {
            None => format!("ok: {}/{} ops", self.completed, self.total),
            Some(f) => format!(
                "stopped at op {} ({}) after {}/{} ok: {}",
                f.index + 1,
                f.op,
                self.completed,
                self.total,
                f.message
            ),
        }
    }
}

const ACTIONABLE_JS: &str = r#"async function(timeoutMs) {
  const el = this;
  const win = el.ownerDocument.defaultView;
  const raf = () => new Promise(r => win.requestAnimationFrame(() => r()));
  const describe = (e) => !e ? 'nothing' : e.tagName.toLowerCase() + (e.id ? '#' + e.id : '') +
      (typeof e.className === 'string' && e.className.trim() ? '.' + e.className.trim().split(/\s+/)[0] : '');
  if (!el.isConnected) return { status: 'detached' };
  if (el.disabled || el.getAttribute('aria-disabled') === 'true') return { status: 'disabled' };
  // Offset of this element's frame inside the top-level viewport.
  const frameOffset = () => {
    let x = 0, y = 0, w = win;
    while (w.frameElement) {
      const fr = w.frameElement.getBoundingClientRect();
      x += fr.left + w.frameElement.clientLeft; y += fr.top + w.frameElement.clientTop; w = w.parent;
    }
    return { x, y, top: w };
  };
  const deadline = performance.now() + timeoutMs;
  let last = null, status = 'not visible', scrolled = 0;
  for (;;) {
    const r = el.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) {
      const off = frameOffset();
      const inLocal = r.top >= 0 && r.left >= 0 && r.bottom <= win.innerHeight && r.right <= win.innerWidth;
      const inTop = r.top + off.y >= 0 && r.left + off.x >= 0 &&
        r.bottom + off.y <= off.top.innerHeight && r.right + off.x <= off.top.innerWidth;
      const inView = inLocal && inTop;
      if (!inView && scrolled < 3) {
        el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
        scrolled++; last = null; await raf(); continue;
      }
      const key = r.x + ',' + r.y + ',' + r.width + ',' + r.height;
      if (key === last) {
        const cx = Math.min(Math.max(r.left + r.width / 2, 0), win.innerWidth - 1);
        const cy = Math.min(Math.max(r.top + r.height / 2, 0), win.innerHeight - 1);
        let hit = el.ownerDocument.elementFromPoint(cx, cy);
        while (hit && hit.shadowRoot) {
          const inner = hit.shadowRoot.elementFromPoint(cx, cy);
          if (!inner || inner === hit) break;
          hit = inner;
        }
        const ok = hit && (hit === el || el.contains(hit) ||
          (el.labels && Array.from(el.labels).some(l => l === hit || l.contains(hit))));
        if (ok) {
          const off2 = frameOffset();
          return { status: 'ok', x: cx + off2.x, y: cy + off2.y };
        }
        status = 'covered by ' + describe(hit);
      } else {
        status = 'moving';
      }
      last = key;
    } else {
      status = 'zero-size';
    }
    if (performance.now() > deadline) return { status };
    await raf();
  }
}"#;

const FOCUS_SELECT_JS: &str = r#"function() {
  const el = this;
  el.focus();
  if (el.isContentEditable) {
    const r = el.ownerDocument.createRange(); r.selectNodeContents(el);
    const s = el.ownerDocument.defaultView.getSelection(); s.removeAllRanges(); s.addRange(r);
    return 'ce';
  }
  try { el.select(); return 'selected'; } catch (e) { return 'focused'; }
}"#;

const READ_VALUE_JS: &str =
    r#"function() { return this.isContentEditable ? this.innerText : (this.value ?? ''); }"#;

const CHECKED_JS: &str = r#"function() {
  if (typeof this.checked === 'boolean') return this.checked;
  return this.getAttribute('aria-checked') === 'true' || this.getAttribute('aria-pressed') === 'true';
}"#;

const SELECT_JS: &str = r#"function(want) {
  const el = this;
  if (el.tagName !== 'SELECT') return { err: 'not a native <select>: click it, then click the option' };
  const norm = s => (s || '').trim().toLowerCase();
  const opts = Array.from(el.options);
  const o = opts.find(o => norm(o.label) === norm(want) || norm(o.value) === norm(want))
         || opts.find(o => norm(o.label).includes(norm(want)));
  if (!o) return { err: 'no option ' + JSON.stringify(want) + '; options: ' + opts.map(o => o.label).join('|') };
  if (o.disabled) return { err: 'option ' + JSON.stringify(o.label) + ' is disabled' };
  el.focus();
  const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set;
  setter.call(el, o.value);
  el.dispatchEvent(new Event('input', { bubbles: true }));
  el.dispatchEvent(new Event('change', { bubbles: true }));
  return { ok: o.label };
}"#;

const SCROLL_TO_JS: &str = r#"function() { this.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); return true; }"#;

#[derive(Deserialize)]
struct Actionable {
    status: String,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
}

pub struct Actor {
    page: Page,
    tracker: Tracker,
    ir: Option<PageIr>,
    pub opts: ActorOptions,
}

fn is_detached(e: &CdpError) -> bool {
    matches!(e, CdpError::Protocol { message, .. }
        if message.contains("No node") || message.contains("Could not find node") || message.contains("does not belong to the document"))
}

impl Actor {
    pub async fn attach(page: Page, opts: ActorOptions) -> Result<Self, ActError> {
        let tracker = Tracker::attach(&page).await?;
        Ok(Self {
            page,
            tracker,
            ir: None,
            opts,
        })
    }

    pub fn page(&self) -> &Page {
        &self.page
    }

    pub fn into_page(self) -> Page {
        self.page
    }

    pub fn ir(&self) -> Option<&PageIr> {
        self.ir.as_ref()
    }

    /// Capture and compile the current page.
    pub async fn observe(&mut self) -> Result<&PageIr, ActError> {
        let cap = self.page.capture().await?;
        self.ir = Some(compile(&cap, &self.opts.build));
        Ok(self.ir.as_ref().expect("just set"))
    }

    pub async fn settle(&self, profile: Profile) -> SettleReport {
        self.tracker.settle(&self.page, profile).await
    }

    pub async fn navigate(&mut self, url: &str) -> Result<SettleReport, ActError> {
        self.page.navigate(url).await?;
        self.ir = None;
        Ok(self.settle(Profile::full(self.opts.settle_max)).await)
    }

    async fn resolve(&mut self, id: &str) -> Result<Control, ActError> {
        if let Some(c) = self.ir.as_ref().and_then(|ir| ir.target(id)) {
            return Ok(c.clone());
        }
        self.observe().await?;
        self.ir
            .as_ref()
            .and_then(|ir| ir.target(id))
            .cloned()
            .ok_or_else(|| ActError::UnknownId(id.to_string()))
    }

    async fn call_on(&self, c: &Control, func: &str, args: Vec<Value>) -> Result<Value, ActError> {
        let s = self.page.session();
        let resolve = dom::ResolveNodeParams {
            backend_node_id: Some(c.backend_node_id),
            object_group: Some("sable".into()),
            ..Default::default()
        };
        let obj = match s.execute(&resolve).await {
            Ok(r) => r.object,
            Err(e) if is_detached(&e) => return Err(ActError::Detached(c.id.clone())),
            Err(e) => return Err(e.into()),
        };
        let Some(object_id) = obj.object_id else {
            return Err(ActError::Detached(c.id.clone()));
        };
        let mut call = runtime::CallFunctionOnParams::new(func.to_string());
        call.object_id = Some(object_id);
        call.arguments = Some(
            args.into_iter()
                .map(|v| runtime::CallArgument {
                    value: Some(v),
                    unserializable_value: None,
                    object_id: None,
                })
                .collect(),
        );
        call.return_by_value = Some(true);
        call.await_promise = Some(true);
        let r = s.execute(&call).await?;
        if let Some(ex) = r.exception_details {
            let msg = ex.exception.and_then(|e| e.description).unwrap_or(ex.text);
            return Err(ActError::Invalid(format!(
                "script error on {}: {msg}",
                c.id
            )));
        }
        Ok(r.result.value.unwrap_or(Value::Null))
    }

    /// Scroll into view, wait until stable, verify the point hits the element.
    async fn actionable_point(&self, c: &Control) -> Result<(f64, f64), ActError> {
        let timeout = self.opts.actionable_timeout.as_millis() as u64;
        let v = self.call_on(c, ACTIONABLE_JS, vec![json!(timeout)]).await?;
        let a: Actionable =
            serde_json::from_value(v).map_err(|e| ActError::Invalid(e.to_string()))?;
        match a.status.as_str() {
            "ok" => Ok((a.x, a.y)),
            "detached" => Err(ActError::Detached(c.id.clone())),
            "disabled" => Err(ActError::Disabled(c.id.clone())),
            other => Err(ActError::NotActionable {
                id: c.id.clone(),
                reason: other.to_string(),
            }),
        }
    }

    async fn mouse(
        &self,
        kind: input::DispatchMouseEventParamsType,
        x: f64,
        y: f64,
        clicks: i64,
    ) -> Result<(), ActError> {
        let mut p = input::DispatchMouseEventParams::new(kind, x, y);
        if clicks > 0 {
            p.button = Some(input::MouseButton::Left);
            p.click_count = Some(clicks);
            p.buttons = Some(1);
        }
        self.page.session().execute(&p).await?;
        Ok(())
    }

    async fn click_at(&self, x: f64, y: f64) -> Result<(), ActError> {
        use input::DispatchMouseEventParamsType as T;
        self.mouse(T::MouseMoved, x, y, 0).await?;
        self.mouse(T::MousePressed, x, y, 1).await?;
        self.mouse(T::MouseReleased, x, y, 1).await?;
        self.tracker.poke();
        Ok(())
    }

    async fn key(
        &self,
        spec: &keys::KeySpec,
        commands: Option<Vec<String>>,
    ) -> Result<(), ActError> {
        use input::DispatchKeyEventParamsType as T;
        let s = self.page.session();
        let mut down = input::DispatchKeyEventParams::new(if spec.text.is_some() {
            T::KeyDown
        } else {
            T::RawKeyDown
        });
        down.key = Some(spec.key.clone());
        down.code = Some(spec.code.clone());
        down.windows_virtual_key_code = Some(spec.vk);
        down.modifiers = Some(spec.modifiers);
        down.text = spec.text.clone();
        down.unmodified_text = spec.text.clone();
        down.commands = commands;
        s.execute(&down).await?;
        let mut up = input::DispatchKeyEventParams::new(T::KeyUp);
        up.key = Some(spec.key.clone());
        up.code = Some(spec.code.clone());
        up.windows_virtual_key_code = Some(spec.vk);
        up.modifiers = Some(spec.modifiers);
        s.execute(&up).await?;
        self.tracker.poke();
        Ok(())
    }

    async fn insert_text(&self, text: &str) -> Result<(), ActError> {
        self.page
            .session()
            .execute(&input::InsertTextParams::new(text.to_string()))
            .await?;
        self.tracker.poke();
        Ok(())
    }

    fn check_expect(&self, ir: &PageIr, e: &Expect) -> bool {
        let needs_text = e.text.is_some() || e.gone.is_some();
        let text = if needs_text {
            ir.render(&sable_observe::RenderOptions {
                scope: sable_observe::Scope::Full,
                focus_modal: false,
                ..Default::default()
            })
            .text()
            .to_lowercase()
        } else {
            String::new()
        };
        e.text
            .as_ref()
            .is_none_or(|t| text.contains(&t.to_lowercase()))
            && e.gone
                .as_ref()
                .is_none_or(|t| !text.contains(&t.to_lowercase()))
            && e.url_contains
                .as_ref()
                .is_none_or(|u| ir.url.contains(u.as_str()))
            && e.title_contains
                .as_ref()
                .is_none_or(|t| ir.title.to_lowercase().contains(&t.to_lowercase()))
            && e.control.as_ref().is_none_or(|n| {
                let n = n.to_lowercase();
                ir.controls
                    .iter()
                    .any(|c| c.name.to_lowercase().contains(&n))
            })
    }

    async fn exec(&mut self, op: &Op) -> Result<Option<String>, ActError> {
        let full = Profile::full(self.opts.settle_max);
        let light = Profile::light(self.opts.settle_max);
        match op {
            Op::Click { id, confirm } => {
                let c = self.resolve(id).await?;
                if self.opts.confirm_destructive && !confirm && looks_destructive(&c.name) {
                    return Err(ActError::NeedsConfirm {
                        id: id.clone(),
                        name: c.name,
                    });
                }
                if c.disabled {
                    return Err(ActError::Disabled(id.clone()));
                }
                let (x, y) = self.actionable_point(&c).await?;
                self.click_at(x, y).await?;
                self.settle(full).await;
                Ok(None)
            }
            Op::Fill { id, text } => {
                let c = self.resolve(id).await?;
                if c.class != CtrlClass::Field
                    || matches!(c.role.as_str(), "checkbox" | "radio" | "switch" | "select")
                {
                    return Err(ActError::Invalid(format!(
                        "{id} is a {} — fill needs a text field",
                        c.role
                    )));
                }
                if c.disabled {
                    return Err(ActError::Disabled(id.clone()));
                }
                self.actionable_point(&c).await?;
                let mode = self.call_on(&c, FOCUS_SELECT_JS, vec![]).await?;
                if mode.as_str() == Some("focused") {
                    // Inputs like type=number can't select(): use the editing command.
                    let a = keys::parse("a").map_err(ActError::Invalid)?;
                    self.key(
                        &keys::KeySpec { text: None, ..a },
                        Some(vec!["selectAll".into()]),
                    )
                    .await?;
                }
                if text.is_empty() {
                    let bs = keys::parse("Backspace").map_err(ActError::Invalid)?;
                    self.key(&bs, None).await?;
                } else {
                    self.insert_text(text).await?;
                }
                self.settle(light).await;
                let now = self.call_on(&c, READ_VALUE_JS, vec![]).await?;
                let now = now.as_str().unwrap_or_default();
                Ok((now != text).then(|| format!("field now reads {now:?}")))
            }
            Op::Type { text } => {
                self.insert_text(text).await?;
                self.settle(light).await;
                Ok(None)
            }
            Op::Press { key } => {
                let spec = keys::parse(key).map_err(ActError::Invalid)?;
                self.key(&spec, None).await?;
                let heavy =
                    matches!(spec.key.as_str(), "Enter" | " " | "Escape") || spec.modifiers != 0;
                self.settle(if heavy { full } else { light }).await;
                Ok(None)
            }
            Op::Select { id, value } => {
                let c = self.resolve(id).await?;
                if c.disabled {
                    return Err(ActError::Disabled(id.clone()));
                }
                self.actionable_point(&c).await?;
                let r = self.call_on(&c, SELECT_JS, vec![json!(value)]).await?;
                if let Some(err) = r.get("err").and_then(Value::as_str) {
                    return Err(ActError::Invalid(format!("{id}: {err}")));
                }
                self.tracker.poke();
                self.settle(full).await;
                Ok(None)
            }
            Op::Check { id, checked } => {
                let c = self.resolve(id).await?;
                let now = self
                    .call_on(&c, CHECKED_JS, vec![])
                    .await?
                    .as_bool()
                    .unwrap_or(false);
                if now == *checked {
                    return Ok(Some("already in that state".into()));
                }
                if c.disabled {
                    return Err(ActError::Disabled(id.clone()));
                }
                let (x, y) = self.actionable_point(&c).await?;
                self.click_at(x, y).await?;
                self.settle(full).await;
                let after = self
                    .call_on(&c, CHECKED_JS, vec![])
                    .await?
                    .as_bool()
                    .unwrap_or(false);
                if after != *checked {
                    return Err(ActError::Expectation(format!("{id} did not change state")));
                }
                Ok(None)
            }
            Op::Hover { id } => {
                let c = self.resolve(id).await?;
                let (x, y) = self.actionable_point(&c).await?;
                self.mouse(input::DispatchMouseEventParamsType::MouseMoved, x, y, 0)
                    .await?;
                self.tracker.poke();
                self.settle(light).await;
                Ok(None)
            }
            Op::ScrollTo { id } => {
                let c = self.resolve(id).await?;
                self.call_on(&c, SCROLL_TO_JS, vec![]).await?;
                self.tracker.poke();
                self.settle(light).await;
                Ok(None)
            }
            Op::Scroll { dy } => {
                let (w, h) = self.ir.as_ref().map_or((800.0, 600.0), |ir| ir.viewport);
                let mut p = input::DispatchMouseEventParams::new(
                    input::DispatchMouseEventParamsType::MouseWheel,
                    w / 2.0,
                    h / 2.0,
                );
                p.delta_x = Some(0.0);
                p.delta_y = Some(*dy);
                self.page.session().execute(&p).await?;
                self.tracker.poke();
                self.settle(light).await;
                Ok(None)
            }
            Op::Navigate { url } => {
                self.navigate(url).await?;
                Ok(None)
            }
            Op::Back => {
                let s = self.page.session();
                let h = s
                    .execute(&cdp_page::GetNavigationHistoryParams::default())
                    .await?;
                let Some(prev) = h
                    .current_index
                    .checked_sub(1)
                    .and_then(|i| h.entries.get(i as usize))
                else {
                    return Err(ActError::Invalid("no previous page in history".into()));
                };
                s.execute(&cdp_page::NavigateToHistoryEntryParams::new(prev.id))
                    .await?;
                self.tracker.poke();
                self.settle(full).await;
                Ok(None)
            }
            Op::WaitFor { expect, timeout_ms } => {
                let timeout = Duration::from_millis(timeout_ms.unwrap_or(5000).min(15_000));
                let t0 = Instant::now();
                loop {
                    self.observe().await?;
                    if self.check_expect(self.ir.as_ref().expect("observed"), expect) {
                        return Ok(None);
                    }
                    if t0.elapsed() >= timeout {
                        return Err(ActError::Expectation(format!(
                            "{} within {:?}",
                            expect.describe(),
                            timeout
                        )));
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
            Op::Assert { expect } => {
                self.observe().await?;
                if self.check_expect(self.ir.as_ref().expect("observed"), expect) {
                    Ok(None)
                } else {
                    Err(ActError::Expectation(expect.describe()))
                }
            }
            Op::Wait { ms } => {
                tokio::time::sleep(Duration::from_millis((*ms).min(5000))).await;
                Ok(None)
            }
        }
    }

    // ---- Raw input (for coordinate-based baselines such as a pure
    // screenshot loop). These bypass ids, actionability and guards.

    /// Viewport screenshot as PNG (CSS-pixel sized).
    pub async fn screenshot(&self) -> Result<Vec<u8>, ActError> {
        Ok(self.page.screenshot().await?)
    }

    pub async fn raw_click(&self, x: f64, y: f64, clicks: i64) -> Result<(), ActError> {
        use input::DispatchMouseEventParamsType as T;
        self.mouse(T::MouseMoved, x, y, 0).await?;
        for n in 1..=clicks.max(1) {
            self.mouse(T::MousePressed, x, y, n).await?;
            self.mouse(T::MouseReleased, x, y, n).await?;
        }
        self.tracker.poke();
        self.settle(Profile::full(self.opts.settle_max)).await;
        Ok(())
    }

    pub async fn raw_move(&self, x: f64, y: f64) -> Result<(), ActError> {
        self.mouse(input::DispatchMouseEventParamsType::MouseMoved, x, y, 0)
            .await?;
        self.settle(Profile::light(self.opts.settle_max)).await;
        Ok(())
    }

    pub async fn raw_type(&self, text: &str) -> Result<(), ActError> {
        self.insert_text(text).await?;
        self.settle(Profile::light(self.opts.settle_max)).await;
        Ok(())
    }

    pub async fn raw_key(&self, chord: &str) -> Result<(), ActError> {
        let spec = keys::parse(chord).map_err(ActError::Invalid)?;
        self.key(&spec, None).await?;
        self.settle(Profile::full(self.opts.settle_max)).await;
        Ok(())
    }

    pub async fn raw_scroll(&self, x: f64, y: f64, dx: f64, dy: f64) -> Result<(), ActError> {
        let mut p = input::DispatchMouseEventParams::new(
            input::DispatchMouseEventParamsType::MouseWheel,
            x,
            y,
        );
        p.delta_x = Some(dx);
        p.delta_y = Some(dy);
        self.page.session().execute(&p).await?;
        self.tracker.poke();
        self.settle(Profile::light(self.opts.settle_max)).await;
        Ok(())
    }

    /// PNG crop around a control (padded), for a targeted vision fallback.
    pub async fn look(&mut self, id: &str, pad: f64) -> Result<Vec<u8>, ActError> {
        let c = self.resolve(id).await?;
        let mut p = cdp_page::CaptureScreenshotParams {
            format: Some(cdp_page::CaptureScreenshotParamsFormat::Png),
            capture_beyond_viewport: Some(true),
            ..Default::default()
        };
        p.clip = Some(cdp_page::Viewport {
            x: (c.bounds.x - pad).max(0.0),
            y: (c.bounds.y - pad).max(0.0),
            width: c.bounds.w + 2.0 * pad,
            height: c.bounds.h + 2.0 * pad,
            scale: 1.0,
        });
        let data = self.page.session().execute(&p).await?.data;
        base64_decode(&data)
    }

    /// Execute a program. Stops at the first failing op.
    pub async fn run(&mut self, prog: &Program) -> ActReport {
        let t0 = Instant::now();
        let nav0 = self.tracker.navigations();
        let mut report = ActReport {
            total: prog.ops.len(),
            ..Default::default()
        };
        for (i, op) in prog.ops.iter().enumerate() {
            let t = Instant::now();
            let nav_before = self.tracker.navigations();
            let mut result = self.exec(op).await;
            // Elements re-rendered since the observation: ids are stable, so
            // re-observe and retry once.
            if matches!(result, Err(ActError::Detached(_))) {
                self.ir = None;
                if self.observe().await.is_ok() {
                    result = self.exec(op).await;
                }
            }
            if self.tracker.navigations() != nav_before {
                self.ir = None;
            }
            let ms = t.elapsed().as_secs_f64() * 1e3;
            match result {
                Ok(note) => {
                    report.completed += 1;
                    report.steps.push(StepLog {
                        op: op.name(),
                        target: op.target().map(str::to_string),
                        ms,
                        note,
                    });
                }
                Err(e) => {
                    report.steps.push(StepLog {
                        op: op.name(),
                        target: op.target().map(str::to_string),
                        ms,
                        note: Some(e.to_string()),
                    });
                    report.failure = Some(Failure {
                        index: i,
                        op: op.name(),
                        message: e.to_string(),
                    });
                    break;
                }
            }
        }
        let _ = self
            .page
            .session()
            .execute(&runtime::ReleaseObjectGroupParams::new("sable".into()))
            .await;
        report.navigated = self.tracker.navigations() != nav0;
        report.elapsed_ms = t0.elapsed().as_secs_f64() * 1e3;
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destructive_words() {
        assert!(looks_destructive("Delete project"));
        assert!(looks_destructive("Refund order"));
        assert!(looks_destructive("Place order"));
        assert!(!looks_destructive("Payment history")); // "pay" must be a whole word
        assert!(!looks_destructive("Sender"));
        assert!(!looks_destructive("View"));
        assert!(!looks_destructive("Proceed to checkout"));
    }
}
