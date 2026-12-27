//! Signed policy feed fetching (`policy.json`), ETag conditional requests, machine-local cache
//! persistence (never roaming `%APPDATA%`), and test stand-ins (`IRIS_UPDATE_FEED_URL` on
//! `127.0.0.1` and `IRIS_UPDATE_POLICY` for sealed snapshots and `/verify`).

use crate::record::UpdateWhy;
use crate::update_install::Halt;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::textbridge::under_test;
use crate::update_policy::{
    self, FEED_URL, MIN_POLICY_SEQ, POLICY_KEYS, POLICY_MAX_BYTES, PolicyError, PolicyPayload, SemVer, Verdict,
};

/// Deterministic test-only Ed25519 public key (seed `[0x42; 32]`), compiled ONLY into test and
/// `tooling` builds and accepted ONLY when fetching from a local `127.0.0.1` test server under
/// `under_test()`. Shipped release binaries (`--no-default-features`) never contain it.
#[cfg(any(test, feature = "tooling"))]
pub const TEST_POLICY_KEY_ID: &str = "policy-test-local";
#[cfg(any(test, feature = "tooling"))]
pub const TEST_POLICY_PUB_HEX: &str = "2152f8d19b791d24453242e15f2eab6cb7cffa7b6a5ed30097960e069881db12";

/// Current wall-clock Unix epoch in seconds.
pub fn now_epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Pending update handoff marker written right before Iris quits to install `target_version`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingUpdate {
    pub from_version: String,
    pub target_version: String,
    pub started_epoch: u64,
    #[serde(default)]
    pub previous_backup: Option<String>,
}

/// Result file written by macOS `swap_script` or Windows `install.ps1` so the reopened Iris knows
/// whether the handoff succeeded or failed (preventing infinite hard-update loops).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastUpdateResult {
    pub ok: bool,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub error: Option<String>,
}

/// Machine-local updater state (`%LOCALAPPDATA%\Iris\update\state.json` on Windows so roaming
/// profiles never leak versions/snoozes across PCs; `Application Support/<bundle>/update-state.json`
/// on macOS; `<IRIS_HOME>/update-state.json` under tests).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LocalUpdateState {
    pub etag: Option<String>,
    pub cached_envelope_raw: Option<String>,
    pub cached_at_epoch: Option<u64>,
    pub highest_seen_seq: u64,
    pub last_check_epoch: Option<u64>,
    /// When GitHub last answered a copy that asks it some other way than the feed (one built from a
    /// checkout). `last_answer` has it whichever way was asked.
    pub last_other_answer_epoch: Option<u64>,
    pub consecutive_failures: u32,
    pub last_soft_nudge_epoch: Option<u64>,
    pub last_hard_nudge_epoch: Option<u64>,
    pub last_nudged_version: Option<String>,
    pub snoozed_version: Option<String>,
    pub snoozed_until_epoch: Option<u64>,
    pub failed_install_version: Option<String>,
    pub failed_install_attempts: u32,
    pub last_install_error: Option<String>,
    pub pending_update: Option<PendingUpdate>,
    /// Crash-loop counter: incremented on release boot, cleared once Iris + brain stay healthy.
    pub boot_strikes: u32,
    pub boot_version: Option<String>,
    /// Set once after a fresh update boots so the first launch checks the feed immediately (0 s delay).
    pub just_updated: bool,
}

static STATE_CACHE: std::sync::LazyLock<std::sync::Mutex<Option<(PathBuf, LocalUpdateState)>>> =
    std::sync::LazyLock::new(Default::default);

impl LocalUpdateState {
    pub fn load() -> Self {
        let path = state_path();
        if !under_test()
            && let Ok(guard) = STATE_CACHE.lock()
            && let Some((cached_path, cached)) = guard.as_ref()
            && *cached_path == path
        {
            return cached.clone();
        }
        let loaded: Self = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if !under_test()
            && let Ok(mut guard) = STATE_CACHE.lock()
        {
            *guard = Some((path, loaded.clone()));
        }
        loaded
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = state_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, &path)?;
        if !under_test()
            && let Ok(mut guard) = STATE_CACHE.lock()
        {
            *guard = Some((path, self.clone()));
        }
        Ok(())
    }

    /// When GitHub last answered. `last_check_epoch` won't do: it's when Iris last asked, answered or not.
    pub fn last_answer(&self) -> Option<u64> {
        self.cached_at_epoch.max(self.last_other_answer_epoch)
    }

    /// Re-verifies and returns the last cached signed policy payload, if still valid.
    pub fn verified_cached_policy(&self) -> Option<PolicyPayload> {
        let raw = self.cached_envelope_raw.as_deref()?;
        let keys = active_policy_keys(local_feed_url().is_some());
        update_policy::verify_envelope(raw.as_bytes(), &keys, self.highest_seen_seq.max(MIN_POLICY_SEQ)).ok()
    }

    /// Failed install attempt count for `target` specifically (0 for a different target version).
    pub fn failures_for(&self, target: &SemVer) -> u32 {
        if self.failed_install_version.as_deref() == Some(&target.to_string()) {
            self.failed_install_attempts
        } else {
            0
        }
    }
}

/// Machine-local folder for staged downloads, swap results, and temp headers.
pub fn cache_root() -> PathBuf {
    if let Ok(h) = std::env::var("IRIS_HOME") {
        return PathBuf::from(h).join("update-cache");
    }
    #[cfg(windows)]
    {
        return crate::update_win::folder();
    }
    #[cfg(not(windows))]
    {
        let base = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        base.join("Library/Caches").join(crate::store::bundle_id()).join("update")
    }
}

/// Machine-local updater state file path (never roaming on Windows).
pub fn state_path() -> PathBuf {
    if let Ok(h) = std::env::var("IRIS_HOME") {
        return PathBuf::from(h).join("update-state.json");
    }
    #[cfg(windows)]
    {
        return cache_root().join("state.json");
    }
    #[cfg(not(windows))]
    {
        crate::store::home().join("update-state.json")
    }
}

/// Path where the macOS swap script or Windows launcher writes `LastUpdateResult`.
pub fn result_path() -> PathBuf {
    cache_root().join("last-update-result.json")
}

/// Local `127.0.0.1` feed URL for tests only (`IRIS_UPDATE_FEED_URL`).
pub fn local_feed_url() -> Option<String> {
    if !under_test() {
        return None;
    }
    std::env::var("IRIS_UPDATE_FEED_URL")
        .ok()
        .filter(|u| u.starts_with("http://127.0.0.1:"))
}

/// Local `127.0.0.1` asset base URL when testing against a local feed server (e.g. `http://127.0.0.1:8765`).
pub fn local_asset_base() -> Option<String> {
    let feed = local_feed_url()?;
    let after_scheme = feed.strip_prefix("http://")?;
    let host_port = after_scheme.split('/').next()?;
    Some(format!("http://{host_port}"))
}

/// Whether this running binary is a shipped release build eligible for automatic feed checks.
/// Source-checkout installs (`IrisSourcePath`) and dev builds (`local.iris.gpui`) return `false`.
pub fn is_release_build() -> bool {
    if under_test() && (local_feed_url().is_some() || std::env::var("IRIS_UPDATE_POLICY").is_ok()) {
        return true;
    }
    #[cfg(windows)]
    {
        option_env!("IRIS_RELEASE") == Some("1") && crate::store::is_installed_iris()
    }
    #[cfg(not(windows))]
    {
        crate::updater::source_path().is_none() && crate::updater::is_release_channel()
    }
}

/// Reads a `REG_SZ` string from `HKEY_LOCAL_MACHINE\<subkey>\<value>` directly via Win32
/// `RegGetValueW` (in-process, zero `reg.exe` subprocess spawn or console flash).
#[cfg(windows)]
pub(crate) fn read_hklm_reg_sz(subkey: &str, value: &str) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::PCWSTR;
    let sub: Vec<u16> = subkey.encode_utf16().chain([0]).collect();
    let val: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 256];
    let mut bytes = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sub.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut bytes),
        )
    };
    if ok.is_err() || bytes < 2 {
        return None;
    }
    let len = ((bytes as usize) / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..len]);
    let trimmed = s.trim_end_matches('\0').trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Current numeric OS version for `min_os` checks (`"15.4"` / `"26.1"` on Mac, `"10.0.26100"` on Windows).
pub fn current_os_version() -> &'static str {
    static OS: OnceLock<String> = OnceLock::new();
    OS.get_or_init(|| {
        #[cfg(windows)]
        {
            let build = read_hklm_reg_sz(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuild")
                .unwrap_or_else(|| "17763".into());
            format!("10.0.{build}")
        }
        #[cfg(target_os = "macos")]
        {
            let v = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
            if v.patchVersion > 0 {
                format!("{}.{}.{}", v.majorVersion, v.minorVersion, v.patchVersion)
            } else {
                format!("{}.{}", v.majorVersion, v.minorVersion)
            }
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            "15.0".into()
        }
    })
}

fn active_policy_keys(allow_test_key: bool) -> Vec<(&'static str, &'static str)> {
    #[allow(unused_mut)]
    let mut keys = POLICY_KEYS.to_vec();
    #[cfg(any(test, feature = "tooling"))]
    if allow_test_key && under_test() {
        keys.push((TEST_POLICY_KEY_ID, TEST_POLICY_PUB_HEX));
    }
    #[cfg(not(any(test, feature = "tooling")))]
    let _ = allow_test_key;
    keys
}

// MARK: - Network fetch

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchResult {
    NotModified,
    Fetched { raw: Vec<u8>, etag: Option<String> },
    Failed(Halt),
}

const OFFLINE: &str = "Couldn't reach GitHub. Check your connection and try again.";

/// Fetches `url` with an optional `If-None-Match` ETag, capped at `POLICY_MAX_BYTES`, sending zero
/// version/OS/user identifiers. Blocks: call off the main thread.
pub fn fetch_policy(url: &str, etag: Option<&str>, timeout_secs: u64) -> FetchResult {
    let hdr_file = std::env::temp_dir().join(format!("iris-policy-hdr-{}-{}.txt", std::process::id(), now_epoch()));
    let mut cmd = crate::update_install::curl_cmd();
    cmd.args([
        "--silent",
        "--location",
        "--max-time",
        &timeout_secs.max(1).to_string(),
        "--max-filesize",
        &POLICY_MAX_BYTES.to_string(),
        "--dump-header",
    ])
    .arg(&hdr_file)
    .args(["--write-out", "\n%{http_code}"]);
    if let Some(tag) = etag.filter(|t| !t.trim().is_empty()) {
        cmd.args(["--header", &format!("If-None-Match: {}", tag.trim())]);
    }
    cmd.arg(url);

    let out = cmd.output();
    let hdr_text = std::fs::read_to_string(&hdr_file).unwrap_or_default();
    let _ = std::fs::remove_file(&hdr_file);

    let offline = |number| FetchResult::Failed(Halt::new(UpdateWhy::NoDownload, OFFLINE).numbered(number));
    let out = match out {
        Ok(out) => out,
        Err(e) => return offline(crate::update_install::not_started(&e)),
    };
    if !out.status.success() {
        return offline(out.status.code());
    }
    let Some(split) = out.stdout.iter().rposition(|&b| b == b'\n') else {
        return offline(None);
    };
    let body = &out.stdout[..split];
    let code = std::str::from_utf8(&out.stdout[split + 1..]).unwrap_or("").trim();

    match code {
        "304" => FetchResult::NotModified,
        "200" => {
            if body.len() > POLICY_MAX_BYTES {
                return FetchResult::Failed(Halt::new(UpdateWhy::NotWhole, "The update notice was larger than expected."));
            }
            let new_etag = extract_etag(&hdr_text);
            FetchResult::Fetched { raw: body.to_vec(), etag: new_etag }
        }
        // For the signed feed, 404 is NEVER "Up to date" — treat as unreachable so we fail safely.
        _ => offline(code.parse().ok()),
    }
}

fn extract_etag(headers: &str) -> Option<String> {
    // Use the last ETag header in case curl followed a redirect.
    headers
        .lines()
        .rev()
        .find_map(|line| {
            let (name, val) = line.split_once(':')?;
            name.trim().eq_ignore_ascii_case("etag").then(|| val.trim().to_string())
        })
        .filter(|s| !s.is_empty())
}

// MARK: - Combined check + cache update

#[derive(Clone, Debug)]
pub struct CheckOutcome {
    pub verdict: Verdict,
    pub online_reachable: bool,
    pub used_cache: bool,
    pub error: Option<String>,
}

/// Test-only synthetic policy verdict (`soft`, `required`, `unsafe`, `recalled`, `up-to-date`).
/// Shared between `IRIS_UPDATE_POLICY` env override and the `update-policy` control-socket command.
pub fn mock_verdict(kind: &str) -> Option<Verdict> {
    let target = SemVer::parse("0.9.0")?;
    Some(match kind.trim() {
        "soft" | "available" => Verdict::Available {
            target,
            notes: vec!["Faster fixes when waking from sleep.".into(), "Cleaner menu bar slip on Windows.".into()],
        },
        "recommended" => Verdict::Recommended {
            target,
            why: Some("Faster answers, smoother opening, and lighter writing.".into()),
            notes: vec!["Faster fixes when waking from sleep.".into(), "Lighter writing on Windows.".into()],
        },
        "required" | "hard" => Verdict::Required {
            target,
            why: "This version can paste the wrong text in some chat apps. Updating takes about a minute.".into(),
            notes: vec!["Fixes Replace pasting the wrong line.".into()],
        },
        "unsafe" => Verdict::Unsafe {
            target,
            why: "This copy of Iris has a serious text-handling bug and needs an update before checking text.".into(),
            notes: vec!["Fixes text replacement safety.".into()],
        },
        "recalled" => Verdict::Recalled {
            is_unsafe: false,
            why: "This copy of Iris has a known issue. A fix is on the way.".into(),
        },
        "up-to-date" => Verdict::UpToDate,
        _ => return None,
    })
}

/// Sealed mock verdict from `IRIS_UPDATE_POLICY` (`soft`, `required`, `unsafe`, `recalled`, `up-to-date`).
/// Active ONLY under `under_test()` so production builds can never be spoofed via environment variables.
pub fn mock_verdict_from_env() -> Option<Verdict> {
    if !under_test() {
        return None;
    }
    mock_verdict(&std::env::var("IRIS_UPDATE_POLICY").ok()?)
}

/// Performs a feed check (using `ETag` unless `force_fresh`), verifies signature and rollback
/// sequence, persists machine-local cache, and evaluates the verdict for this install.
/// Blocks: run off the main thread.
pub fn check_feed(timeout_secs: u64, force_fresh: bool) -> CheckOutcome {
    if let Some(verdict) = mock_verdict_from_env() {
        return CheckOutcome { verdict, online_reachable: true, used_cache: false, error: None };
    }
    let local_url = local_feed_url();
    if under_test() && local_url.is_none() {
        return CheckOutcome { verdict: Verdict::UpToDate, online_reachable: true, used_cache: false, error: None };
    }

    let now = now_epoch();
    let url = local_url.as_deref().unwrap_or(FEED_URL);
    let etag = if force_fresh { None } else { LocalUpdateState::load().etag };
    let installed = crate::updater::version();
    let platform = update_policy::current_platform();
    let os = current_os_version();
    let keys = active_policy_keys(local_url.is_some());

    let fetched = fetch_policy(url, etag.as_deref(), timeout_secs);
    // Read only now: the fetch can take as long as its timeout, and what else was saved meanwhile
    // (`confirm_boot_health` clearing the crash strikes) must not be written over.
    let mut state = LocalUpdateState::load();
    let cached_fallback = |state: &LocalUpdateState, halt: Halt| {
        crate::record::say(halt.line("", crate::record::UpdateStep::Looking));
        let error = halt.words;
        match state.verified_cached_policy() {
        Some(payload) => CheckOutcome {
            verdict: update_policy::evaluate(&payload, platform, &installed, os),
            online_reachable: false,
            used_cache: true,
            error: Some(error),
        },
        None => CheckOutcome {
            verdict: Verdict::Unknown,
            online_reachable: false,
            used_cache: false,
            error: Some(error),
        },
        }
    };
    match fetched {
        FetchResult::NotModified => {
            state.last_check_epoch = Some(now);
            state.cached_at_epoch = Some(now);
            state.consecutive_failures = 0;
            let _ = state.save();
            if let Some(payload) = state.verified_cached_policy() {
                let verdict = update_policy::evaluate(&payload, platform, &installed, os);
                CheckOutcome { verdict, online_reachable: true, used_cache: true, error: None }
            } else {
                // Cache missing or unreadable despite 304: re-fetch once without ETag.
                state.etag = None;
                let _ = state.save();
                if !force_fresh {
                    return check_feed(timeout_secs, true);
                }
                cached_fallback(&state, Halt::new(UpdateWhy::NoDownload, OFFLINE).numbered(Some(304)))
            }
        }
        FetchResult::Fetched { raw, etag: new_etag } => {
            match update_policy::verify_envelope(&raw, &keys, state.highest_seen_seq.max(MIN_POLICY_SEQ)) {
                Ok(payload) => {
                    let seq = payload.seq;
                    let verdict = update_policy::evaluate(&payload, platform, &installed, os);
                    state.cached_envelope_raw = String::from_utf8(raw).ok();
                    state.etag = new_etag;
                    state.cached_at_epoch = Some(now);
                    state.last_check_epoch = Some(now);
                    state.highest_seen_seq = state.highest_seen_seq.max(seq);
                    state.consecutive_failures = 0;
                    let _ = state.save();
                    CheckOutcome { verdict, online_reachable: true, used_cache: false, error: None }
                }
                Err(err) => {
                    // Bad signature / captive portal / rollback: keep the last verified feed silently.
                    state.last_check_epoch = Some(now);
                    state.consecutive_failures = state.consecutive_failures.saturating_add(1);
                    let _ = state.save();
                    let (why, err_msg) = match err {
                        PolicyError::InvalidSignature => (UpdateWhy::NotSigned, "Iris couldn't verify the update notice, so nothing changed."),
                        PolicyError::RollbackSeq { .. } => (UpdateWhy::NotNewer, "The update notice looked out of date, so Iris ignored it."),
                        _ => (UpdateWhy::NotWhole, "GitHub sent an answer Iris couldn't read. Try again later."),
                    };
                    cached_fallback(&state, Halt::new(why, err_msg))
                }
            }
        }
        FetchResult::Failed(reason) => {
            state.last_check_epoch = Some(now);
            state.consecutive_failures = state.consecutive_failures.saturating_add(1);
            let _ = state.save();
            cached_fallback(&state, reason)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    #[test]
    fn test_policy_key_constant_matches_seed() {
        let sk = SigningKey::from_bytes(&[0x42; 32]);
        let hex: String = sk.verifying_key().to_bytes().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, TEST_POLICY_PUB_HEX);
    }

    #[test]
    fn extract_etag_picks_last_redirect_header() {
        let h = "HTTP/2 302\r\netag: \"old\"\r\n\r\nHTTP/2 200\r\nETag: W/\"fresh-123\"\r\n";
        assert_eq!(extract_etag(h).as_deref(), Some("W/\"fresh-123\""));
    }

    #[test]
    fn local_state_round_trips_and_tracks_version_scoped_failures() {
        let mut s = LocalUpdateState::default();
        let v1 = SemVer::parse("0.8.1").unwrap();
        let v2 = SemVer::parse("0.8.2").unwrap();
        s.failed_install_version = Some("0.8.1".into());
        s.failed_install_attempts = 2;
        assert_eq!(s.failures_for(&v1), 2);
        assert_eq!(s.failures_for(&v2), 0);
        let bytes = serde_json::to_vec(&s).unwrap();
        let back: LocalUpdateState = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn loopback_http_fetch_verifies_etag_304_404_and_zero_telemetry_headers() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let body = b"{\"ok\":true}".to_vec();
        let body_clone = body.clone();
        let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let cap_srv = captured.clone();

        let srv = std::thread::spawn(move || {
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                cap_srv.lock().unwrap().push(req.clone());
                let resp = if req.contains("GET /missing ") {
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                } else if req.contains("If-None-Match: \"etag-1\"") {
                    b"HTTP/1.1 304 Not Modified\r\nETag: \"etag-1\"\r\nConnection: close\r\n\r\n".to_vec()
                } else {
                    let mut r = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nETag: \"etag-1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body_clone.len()
                    )
                    .into_bytes();
                    r.extend_from_slice(&body_clone);
                    r
                };
                let _ = stream.write_all(&resp);
            }
        });

        let url = format!("http://{addr}/policy.json");
        // 1. Fresh 200 OK extracts ETag and body.
        let r1 = fetch_policy(&url, None, 5);
        assert_eq!(r1, FetchResult::Fetched { raw: body, etag: Some("\"etag-1\"".into()) });

        // 2. Conditional If-None-Match returns 304 NotModified.
        let r2 = fetch_policy(&url, Some("\"etag-1\""), 5);
        assert_eq!(r2, FetchResult::NotModified);

        // 3. 404 is treated as Failed (never UpToDate).
        let r3 = fetch_policy(&format!("http://{addr}/missing"), None, 5);
        assert!(matches!(r3, FetchResult::Failed(_)));

        srv.join().unwrap();

        // 4. Verify ZERO version or Iris-identifying headers were transmitted.
        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        for req in reqs.iter() {
            let lower = req.to_lowercase();
            assert!(!lower.contains("iris"), "request leaked Iris identifier: {req}");
            assert!(!lower.contains("x-version"), "request leaked version header: {req}");
        }
    }
}
