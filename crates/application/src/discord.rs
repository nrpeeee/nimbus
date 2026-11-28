use discord_rich_presence::{
    activity::{self, ActivityType},
    DiscordIpc, DiscordIpcClient,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::runtime::Handle;
use tokio::sync::watch;
use std::thread::JoinHandle;
use tokio::time::timeout;

const MAX_TEXT_LEN: usize = 128;
const MAX_URL_LEN: usize = 256;
const TIMESTAMP_DRIFT_TOLERANCE_SECS: u64 = 2;
const RECONNECT_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackState {
    pub title: String,
    pub poster_url: Option<String>,
    pub elapsed_secs: u64,
    pub duration_secs: u64,
    pub is_playing: bool,
}

#[derive(Debug, Clone)]
pub struct DiscordRpcConfig {
    pub app_id: String,
    pub app_name: String,
    pub default_image_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RpcState {
    Active(PlaybackState),
    Cleared,
}

#[derive(PartialEq, Eq)]
struct AppliedActivity {
    title: String,
    poster_url: Option<String>,
    start_secs: u64,
    end_secs: Option<u64>,
}

pub struct DiscordRpc {
    tx: Option<watch::Sender<RpcState>>,
    worker: Option<JoinHandle<()>>,
}

impl DiscordRpc {
    /// Must be called from within an active Tokio runtime context.
    pub fn new(config: DiscordRpcConfig) -> Self {
        let (tx, rx) = watch::channel(RpcState::Cleared);
        let handle = Handle::current();

        // Its own thread: the worker lives as long as the app, and would otherwise hold one of the runtime's
        // blocking-pool threads for all that time.
        let worker = std::thread::Builder::new()
            .name("discord-rpc".into())
            .spawn(move || run_worker(handle, config, rx))
            .map_err(|e| tracing::warn!("Discord Rich Presence couldn't start its thread: {e}"))
            .ok();

        Self {
            tx: Some(tx),
            worker,
        }
    }

    pub fn update(&self, state: PlaybackState) {
        if let Some(tx) = &self.tx {
            let next = if state.is_playing {
                RpcState::Active(state)
            } else {
                RpcState::Cleared
            };
            let _ = tx.send(next);
        }
    }

    pub fn clear(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(RpcState::Cleared);
        }
    }

    /// Signals the worker to exit and awaits final IPC cleanup.
    pub async fn shutdown(mut self) {
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            // The worker exits as soon as the sender is gone; joining waits for its last IPC cleanup.
            let _ = tokio::task::spawn_blocking(move || worker.join()).await;
        }
    }
}

impl Drop for DiscordRpc {
    fn drop(&mut self) {
        // Dropping the sender wakes `rx.changed().await` with `RecvError`,
        // triggering activity cleanup and socket closure in the worker.
        self.tx.take();
    }
}

fn run_worker(handle: Handle, config: DiscordRpcConfig, mut rx: watch::Receiver<RpcState>) {
    let mut client = match DiscordIpcClient::new(&config.app_id) {
        Ok(c) => c,
        Err(e) => {
            // No client means no presence; updates sent to the closed channel are simply dropped.
            tracing::warn!("Discord Rich Presence unavailable: {e}");
            return;
        }
    };
    let mut connected = client.connect().is_ok();
    let mut last_applied: Option<AppliedActivity> = None;

    loop {
        // `timeout()` has to be created inside the runtime (it registers a timer when built), so build it inside the
        // async block: this thread isn't a runtime thread, and building it outside panics "no reactor running".
        let current_state = match handle.block_on(async { timeout(RECONNECT_INTERVAL, rx.changed()).await }) {
            // New state received; `borrow_and_update` reads the latest value
            // and marks it as seen so intermediate updates are skipped.
            Ok(Ok(())) => rx.borrow_and_update().clone(),

            // `DiscordRpc` was dropped or `shutdown()` was called.
            Ok(Err(_)) => break,

            // Timeout elapsed with no new updates: retry connection if disconnected,
            // and apply any pending active state once connected.
            Err(_) => {
                if !connected {
                    connected = client.connect().is_ok();
                }
                if connected && last_applied.is_none() {
                    rx.borrow_and_update().clone()
                } else {
                    continue;
                }
            }
        };

        match current_state {
            RpcState::Cleared => {
                last_applied = None;
                if connected && client.clear_activity().is_err() {
                    connected = client.reconnect().is_ok();
                }
            }
            RpcState::Active(state) => {
                if !connected {
                    connected = client.connect().is_ok();
                    if !connected {
                        continue;
                    }
                }

                let now_secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();

                let effective_elapsed = if state.duration_secs > 0 {
                    state.elapsed_secs.min(state.duration_secs)
                } else {
                    state.elapsed_secs
                };

                let start_secs = now_secs.saturating_sub(effective_elapsed);
                let end_secs = (state.duration_secs > 0)
                    .then(|| start_secs.saturating_add(state.duration_secs));

                let candidate = AppliedActivity {
                    title: truncate_utf8(&state.title, MAX_TEXT_LEN).to_owned(),
                    poster_url: state.poster_url.filter(|u| is_safe_image_url(u)),
                    start_secs,
                    end_secs,
                };

                if is_duplicate(&last_applied, &candidate) {
                    continue;
                }

                if client.set_activity(build_activity(&candidate, &config)).is_ok() {
                    last_applied = Some(candidate);
                } else {
                    // The connection to Discord dropped: reconnect and send it again straight away, rather than
                    // waiting for the next update or the periodic retry.
                    connected = client.reconnect().is_ok();
                    last_applied = if connected && client.set_activity(build_activity(&candidate, &config)).is_ok() {
                        Some(candidate)
                    } else {
                        None
                    };
                }
            }
        }
    }

    if connected {
        let _ = client.clear_activity();
        let _ = client.close();
    }
}

/// Discord's servers fetch this address, so it has to be a plain https link with a host and no credentials in it.
fn is_safe_image_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    url.len() <= MAX_URL_LEN && !host.is_empty() && !host.contains('@') && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Discord shows the registered application's name ("Nimbus") as the activity name; 0.2 can't set it.
fn build_activity<'a>(candidate: &'a AppliedActivity, config: &'a DiscordRpcConfig) -> activity::Activity<'a> {
    let mut timestamps = activity::Timestamps::new().start(candidate.start_secs.min(i64::MAX as u64) as i64);
    if let Some(end) = candidate.end_secs {
        timestamps = timestamps.end(end.min(i64::MAX as u64) as i64);
    }
    let assets = match &candidate.poster_url {
        Some(url) => activity::Assets::new().large_image(url).large_text(&candidate.title),
        None => activity::Assets::new().large_image(&config.default_image_key).large_text(&config.app_name),
    };
    activity::Activity::new().activity_type(ActivityType::Watching).details(&candidate.title).timestamps(timestamps).assets(assets)
}

fn truncate_utf8(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

fn is_duplicate(prev: &Option<AppliedActivity>, next: &AppliedActivity) -> bool {
    let Some(prev) = prev else {
        return false;
    };
    // The end moves when the length turns out different from what was first reported.
    let end_matches = match (prev.end_secs, next.end_secs) {
        (Some(a), Some(b)) => a.abs_diff(b) <= TIMESTAMP_DRIFT_TOLERANCE_SECS,
        (None, None) => true,
        _ => false,
    };
    prev.title == next.title
        && prev.poster_url == next.poster_url
        && end_matches
        && prev.start_secs.abs_diff(next.start_secs) <= TIMESTAMP_DRIFT_TOLERANCE_SECS
}