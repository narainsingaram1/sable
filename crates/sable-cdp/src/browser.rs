//! Launching / connecting to Chromium and handing out isolated pages.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
};

use crate::{
    cdp::{browser, target},
    conn::Connection,
    error::{CdpError, Result},
    page::Page,
};

/// Flags that strip background work Chrome does for humans, not agents.
const DEFAULT_ARGS: &[&str] = &[
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-background-networking",
    "--disable-background-timer-throttling",
    "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding",
    "--disable-breakpad",
    "--disable-component-update",
    "--disable-default-apps",
    "--disable-extensions",
    "--disable-sync",
    "--disable-dev-shm-usage",
    "--disable-features=Translate,MediaRouter,OptimizationHints",
    "--metrics-recording-only",
    "--mute-audio",
    "--password-store=basic",
    "--use-mock-keychain",
    "--hide-scrollbars",
];

#[derive(Debug, Clone)]
pub struct LaunchOptions {
    /// Chrome / Chromium / chrome-headless-shell binary. Defaults to
    /// `$SABLE_CHROME`, then well-known install locations.
    pub executable: Option<PathBuf>,
    pub headless: bool,
    pub window: (u32, u32),
    pub extra_args: Vec<String>,
    pub launch_timeout: Duration,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            executable: None,
            headless: true,
            window: (1280, 800),
            // Extra flags from the environment, e.g. `--no-sandbox` in
            // containers / CI where Chrome's sandbox can't start.
            extra_args: std::env::var("SABLE_CHROME_ARGS")
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_string)
                .collect(),
            launch_timeout: Duration::from_secs(20),
        }
    }
}

/// Locate a Chromium-family binary.
pub fn find_chrome() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("SABLE_CHROME") {
        return Some(PathBuf::from(p));
    }
    const MAC: &[&str] = &[
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
    ];
    if let Some(p) = MAC.iter().map(Path::new).find(|p| p.exists()) {
        return Some(p.to_path_buf());
    }
    const NAMES: &[&str] = &[
        "chrome-headless-shell",
        "google-chrome-stable",
        "google-chrome",
        "chromium",
        "chromium-browser",
    ];
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .flat_map(|dir| NAMES.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

/// A running (or connected) browser.
pub struct Browser {
    conn: Connection,
    ws_url: String,
    child: Option<Child>,
    _profile: Option<tempfile::TempDir>,
}

impl Browser {
    /// Spawn a fresh browser with a throwaway profile.
    pub async fn launch(opts: LaunchOptions) -> Result<Self> {
        let exe = opts
            .executable
            .clone()
            .or_else(find_chrome)
            .ok_or_else(|| CdpError::Launch("no Chrome found; set SABLE_CHROME".into()))?;
        let profile = tempfile::Builder::new()
            .prefix("sable-profile-")
            .tempdir()?;

        let mut cmd = Command::new(&exe);
        cmd.args(DEFAULT_ARGS)
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .arg("--remote-debugging-port=0")
            .arg(format!("--window-size={},{}", opts.window.0, opts.window.1))
            .args(&opts.extra_args);
        if opts.headless {
            cmd.arg("--headless");
        }
        cmd.arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .map_err(|e| CdpError::Launch(format!("spawning {}: {e}", exe.display())))?;
        let stderr = child.stderr.take().expect("stderr piped");
        let mut lines = BufReader::new(stderr).lines();

        let ws_url = tokio::time::timeout(opts.launch_timeout, async {
            while let Some(line) = lines.next_line().await? {
                if let Some(url) = line.strip_prefix("DevTools listening on ") {
                    return Ok(url.trim().to_string());
                }
            }
            Err(CdpError::Launch(
                "browser exited before announcing its DevTools URL".into(),
            ))
        })
        .await
        .map_err(|_| CdpError::Timeout {
            after: opts.launch_timeout,
            what: "browser launch".into(),
        })??;

        // Keep draining stderr so Chrome never blocks on a full pipe.
        tokio::spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::trace!(target: "sable_cdp::chrome", "{line}");
            }
        });

        let conn = Connection::connect(&ws_url).await?;
        Ok(Self {
            conn,
            ws_url,
            child: Some(child),
            _profile: Some(profile),
        })
    }

    /// Attach to an already-running browser's `webSocketDebuggerUrl`.
    pub async fn connect(ws_url: &str) -> Result<Self> {
        let conn = Connection::connect(ws_url).await?;
        Ok(Self {
            conn,
            ws_url: ws_url.to_string(),
            child: None,
            _profile: None,
        })
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    pub fn ws_url(&self) -> &str {
        &self.ws_url
    }

    pub async fn version(&self) -> Result<browser::GetVersionReturns> {
        self.conn
            .execute(&browser::GetVersionParams::default())
            .await
    }

    /// Open a page in a fresh, isolated browser context (own cookies,
    /// storage and cache). Contexts are cheap compared with new processes.
    pub async fn new_page(&self) -> Result<Page> {
        let ctx = self
            .conn
            .execute(&target::CreateBrowserContextParams {
                dispose_on_detach: Some(true),
                ..Default::default()
            })
            .await?
            .browser_context_id;
        let mut create = target::CreateTargetParams::new("about:blank".into());
        create.browser_context_id = Some(ctx.clone());
        let target_id = self.conn.execute(&create).await?.target_id;
        let mut attach = target::AttachToTargetParams::new(target_id.clone());
        attach.flatten = Some(true);
        let session_id = self.conn.execute(&attach).await?.session_id;
        Page::init(self.conn.session(Some(session_id)), target_id, Some(ctx)).await
    }

    /// Ask the browser to exit, then reap the process.
    pub async fn close(mut self) -> Result<()> {
        let _ = tokio::time::timeout(
            Duration::from_secs(2),
            self.conn.execute(&browser::CloseParams::default()),
        )
        .await;
        if let Some(mut child) = self.child.take() {
            if tokio::time::timeout(Duration::from_secs(3), child.wait())
                .await
                .is_err()
            {
                let _ = child.kill().await;
            }
        }
        Ok(())
    }
}
