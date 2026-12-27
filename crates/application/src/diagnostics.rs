//! Local crash reports that are safe to share.
//!
//! A panic writes a plain-text report to `<data dir>/crash-reports/`. Nothing
//! is uploaded anywhere; the user can copy a report from Settings and decide
//! what to do with it. Before anything is written, URLs are reduced with
//! [`nimbus_security::redact_url`] (add-on URLs can carry tokens), JWTs,
//! bearer tokens and long key-like strings are replaced, and the user's home
//! directory becomes `~`. The last 10 reports are kept.
//!
//! The same redaction covers the rest of this module: a rotating log file, and
//! the one-click diagnostic report (system and graphics information, player
//! stats, add-on health, recent logs) that the user can copy or attach to a bug
//! report.

use parking_lot::Mutex;
use regex::Regex;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const DIR: &str = "crash-reports";
const KEEP: usize = 10;

fn patterns() -> &'static [(Regex, &'static str)] {
    static P: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    P.get_or_init(|| {
        vec![
            (Regex::new(r"eyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]*").unwrap(), "<jwt>"),
            (Regex::new(r"(?i)\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]+").unwrap(), "$1 <redacted>"),
            // `Authorization: Token abc…` / `ApiKey abc…`. A credential is long; the length keeps plain sentences
            // ("token refresh failed") readable.
            (Regex::new(r"(?i)\b(token|apikey)\s+[A-Za-z0-9._~+/=-]{16,}").unwrap(), "$1 <redacted>"),
            (Regex::new(r#"(?i)((?:refresh_|access_|id_)?token|api[_-]?key|secret|password|code_verifier|device_code)(["']?\s*[:=]\s*["']?)[^\s"'&,}]+"#).unwrap(), "$1$2<redacted>"),
            (Regex::new(r"\b[A-Za-z0-9_-]{40,}\b").unwrap(), "<long-token>"),
            // Home folders, whatever the platform and however the path was written: C:\Users\name, C:\\Users\\name
            // (a path inside a debug-formatted log line has its backslashes doubled), /home/name, /Users/name.
            (Regex::new(r#"(?i)[A-Z]:(?:\\{1,2}|/)Users(?:\\{1,2}|/)[^\\/\s"'<>]+"#).unwrap(), "~"),
            (Regex::new(r#"(?:/home|/Users)/[^/\s"'<>]+"#).unwrap(), "~"),
        ]
    })
}

fn url_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r#"(?i)\b(?:https?|wss?|magnet|file)://[^\s"'<>)\]]+"#).unwrap())
}

/// Remove anything that could identify the user or unlock an account.
pub fn redact(text: &str) -> String {
    let mut out = url_re().replace_all(text, |c: &regex::Captures<'_>| nimbus_security::redact_url(&c[0])).into_owned();
    for (re, with) in patterns() {
        out = re.replace_all(&out, *with).into_owned();
    }
    for var in ["HOME", "USERPROFILE"] {
        if let Ok(home) = std::env::var(var)
            && home.len() > 3
        {
            out = out.replace(&home, "~");
            // The same folder as written inside a debug-formatted log line, with its backslashes doubled.
            let doubled = home.replace('\\', "\\\\");
            if doubled != home {
                out = out.replace(&doubled, "~");
            }
        }
    }
    out
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashReport {
    pub file: String,
    pub created_at: String,
    pub text: String,
}

fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join(DIR)
}

/// Write a report (used by the panic hook and, on Android, by the Kotlin
/// uncaught-exception handler through the same folder).
pub fn write_report(data_dir: &Path, body: &str) -> Option<PathBuf> {
    let d = dir(data_dir);
    std::fs::create_dir_all(&d).ok()?;
    let now = chrono::Utc::now();
    let path = d.join(format!("crash-{}.txt", now.format("%Y%m%d-%H%M%S%.3f")));
    let text = format!(
        "Nimbus {} crash report\nTime: {}\nPlatform: {} {}\n\n{}\n",
        crate::VERSION,
        now.to_rfc3339(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        redact(body)
    );
    std::fs::write(&path, text).ok()?;
    prune(&d);
    Some(path)
}

fn prune(d: &Path) {
    let mut files: Vec<PathBuf> = std::fs::read_dir(d)
        .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "txt")).collect())
        .unwrap_or_default();
    files.sort();
    while files.len() > KEEP {
        let _ = std::fs::remove_file(files.remove(0));
    }
}

/// Newest first.
pub fn reports(data_dir: &Path) -> Vec<CrashReport> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir(data_dir))
        .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "txt")).collect())
        .unwrap_or_default();
    files.sort();
    files.reverse();
    files
        .into_iter()
        .filter_map(|p| {
            let text = std::fs::read_to_string(&p).ok()?;
            let created_at = text.lines().find_map(|l| l.strip_prefix("Time: ")).unwrap_or_default().to_owned();
            Some(CrashReport { file: p.file_name()?.to_string_lossy().into_owned(), created_at, text })
        })
        .collect()
}

pub fn clear(data_dir: &Path) {
    let _ = std::fs::remove_dir_all(dir(data_dir));
}

/// Record panics as crash reports, then run the previous hook (which prints
/// to stderr as usual). Safe to call more than once; the last call wins.
pub fn install_panic_hook(data_dir: &Path) {
    let data_dir = data_dir.to_path_buf();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current().name().unwrap_or("unnamed").to_owned();
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".into());
        let location = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let bt = std::backtrace::Backtrace::force_capture();
        let body = format!("Panic in thread '{thread}' at {location}\n{msg}\n\nBacktrace:\n{bt}");
        write_report(&data_dir, &body);
        previous(info);
    }));
}

impl crate::AppCore {
    pub fn crash_reports(&self) -> Vec<CrashReport> {
        reports(&self.data_dir)
    }
    pub fn clear_crash_reports(&self) {
        clear(&self.data_dir)
    }
}

// ───────────────────────────── log file ─────────────────────────────

const LOG_DIR: &str = "logs";
const LOG_FILE: &str = "nimbus.log";
/// When the log passes this size it moves to `nimbus.log.1` (replacing the previous one) and starts again.
const LOG_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// The app's own log, kept on disk so a problem that happened an hour ago can still be diagnosed.
/// Two files of at most 2 MiB each, so it never grows without bound. It can contain add-on
/// addresses, which is why nothing reads it back without going through [`redact`].
pub struct RotatingLog {
    dir: PathBuf,
    state: Mutex<(Option<std::fs::File>, u64)>,
}

impl RotatingLog {
    pub fn open(data_dir: &Path) -> std::sync::Arc<Self> {
        let dir = data_dir.join(LOG_DIR);
        let _ = std::fs::create_dir_all(&dir);
        let file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(LOG_FILE)).ok();
        let size = file.as_ref().and_then(|f| f.metadata().ok()).map(|m| m.len()).unwrap_or(0);
        std::sync::Arc::new(Self { dir, state: Mutex::new((file, size)) })
    }

    fn rotate(&self, state: &mut (Option<std::fs::File>, u64)) {
        state.0 = None;
        let _ = std::fs::rename(self.dir.join(LOG_FILE), self.dir.join(format!("{LOG_FILE}.1")));
        state.0 = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join(LOG_FILE)).ok();
        state.1 = 0;
    }
}

/// `tracing_subscriber` accepts `Arc<RotatingLog>` as a log destination through this.
impl std::io::Write for &RotatingLog {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // Logging must never take the app down: a full disk or a locked file just drops the line.
        let mut state = self.state.lock();
        if state.1 + buf.len() as u64 > LOG_MAX_BYTES {
            self.rotate(&mut state);
        }
        if let Some(f) = state.0.as_mut()
            && f.write_all(buf).is_ok()
        {
            state.1 += buf.len() as u64;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(f) = self.state.lock().0.as_mut() {
            let _ = f.flush();
        }
        Ok(())
    }
}

/// The last `max_lines` lines of the log, newest last, with secrets removed. Reads at most the final 256 KiB.
pub fn log_tail(data_dir: &Path, max_lines: usize) -> String {
    use std::io::{Read, Seek, SeekFrom};
    const WINDOW: u64 = 256 * 1024;
    // The last `max_bytes` of a file, starting at a line boundary.
    let read_tail = |path: PathBuf, max_bytes: u64| -> Option<String> {
        let mut f = std::fs::File::open(path).ok()?;
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let _ = f.seek(SeekFrom::Start(len.saturating_sub(max_bytes)));
        let mut bytes = Vec::new();
        let _ = f.read_to_end(&mut bytes);
        let text = String::from_utf8_lossy(&bytes);
        if len > max_bytes {
            Some(text.split_once('\n').map_or_else(String::new, |(_, rest)| rest.to_owned())) // probably cut in half
        } else {
            Some(text.into_owned())
        }
    };
    let dir = data_dir.join(LOG_DIR);
    let current = read_tail(dir.join(LOG_FILE), WINDOW).unwrap_or_default();
    // Right after the log rotates the current file is nearly empty: carry on from the one before it.
    let combined = if (current.len() as u64) < WINDOW {
        let previous = read_tail(dir.join(format!("{LOG_FILE}.1")), WINDOW - current.len() as u64).unwrap_or_default();
        let sep = if previous.is_empty() || previous.ends_with('\n') || current.is_empty() { "" } else { "\n" };
        format!("{previous}{sep}{current}")
    } else {
        current
    };
    let lines: Vec<&str> = combined.lines().collect();
    let from = lines.len().saturating_sub(max_lines);
    redact(&lines[from..].join("\n"))
}

// ───────────────────────────── system information ─────────────────────────────

/// Run a command and return its output, giving up (and killing the child) after `limit`.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn run_with_timeout(mut cmd: std::process::Command, limit: std::time::Duration) -> Option<String> {
    use std::io::Read as _;
    use std::process::Stdio;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashing up
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    match rx.recv_timeout(limit) {
        Ok(buf) => {
            let status = child.wait().ok()?;
            (status.success() || !buf.is_empty()).then(|| String::from_utf8_lossy(&buf).trim().to_owned())
        }
        Err(_) => {
            // Too slow: stop it, so it isn't left running (the reader thread then sees the pipe close and ends).
            let _ = child.kill();
            let _ = child.wait();
            None
        }
    }
}

#[cfg(windows)]
fn platform_info() -> String {
    // One PowerShell run for everything: OS, CPU, memory, graphics adapters, this process, and how busy
    // the GPU is with this process's work (sampled over a second).
    let pid = std::process::id();
    let script = format!(
        "$ErrorActionPreference='SilentlyContinue'; \
         $o=Get-CimInstance Win32_OperatingSystem; $c=Get-CimInstance Win32_Processor | Select-Object -First 1; \
         'OS: '+$o.Caption+' '+$o.Version+' ('+$o.OSArchitecture+')'; \
         'CPU: '+$c.Name.Trim()+', '+$c.NumberOfLogicalProcessors+' threads, '+$c.LoadPercentage+'% busy'; \
         'Memory: '+[int]($o.TotalVisibleMemorySize/1024)+' MB total, '+[int]($o.FreePhysicalMemory/1024)+' MB free'; \
         Get-CimInstance Win32_VideoController | ForEach-Object {{ 'GPU: '+$_.Name+', driver '+$_.DriverVersion }}; \
         $p=Get-Process -Id {pid}; 'This app: '+[int]($p.WorkingSet64/1MB)+' MB in memory, '+[int]$p.CPU+' s of CPU time so far, '+$p.Threads.Count+' threads'; \
         $g=(Get-Counter '\\GPU Engine(*)\\Utilization Percentage' -SampleInterval 1 -MaxSamples 2 | Select-Object -Last 1).CounterSamples | Where-Object {{ $_.InstanceName -like 'pid_{pid}_*' }} | Measure-Object CookedValue -Sum; \
         'GPU use by this app (1 s sample): '+[math]::Round([double]$g.Sum,1)+'%'"
    );
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    run_with_timeout(cmd, std::time::Duration::from_secs(20)).unwrap_or_else(|| "(system information could not be collected)".into())
}

#[cfg(target_os = "linux")]
fn platform_info() -> String {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let field = |text: &str, key: &str| {
        text.lines().find_map(|l| l.strip_prefix(key)).map(|v| v.trim_start_matches([':', ' ', '\t']).trim().to_owned())
    };
    let kb = |v: Option<String>| v.and_then(|s| s.split_whitespace().next().and_then(|n| n.parse::<u64>().ok())).map(|k| k / 1024);
    let cpuinfo = read("/proc/cpuinfo");
    let meminfo = read("/proc/meminfo");
    let status = read("/proc/self/status");
    let mut out = Vec::new();
    out.push(format!("OS: Linux {}", read("/proc/sys/kernel/osrelease").trim()));
    out.push(format!(
        "CPU: {}, {} threads, load average {}",
        field(&cpuinfo, "model name").unwrap_or_else(|| "unknown".into()),
        cpuinfo.lines().filter(|l| l.starts_with("processor")).count(),
        read("/proc/loadavg").split_whitespace().take(3).collect::<Vec<_>>().join(" ")
    ));
    out.push(format!(
        "Memory: {} MB total, {} MB available",
        kb(field(&meminfo, "MemTotal")).unwrap_or(0),
        kb(field(&meminfo, "MemAvailable")).unwrap_or(0)
    ));
    out.push(format!(
        "This app: {} MB in memory, {} threads",
        kb(field(&status, "VmRSS")).unwrap_or(0),
        field(&status, "Threads").unwrap_or_default()
    ));
    let gpus = run_with_timeout(std::process::Command::new("lspci"), std::time::Duration::from_secs(5)).unwrap_or_default();
    let gpus: Vec<&str> =
        gpus.lines().filter(|l| l.contains("VGA") || l.contains("3D controller") || l.contains("Display controller")).collect();
    if gpus.is_empty() {
        out.push("GPU: (not available; lspci not installed)".into());
    }
    out.extend(gpus.into_iter().map(|g| format!("GPU: {}", g.split_once(": ").map(|(_, n)| n).unwrap_or(g))));
    out.join("\n")
}

#[cfg(target_os = "macos")]
fn platform_info() -> String {
    let sysctl = |key: &str| {
        let mut c = std::process::Command::new("sysctl");
        c.args(["-n", key]);
        run_with_timeout(c, std::time::Duration::from_secs(5)).unwrap_or_default()
    };
    let mut gpu = std::process::Command::new("system_profiler");
    gpu.arg("SPDisplaysDataType");
    let gpu = run_with_timeout(gpu, std::time::Duration::from_secs(10)).unwrap_or_default();
    let chips: Vec<String> =
        gpu.lines().filter_map(|l| l.trim().strip_prefix("Chipset Model:")).map(|c| format!("GPU: {}", c.trim())).collect();
    let mem_mb = sysctl("hw.memsize").parse::<u64>().map(|b| b / 1024 / 1024).unwrap_or(0);
    let mut out = vec![
        format!("OS: macOS {}", sysctl("kern.osrelease")),
        format!("CPU: {}, {} threads", sysctl("machdep.cpu.brand_string"), sysctl("hw.logicalcpu")),
        format!("Memory: {mem_mb} MB total"),
    ];
    out.extend(chips);
    out.join("\n")
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn platform_info() -> String {
    "(system information is not collected on this platform)".into()
}

/// OS, CPU, memory, graphics adapters and this app's own resource use, as plain lines. Slow (about
/// a second or two on Windows), so call it off the UI thread.
pub fn system_info() -> String {
    platform_info()
}

// ───────────────────────────── the report ─────────────────────────────

const REPORTS_DIR: &str = "diagnostics";
const KEEP_REPORTS: usize = 5;
/// The most the "what happened" box can contribute, in characters.
const MAX_DESCRIPTION: usize = 4000;

/// A diagnostic report that has been written to disk and is ready to copy.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticReport {
    /// Where the file was saved, for the user to attach.
    pub path: String,
    pub text: String,
}

fn fmt_bitrate(bps: u64) -> String {
    if bps >= 1_000_000 { format!("{:.1} Mbit/s", bps as f64 / 1_000_000.0) } else { format!("{} kbit/s", bps / 1000) }
}

fn playback_stats_lines(st: &nimbus_playback::PlaybackStats) -> Vec<String> {
    let mut v = Vec::new();
    let mut add = |label: &str, value: Option<String>| {
        if let Some(value) = value {
            v.push(format!("  {label}: {value}"));
        }
    };
    add("Video output", st.video_output.clone());
    add("Hardware decoder", st.hwdec.clone());
    add(
        "Video",
        st.video_codec.clone().map(|c| match (st.width, st.height) {
            (Some(w), Some(h)) => format!("{c} {w}×{h}"),
            _ => c,
        }),
    );
    add("Frame rate", st.fps.map(|f| format!("{f:.3} fps (showing {:.1})", st.display_fps.unwrap_or(0.0))));
    add("Video bitrate", st.video_bitrate.map(fmt_bitrate));
    add(
        "Audio",
        st.audio_codec.clone().map(|c| {
            let mut line = match st.audio_bitrate {
                Some(b) => format!("{c} {}", fmt_bitrate(b)),
                None => c,
            };
            if let Some(ch) = &st.audio_channels {
                line.push_str(&format!(", {ch}"));
                if let Some(out) = st.audio_out_channels.as_ref().filter(|o| *o != ch) {
                    line.push_str(&format!(" played as {out}"));
                }
            }
            line
        }),
    );
    add("Picture transfer", st.gamma.clone());
    add("Container", st.container.clone());
    add(
        "Dropped frames",
        st.dropped_frames.map(|d| format!("{d} by the video output, {} by the decoder", st.decoder_dropped_frames.unwrap_or(0))),
    );
    v
}

/// Counts and timings per add-on and request type, plus the individual requests worth reading.
/// Loading Home fires dozens of catalog requests at once; listed one by one they would push out
/// the stream and subtitle lookups that matter, so catalogs only appear individually when they fail.
fn summarize_requests(all: &[crate::health::RequestRecord], keep: usize) -> (Vec<String>, Vec<&crate::health::RequestRecord>) {
    use std::collections::BTreeMap;
    // (requests, failures, total ms, slowest ms)
    let mut by_type: BTreeMap<(&str, &str), (u32, u32, u64, u64)> = BTreeMap::new();
    for q in all {
        let e = by_type.entry((q.provider_id.as_str(), q.kind)).or_default();
        e.0 += 1;
        e.1 += u32::from(q.error.is_some());
        e.2 += q.ms;
        e.3 = e.3.max(q.ms);
    }
    let lines = by_type
        .into_iter()
        .map(|((provider, kind), (n, failed, total, slowest))| {
            format!("{provider} {kind:<9} {n} requests, {failed} failed, average {} ms, slowest {slowest} ms", total / u64::from(n.max(1)))
        })
        .collect();
    let individual = all.iter().filter(|q| q.kind != "catalog" || q.error.is_some()).take(keep).collect();
    (lines, individual)
}

impl crate::AppCore {
    /// Build the report text. Everything in it has been through [`redact`].
    pub async fn diagnostic_report_text(&self) -> crate::AppResult<String> {
        self.diagnostic_report_text_with("").await
    }

    /// The report with the user's own description of the problem on top. The description goes through the
    /// same redaction as everything else, and is cut to a sensible length.
    pub async fn diagnostic_report_text_with(&self, description: &str) -> crate::AppResult<String> {
        let sys = tokio::task::spawn_blocking(system_info).await.unwrap_or_default();
        let settings = self.settings().await?;
        let view = self.player_view();
        let providers = self.list_providers();
        let all_requests = self.requests.recent(usize::MAX);
        let (request_summary, recent) = summarize_requests(&all_requests, 40);
        // Reading the crash folder and the log tail (with its redaction), and asking the player for its stats (which
        // waits on libmpv), are all blocking work: off the async worker.
        let data_dir = self.data_dir.clone();
        let player = self.player.clone();
        let (crashes, log, stats) = tokio::task::spawn_blocking(move || (reports(&data_dir), log_tail(&data_dir, 300), player.stats()))
            .await
            .map_err(|e| crate::AppError::new(crate::ErrorCode::Storage, e.to_string()))?;
        let playback_log: Vec<&str> = log
            .lines()
            .filter(|l| l.contains("::playback") || l.contains("nimbus_playback") || l.contains("torrent"))
            .rev()
            .take(80)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();

        let mut r = Vec::<String>::new();
        r.push(format!("Nimbus {} diagnostic report", crate::VERSION));
        r.push(format!("Created: {}", chrono::Utc::now().to_rfc3339()));
        r.push(format!("Platform: {} {}", std::env::consts::OS, std::env::consts::ARCH));
        r.push("Tokens, passwords and the private parts of web addresses have been removed from this report.".into());
        let described = description.trim();
        if !described.is_empty() {
            r.push("\n== What happened (written by the user) ==".into());
            r.push(described.chars().take(MAX_DESCRIPTION).collect());
        }

        let pv = self.profiles_view_async().await;
        r.push(format!(
            "Profiles: {} ({} in use)",
            pv.profiles.len(),
            if pv.active_id == crate::profiles::DEFAULT_ID { "the main profile is" } else { "another profile is" }
        ));

        r.push("\n== System ==".into());
        r.push(sys);

        r.push("\n== Player ==".into());
        r.push(format!("Engine: {}", self.player.engine_info()));
        r.push(format!("Hardware decoding setting: {}", if settings.hardware_decoding { "on" } else { "off" }));
        let snap = &view.snapshot;
        r.push(format!("State: {:?}, position {} s of {} s", snap.state, snap.position_ms / 1000, snap.duration_ms / 1000));
        if let Some(e) = &snap.error {
            r.push(format!("Last error: {e}"));
        }
        if snap.net_bytes_per_sec > 0 || snap.buffered_ms > 0 {
            r.push(format!(
                "Network: {:.1} Mbit/s, {:.1} s buffered ahead",
                snap.net_bytes_per_sec as f64 * 8.0 / 1e6,
                snap.buffered_ms as f64 / 1000.0
            ));
        }
        match stats {
            Some(st) => {
                let lines = playback_stats_lines(&st);
                if lines.is_empty() {
                    r.push("Playback stats: nothing playing".into());
                } else {
                    r.push("Playback stats:".into());
                    r.extend(lines);
                }
            }
            None if matches!(snap.state, nimbus_playback::PlaybackState::Idle | nimbus_playback::PlaybackState::Ended) => {
                r.push("Playback stats: nothing is playing (export while a video plays to include them)".into())
            }
            None => r.push("Playback stats: not available from this player".into()),
        }

        let trouble = self.compat_entries_async().await;
        r.push("\n== Known trouble on this device ==".into());
        if trouble.is_empty() {
            r.push("(none: no codec has been seen struggling)".into());
        }
        for t in &trouble {
            r.push(format!("{}: {} (seen {} time(s), last {})", t.codec, t.reason, t.times, t.at));
        }

        r.push("\n== Settings on this device ==".into());
        r.push(serde_json::to_string_pretty(&settings).unwrap_or_default());

        r.push("\n== Add-ons ==".into());
        if providers.is_empty() {
            r.push("(none installed)".into());
        }
        for p in &providers {
            // Host only: the path of an add-on address is often a personal token.
            let host = url::Url::parse(&p.manifest_url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| "?".into());
            let h = &p.health;
            let health = if let Some(e) = &p.problem {
                format!("couldn't be loaded ({:?})", e.code)
            } else if h.requests == 0 {
                "not used yet".to_owned()
            } else {
                format!(
                    "{} requests, {} failed, average {} ms, slowest {} ms",
                    h.requests,
                    h.failures,
                    h.average_ms.unwrap_or(0),
                    h.slowest_ms.unwrap_or(0)
                )
            };
            r.push(format!(
                "- {} v{} ({}, {}) at {host}: {health}{}",
                p.manifest.name,
                p.manifest.version,
                if p.enabled { "enabled" } else { "disabled" },
                p.manifest.id,
                h.last_error.as_ref().map(|e| format!("; last error: {e}")).unwrap_or_default()
            ));
        }

        r.push("\n== Add-on requests by type (since the app started, up to the last 400) ==".into());
        if request_summary.is_empty() {
            r.push("(none yet)".into());
        }
        r.extend(request_summary);

        r.push("\n== Recent add-on requests (newest first; catalog loads are only listed if they failed) ==".into());
        if recent.is_empty() {
            r.push("(none yet)".into());
        }
        for q in &recent {
            r.push(format!(
                "{} {:<9} {} {} ms {}",
                q.at,
                q.kind,
                q.provider_id,
                q.ms,
                q.error.as_deref().map(|e| format!("FAILED: {e}")).unwrap_or_else(|| "ok".into())
            ));
        }

        r.push(format!("\n== Crash reports ({}) ==", crashes.len()));
        match crashes.first() {
            Some(c) => r.push(format!("Latest ({}):\n{}", c.file, c.text.chars().take(6000).collect::<String>())),
            None => r.push("(none)".into()),
        }

        r.push("\n== Playback log ==".into());
        r.push(if playback_log.is_empty() { "(nothing yet)".into() } else { playback_log.join("\n") });
        r.push("\n== Log (most recent lines) ==".into());
        r.push(if log.is_empty() { "(no log file yet)".into() } else { log });

        // Once more over the whole thing: nothing assembled above is allowed to leak.
        let text = r.join("\n");
        tokio::task::spawn_blocking(move || redact(&text)).await.map_err(|e| crate::AppError::new(crate::ErrorCode::Storage, e.to_string()))
    }

    /// Build the report, save it under the app's data folder (keeping the last few) and return it.
    pub async fn export_diagnostic_report(&self, description: &str) -> crate::AppResult<DiagnosticReport> {
        let text = self.diagnostic_report_text_with(description).await?;
        let dir = self.data_dir.join(REPORTS_DIR);
        let path = dir.join(format!("nimbus-report-{}.txt", chrono::Utc::now().format("%Y%m%d-%H%M%S")));
        let (d, p, t) = (dir.clone(), path.clone(), text.clone());
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            std::fs::create_dir_all(&d)?;
            std::fs::write(&p, t)?;
            let mut files: Vec<PathBuf> = std::fs::read_dir(&d)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e == "txt"))
                .collect();
            files.sort();
            while files.len() > KEEP_REPORTS {
                let _ = std::fs::remove_file(files.remove(0));
            }
            Ok(())
        })
        .await
        .map_err(|e| crate::AppError::new(crate::ErrorCode::Storage, e.to_string()))?
        .map_err(|e| crate::AppError::new(crate::ErrorCode::Storage, format!("couldn't save the report: {e}")))?;
        Ok(DiagnosticReport { path: path.display().to_string(), text })
    }

    /// The report as it would be saved, without saving it: what the preview shows.
    pub async fn preview_diagnostic_report(&self, description: &str) -> crate::AppResult<String> {
        self.diagnostic_report_text_with(description).await
    }

    /// The newest saved diagnostic report, for the Settings screen's "Open" button. The page never
    /// supplies a path: it can only ask for this one.
    pub fn latest_report_path(&self) -> Option<PathBuf> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(self.data_dir.join(REPORTS_DIR))
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "txt"))
            .collect();
        files.sort(); // names carry the time they were made
        files.pop()
    }

    /// Decoder, codec, resolution, bitrate and dropped frames for the stats overlay.
    pub fn playback_stats(&self) -> Option<nimbus_playback::PlaybackStats> {
        self.player.stats()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn reports_never_contain_secrets() {
        let jwt = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJ1c2VyLTEifQ.c2lnbmF0dXJlLWJ5dGVz";
        let raw = format!(
            "failed GET https://addon.example/eyJ0b2tlbiI6InNlY3JldC1hcGkta2V5In0/stream/movie/tt1.json?api_key=abc123 \
             Authorization: Bearer {jwt} refresh_token=rt-9f8e7d6c5b access token {jwt} \
             {{\"device_code\": \"dc-123456\"}} key AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcdefgh"
        );
        let r = redact(&raw);
        for secret in ["eyJ0b2tlbi", "abc123", "rt-9f8e7d6c5b", "c2lnbmF0dXJl", "dc-123456", "AbCdEfGhIjKlMnOp"] {
            assert!(!r.contains(secret), "{secret} leaked: {r}");
        }
        assert!(r.contains("https://addon.example/"), "still useful: {r}");
    }

    #[test]
    fn reports_are_written_listed_pruned_and_cleared() {
        let d = std::env::temp_dir().join(format!("nimbus-crash-{}", uuid::Uuid::new_v4()));
        for i in 0..12 {
            write_report(&d, &format!("panic {i} at https://x.example/?token=zzz"));
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let r = reports(&d);
        assert_eq!(r.len(), KEEP);
        assert!(r[0].text.contains("panic 11"), "newest first");
        assert!(!r[0].text.contains("zzz"));
        clear(&d);
        assert!(reports(&d).is_empty());
    }

    #[test]
    fn the_panic_hook_writes_a_redacted_report() {
        let d = std::env::temp_dir().join(format!("nimbus-hook-{}", uuid::Uuid::new_v4()));
        install_panic_hook(&d);
        let _ = std::thread::spawn(|| panic!("boom with Bearer abc.def.ghi")).join();
        let _ = std::panic::take_hook(); // don't leave it installed for other tests
        let r = reports(&d);
        assert_eq!(r.len(), 1);
        assert!(r[0].text.contains("boom with Bearer <redacted>"), "{}", r[0].text);
        clear(&d);
    }

    #[tokio::test]
    async fn the_newest_saved_report_can_be_found() {
        let core = crate::AppCore::start_in_memory(|_| std::sync::Arc::new(Silent)).await.unwrap();
        let dir = core.data_dir.join(REPORTS_DIR);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(core.latest_report_path().is_none());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("nimbus-report-20260101-000000.txt"), "old").unwrap();
        std::fs::write(dir.join("nimbus-report-20260202-000000.txt"), "new").unwrap();
        std::fs::write(dir.join("notes.md"), "ignored").unwrap();
        assert_eq!(core.latest_report_path().unwrap().file_name().unwrap(), "nimbus-report-20260202-000000.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn home_folders_are_removed_however_the_path_is_written() {
        let raw = r#"filename="C:\\Users\\alice\\AppData\\Local\\rqbit\\dht.json" and C:\Users\alice\Desktop and C:/Users/alice/x and /home/alice/.cache and /Users/alice/Library"#;
        let r = redact(raw);
        assert!(!r.contains("alice"), "{r}");
        assert!(r.contains("~"), "{r}");
        assert!(r.contains("AppData") && r.contains("dht.json"), "the useful part of the path stays: {r}");
    }

    #[test]
    fn the_log_rotates_and_its_tail_is_redacted() {
        let d = std::env::temp_dir().join(format!("nimbus-log-{}", uuid::Uuid::new_v4()));
        let log = RotatingLog::open(&d);
        let mut w = &*log;
        for i in 0..5 {
            writeln!(w, "line {i} GET https://addon.example/eyJ0b2tlbiI6InNlY3JldC1hcGkta2V5In0/x.json?token=hunter2").unwrap();
        }
        let tail = log_tail(&d, 3);
        assert_eq!(tail.lines().count(), 3);
        assert!(tail.contains("line 4") && !tail.contains("line 1"));
        assert!(!tail.contains("hunter2") && !tail.contains("eyJ0b2tlbi"), "{tail}");
        // Past the size limit the old file moves aside instead of growing.
        let chunk = "x".repeat(64 * 1024) + "\n";
        for _ in 0..40 {
            write!(w, "{chunk}").unwrap();
        }
        let size = |n: &str| std::fs::metadata(d.join(LOG_DIR).join(n)).map(|m| m.len()).unwrap_or(0);
        assert!(size(LOG_FILE) <= LOG_MAX_BYTES, "{}", size(LOG_FILE));
        assert!(size("nimbus.log.1") > 0, "rotated file kept");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn stats_lines_skip_what_the_player_did_not_report() {
        assert!(playback_stats_lines(&nimbus_playback::PlaybackStats::default()).is_empty());
        let st = nimbus_playback::PlaybackStats {
            hwdec: Some("d3d11va".into()),
            video_codec: Some("hevc".into()),
            width: Some(3840),
            height: Some(2160),
            video_bitrate: Some(18_400_000),
            dropped_frames: Some(3),
            audio_codec: Some("eac3".into()),
            audio_channels: Some("5.1(side)".into()),
            audio_out_channels: Some("stereo".into()),
            ..Default::default()
        };
        let text = playback_stats_lines(&st).join("\n");
        assert!(text.contains("eac3, 5.1(side) played as stereo"), "{text}");
        assert!(
            text.contains("hevc 3840×2160")
                && text.contains("18.4 Mbit/s")
                && text.contains("d3d11va")
                && text.contains("3 by the video output"),
            "{text}"
        );
    }

    use nimbus_playback::*;
    struct Silent;
    impl Player for Silent {
        fn prepare(&self, _: MediaSource) -> Result<(), PlayerError> {
            Ok(())
        }
        fn play(&self) -> Result<(), PlayerError> {
            Ok(())
        }
        fn pause(&self) -> Result<(), PlayerError> {
            Ok(())
        }
        fn seek(&self, _: i64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn select_audio_track(&self, _: i64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn select_subtitle_track(&self, _: Option<i64>) -> Result<(), PlayerError> {
            Ok(())
        }
        fn set_subtitle_delay(&self, _: i64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn set_volume(&self, _: f64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn set_muted(&self, _: bool) -> Result<(), PlayerError> {
            Ok(())
        }
        fn stop(&self) -> Result<(), PlayerError> {
            Ok(())
        }
        fn snapshot(&self) -> PlayerSnapshot {
            PlayerSnapshot::default()
        }
        fn engine_info(&self) -> String {
            "test engine 1.0".into()
        }
    }

    #[test]
    fn catalog_bursts_are_summarized_so_stream_lookups_stay_visible() {
        let log = crate::health::RequestLog::default();
        log.record("p", "streams", 300, None);
        for i in 0..60 {
            log.record("p", "catalog", 500 + i, None);
        }
        log.record("p", "catalog", 9000, Some("HTTP 500".into()));
        log.record("p", "subtitles", 100, None);
        let all = log.recent(usize::MAX);
        let (summary, individual) = summarize_requests(&all, 40);
        let catalog = summary.iter().find(|l| l.contains("catalog")).unwrap();
        assert!(catalog.contains("61 requests, 1 failed") && catalog.contains("slowest 9000 ms"), "{catalog}");
        let kinds: Vec<&str> = individual.iter().map(|q| q.kind).collect();
        assert_eq!(kinds, vec!["subtitles", "catalog", "streams"], "newest first; only the failed catalog load is listed");
    }

    struct FakeTorrents;
    impl crate::TorrentBackend for FakeTorrents {
        fn open<'a>(&'a self, _: crate::TorrentRequest) -> futures::future::BoxFuture<'a, Result<crate::TorrentStream, String>> {
            Box::pin(async { Err("fake".into()) })
        }
        fn close<'a>(&'a self) -> futures::future::BoxFuture<'a, ()> {
            Box::pin(async {})
        }
    }

    #[tokio::test]
    async fn the_torrent_engine_starts_once_and_only_when_asked() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let core = crate::AppCore::start_in_memory(|_| std::sync::Arc::new(Silent)).await.unwrap();
        let starts = std::sync::Arc::new(AtomicUsize::new(0));
        let n = starts.clone();
        core.set_torrent_factory(std::sync::Arc::new(move || {
            n.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(std::sync::Arc::new(FakeTorrents) as std::sync::Arc<dyn crate::TorrentBackend>) })
        }));
        assert_eq!(starts.load(Ordering::SeqCst), 0, "offering a factory starts nothing");
        assert!(core.status().await.unwrap().torrent_available, "torrents still count as available");
        assert!(core.torrent_backend().is_none());
        tokio::join!(core.ensure_torrent(), core.ensure_torrent(), core.ensure_torrent());
        core.ensure_torrent().await;
        assert_eq!(starts.load(Ordering::SeqCst), 1, "concurrent first uses share one start");
        assert!(core.torrent_backend().is_some());
    }

    #[tokio::test]
    async fn the_users_description_leads_the_report_and_is_redacted() {
        let core = crate::AppCore::start_in_memory(|_| std::sync::Arc::new(Silent)).await.unwrap();
        let plain = core.preview_diagnostic_report("  ").await.unwrap();
        assert!(!plain.contains("What happened"), "an empty box adds nothing");
        let text = core
            .preview_diagnostic_report(
                "It froze. My add-on is https://addon.example/eyJ0b2tlbiI6InNlY3JldC1hcGkta2V5In0/manifest.json?api_key=abc123",
            )
            .await
            .unwrap();
        let what = text.find("== What happened").expect("description section");
        assert!(what < text.find("== System ==").unwrap(), "it comes before the technical sections");
        assert!(text.contains("It froze."));
        assert!(!text.contains("abc123") && !text.contains("eyJ0b2tlbiI6"), "secrets in the description are removed:\n{text}");
        let long = "qzv ".repeat(5000);
        let capped = core.preview_diagnostic_report(&long).await.unwrap();
        assert!(capped.matches("qzv ").count() <= MAX_DESCRIPTION / 4 + 1, "the description is cut to its limit");
    }

    #[tokio::test]
    async fn the_report_has_every_section_and_no_secrets() {
        let core = crate::AppCore::start_in_memory(|_| std::sync::Arc::new(Silent)).await.unwrap();
        core.requests.record(
            "addon-a",
            "streams",
            420,
            Some("GET https://addon.example/eyJ0b2tlbiI6InNlY3JldC1hcGkta2V5In0/s.json?api_key=abc123 timed out".into()),
        );
        let text = core.diagnostic_report_text().await.unwrap();
        for section in [
            "== System ==",
            "== Player ==",
            "test engine 1.0",
            "== Known trouble on this device ==",
            "== Settings on this device ==",
            "== Add-ons ==",
            "== Add-on requests by type",
            "== Recent add-on requests",
            "== Crash reports",
            "== Playback log ==",
            "== Log",
        ] {
            assert!(text.contains(section), "missing {section}:\n{text}");
        }
        assert!(text.contains("addon-a") && text.contains("FAILED"), "{text}");
        assert!(!text.contains("abc123") && !text.contains("eyJ0b2tlbi"), "{text}");
    }
}
