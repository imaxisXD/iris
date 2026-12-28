//! Pure update-policy logic: strict SemVer comparison, Ed25519 verification of the signed
//! `policy.json` envelope, rollback sequence floor, phishing-safe copy sanitization, pure
//! `Verdict` and `Posture` evaluation, and wall-clock scheduling / backoff arithmetic.
//!
//! Zero windows, zero network calls, zero filesystem I/O: every rule is unit-tested in isolation
//! and reused identically by the live app, the manual updater, and `scripts/publish-update-feed.py`.

use std::collections::BTreeMap;
use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

/// Domain-separation prefix prepended to the raw base64 `payload` before signing/verifying so a
/// Windows installer manifest can never be replayed as an update policy.
pub const POLICY_DOMAIN: &[u8] = b"iris-update-policy-v1\n";

/// Maximum accepted size of `policy.json` (64 KiB). Prevents memory/CPU DoS from hostile feeds.
pub const POLICY_MAX_BYTES: usize = 64 * 1024;

/// Compiled-in rollback sequence floor for fresh installs (bumped on major releases as needed).
pub const MIN_POLICY_SEQ: u64 = 1;

/// Public CDN URL of the single atomic signed policy file on the public repo's `updates` branch.
pub const FEED_URL: &str = "https://raw.githubusercontent.com/imaxisXD/iris/updates/policy.json";

/// Compiled-in GitHub release prefixes. `policy.json` carries NO URLs and NO binary hashes:
/// download locations are derived deterministically from these constants plus the verified tag.
pub const DOWNLOADS_BASE: &str = "https://github.com/imaxisXD/iris/releases/download/";
pub const RELEASE_TAG_BASE: &str = "https://github.com/imaxisXD/iris/releases/tag/";

/// Compiled-in Ed25519 public keys for `policy.json` (primary + offline backup).
/// Split from the Windows installer release keys by design: a policy key can only advise/gate,
/// never authorize code execution.
pub const POLICY_KEYS: &[(&str, &str)] = &[
    ("policy-2026-a", "ee4de6e38606335f5ea6e50cc6a61a4cdad195691a110aeebf79ec29135eb756"),
    ("policy-2026-b", "06578c2e39887224de8b0277bfaf48f0f367dee70760d9f4f72c431740be42bb"),
];

pub const PLATFORM_MACOS_ARM64: &str = "macos-arm64";
pub const PLATFORM_WINDOWS_X64: &str = "windows-x64";
/// Iris built natively for Windows on ARM (Snapdragon PCs). An x64 Iris running there under
/// Windows' emulation is still `windows-x64`: it keeps updating to x64 builds, as it was installed.
pub const PLATFORM_WINDOWS_ARM64: &str = "windows-arm64";

pub const MAX_WHY_CHARS: usize = 160;
pub const MAX_NOTE_CHARS: usize = 140;
pub const MAX_NOTES: usize = 5;

/// A running Iris asks about once an hour: 50 minutes and up to 20 more, so copies don't all ask at once.
/// Never more than after a failure (`FAILURE_BASE_SECS` and its own jitter).
pub const CHECK_INTERVAL_MIN_SECS: u64 = 50 * 60;
pub const CHECK_JITTER_MAX_SECS: u64 = 20 * 60;
/// Minimum gap between ETag conditional checks triggered by app launch or system wake
/// (matches GitHub raw CDN's 5-minute `Cache-Control: max-age=300`).
pub const LAUNCH_OR_WAKE_COOLDOWN_SECS: u64 = 5 * 60;
/// Wall-clock jump across a 60 s heartbeat tick that indicates the computer slept
/// (cross-platform wake detector covering Windows as well as macOS).
pub const SLEEP_DETECT_JUMP_SECS: u64 = 180;
/// Failure backoff: 1 h, 2 h, 4 h, 8 h, 16 h, capped at 24 h.
pub const FAILURE_BASE_SECS: u64 = 3600;
pub const FAILURE_MAX_SECS: u64 = 24 * 3600;
/// How long the hourly checks leave a quiet download alone after trying it: one that GitHub fails isn't
/// asked for again every hour.
pub const QUIET_DOWNLOAD_AGAIN_SECS: u64 = 4 * 3600;
/// Soft updates nudge once per version, then wait 7 days on dismiss/snooze (resets on a newer release).
pub const SOFT_NUDGE_COOLDOWN_SECS: u64 = 7 * 86_400;
/// Recommended updates re-nudge every 24 h if ignored, or stay quiet 48 h when the user clicks Later.
pub const RECOMMENDED_NUDGE_COOLDOWN_SECS: u64 = 24 * 3600;
pub const RECOMMENDED_SNOOZE_SECS: u64 = 48 * 3600;
/// Hard updates show at most one passive/card notice per day.
pub const HARD_NUDGE_COOLDOWN_SECS: u64 = 24 * 3600;
/// Upper bound on persisted snooze durations so a backward clock jump never freezes updates forever.
pub const MAX_SNOOZE_SECS: u64 = 14 * 86_400;
/// A cached `Required` verdict unconfirmed for over 7 days degrades to a non-blocking nudge.
pub const REQUIRED_STALE_SECS: u64 = 7 * 86_400;
/// Number of failed installs for the same target before a `Required` gate unlocks bypass.
pub const INSTALL_FAILURE_BYPASS_STRIKES: u32 = 2;

/// Platform key for the running binary (`macos-arm64`, `windows-x64` or `windows-arm64`): what
/// this copy was built for, so an update is always the same kind of build as the one installed.
pub fn current_platform() -> &'static str {
    #[cfg(all(windows, target_arch = "aarch64"))]
    {
        PLATFORM_WINDOWS_ARM64
    }
    #[cfg(all(windows, not(target_arch = "aarch64")))]
    {
        PLATFORM_WINDOWS_X64
    }
    #[cfg(not(windows))]
    {
        PLATFORM_MACOS_ARM64
    }
}

// MARK: - Strict SemVer

/// Strict semantic version (`MAJOR.MINOR.PATCH[-prerelease]`). Unparseable strings like `"dev"`
/// return `None` from `parse`, so dev builds and garbage tags never trigger updates or gates.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Option<String>,
}

impl SemVer {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        let s = s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s);
        if s.is_empty() {
            return None;
        }
        // Strip and validate build metadata (+...) if present (SemVer 2.0.0 §10).
        let s = match s.split_once('+') {
            Some((before, build)) => {
                if build.is_empty()
                    || build
                        .split('.')
                        .any(|id| id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
                {
                    return None;
                }
                before
            }
            None => s,
        };
        let (core, pre) = match s.split_once('-') {
            Some((c, p)) => {
                if p.is_empty()
                    || p.split('.').any(|id| {
                        id.is_empty()
                            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                            || (id.len() > 1 && id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit()))
                    })
                {
                    return None;
                }
                (c, Some(p.to_string()))
            }
            None => (s, None),
        };
        let parts: Vec<&str> = core.split('.').collect();
        if parts.len() < 2 || parts.len() > 3 {
            return None;
        }
        let mut nums = [0u64; 3];
        for (i, part) in parts.iter().enumerate() {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            nums[i] = part.parse::<u64>().ok()?;
        }
        Some(Self { major: nums[0], minor: nums[1], patch: nums[2], prerelease: pre })
    }

    pub fn is_prerelease(&self) -> bool {
        self.prerelease.is_some()
    }

    /// Release tag form (`"v0.8.1"`).
    pub fn tag(&self) -> String {
        format!("v{self}")
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.prerelease {
            Some(p) => write!(f, "{}.{}.{}-{p}", self.major, self.minor, self.patch),
            None => write!(f, "{}.{}.{}", self.major, self.minor, self.patch),
        }
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.prerelease, &other.prerelease) {
                (None, None) => std::cmp::Ordering::Equal,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                (Some(a), Some(b)) => compare_prerelease(a, b),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_prerelease(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.split('.');
    let mut bi = b.split('.');
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) => {
                let is_num = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
                let ord = match (is_num(x), is_num(y)) {
                    (true, true) => x.len().cmp(&y.len()).then_with(|| x.cmp(y)),
                    (true, false) => std::cmp::Ordering::Less,
                    (false, true) => std::cmp::Ordering::Greater,
                    (false, false) => x.cmp(y),
                };
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

/// Strict replacement for `updater::is_newer`: returns `false` if either version is unreadable.
pub fn is_newer_strict(candidate: &str, installed: &str) -> bool {
    matches!((SemVer::parse(candidate), SemVer::parse(installed)), (Some(a), Some(b)) if a > b)
}

/// Parses dotted numeric OS versions (`"15.0"`, `"26.1.2"`, `"10.0.17763"`).
pub fn parse_os_version(raw: &str) -> Option<Vec<u64>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let mut out = Vec::with_capacity(parts.len());
    for p in parts {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        out.push(p.parse().ok()?);
    }
    Some(out)
}

/// Returns `true` when `current_os` meets `min_os` (or when `min_os` is absent).
/// Fails safe (`false`) if `min_os` is present but unparseable, or if `current_os` is lower.
pub fn meets_min_os(current_os: &str, min_os: Option<&str>) -> bool {
    let Some(min_raw) = min_os.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let Some(min) = parse_os_version(min_raw) else {
        return false;
    };
    let Some(cur) = parse_os_version(current_os) else {
        return false;
    };
    for i in 0..cur.len().max(min.len()) {
        let c = cur.get(i).copied().unwrap_or(0);
        let m = min.get(i).copied().unwrap_or(0);
        if c != m {
            return c > m;
        }
    }
    true
}

// MARK: - Signed policy wire format

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyEnvelope {
    pub payload: String,
    pub sigs: Vec<PolicySig>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicySig {
    pub key: String,
    pub sig: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PolicyLevel {
    #[default]
    Soft,
    /// Proactive non-blocking push: pre-stages quietly in background and shows an actionable Update Card.
    Recommended,
    Required,
    Unsafe,
    /// Future level unknown to this client: treated conservatively as `Required` if version is bad.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyPayload {
    pub v: u32,
    pub seq: u64,
    #[serde(default)]
    pub platforms: BTreeMap<String, PlatformPolicy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformPolicy {
    pub latest: String,
    #[serde(default)]
    pub min_os: Option<String>,
    #[serde(default)]
    pub min_version: Option<String>,
    #[serde(default)]
    pub blocked: Vec<String>,
    #[serde(default)]
    pub level: PolicyLevel,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PolicyError {
    TooLarge,
    MalformedEnvelope,
    InvalidSignature,
    MalformedPayload,
    UnsupportedSchemaVersion(u32),
    RollbackSeq { got: u64, min: u64 },
}

impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "policy exceeds size cap"),
            Self::MalformedEnvelope => write!(f, "malformed policy envelope"),
            Self::InvalidSignature => write!(f, "invalid policy signature"),
            Self::MalformedPayload => write!(f, "malformed policy payload"),
            Self::UnsupportedSchemaVersion(v) => write!(f, "unsupported policy schema v{v}"),
            Self::RollbackSeq { got, min } => write!(f, "policy seq {got} below floor {min}"),
        }
    }
}

/// Decodes a single 64-char hex-encoded 32-byte Ed25519 verifying key.
pub fn parse_hex_verifying_key(hex: &str) -> Option<VerifyingKey> {
    let h = hex.trim();
    if h.len() != 64 {
        return None;
    }
    let bytes: Vec<u8> = (0..32)
        .filter_map(|i| u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok())
        .collect();
    let arr: [u8; 32] = bytes.try_into().ok()?;
    VerifyingKey::from_bytes(&arr).ok()
}

/// Decodes hex-encoded 32-byte Ed25519 verifying keys.
pub fn parse_keys(keys: &[(&str, &str)]) -> Vec<(String, VerifyingKey)> {
    keys.iter()
        .filter_map(|(id, hex)| Some(((*id).to_string(), parse_hex_verifying_key(hex)?)))
        .collect()
}

/// Verifies `raw` bytes as a signed `PolicyEnvelope` against `keys` and rollback floor `min_seq`.
/// Never panics on adversarial, truncated, or HTML-captive-portal input.
pub fn verify_envelope(raw: &[u8], keys: &[(&str, &str)], min_seq: u64) -> Result<PolicyPayload, PolicyError> {
    if raw.len() > POLICY_MAX_BYTES {
        return Err(PolicyError::TooLarge);
    }
    let env: PolicyEnvelope = serde_json::from_slice(raw).map_err(|_| PolicyError::MalformedEnvelope)?;
    if env.payload.is_empty() || env.sigs.is_empty() {
        return Err(PolicyError::InvalidSignature);
    }
    let parsed_keys = parse_keys(keys);
    if parsed_keys.is_empty() {
        return Err(PolicyError::InvalidSignature);
    }
    let mut signed_msg = Vec::with_capacity(POLICY_DOMAIN.len() + env.payload.len());
    signed_msg.extend_from_slice(POLICY_DOMAIN);
    signed_msg.extend_from_slice(env.payload.as_bytes());

    let mut verified = false;
    for entry in &env.sigs {
        let Ok(sig_bytes) = B64.decode(entry.sig.trim()) else { continue };
        let Ok(sig) = Signature::from_slice(&sig_bytes) else { continue };
        // Match named key if present; otherwise allow any compiled-in key so rotation never bricks.
        let matching = parsed_keys.iter().any(|(id, vk)| (id == &entry.key || entry.key.is_empty()) && vk.verify(&signed_msg, &sig).is_ok());
        if matching {
            verified = true;
            break;
        }
    }
    if !verified {
        return Err(PolicyError::InvalidSignature);
    }

    let decoded = B64.decode(env.payload.trim()).map_err(|_| PolicyError::MalformedPayload)?;
    if decoded.len() > POLICY_MAX_BYTES {
        return Err(PolicyError::TooLarge);
    }
    let payload: PolicyPayload = serde_json::from_slice(&decoded).map_err(|_| PolicyError::MalformedPayload)?;
    if payload.v != 1 {
        return Err(PolicyError::UnsupportedSchemaVersion(payload.v));
    }
    let floor = min_seq.max(MIN_POLICY_SEQ);
    if payload.seq < floor {
        return Err(PolicyError::RollbackSeq { got: payload.seq, min: floor });
    }
    Ok(payload)
}

/// Sanitizes untrusted policy text (`why`, `notes`): plain single-line text, bounded length,
/// rejects anything URL-shaped to close the phishing surface.
pub fn sanitize_text(raw: &str, max_chars: usize) -> Option<String> {
    let mut collapsed = String::with_capacity(raw.len().min(max_chars));
    let mut last_space = true;
    for ch in raw.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !last_space {
                collapsed.push(' ');
                last_space = true;
            }
        } else {
            collapsed.push(ch);
            last_space = false;
        }
    }
    let clean = collapsed.trim();
    if clean.is_empty() || clean.chars().count() > max_chars {
        return None;
    }
    if looks_like_url(clean) {
        return None;
    }
    Some(clean.to_string())
}

fn looks_like_url(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    const FORBIDDEN: &[&str] = &[
        "://", "http:", "https:", "ftp:", "file:", "mailto:", "www.",
        ".com", ".net", ".org", ".io", ".dev", ".co/", ".gg", ".xyz", ".ru", ".cn",
        "bit.ly", "t.co", "tinyurl", "github.com",
    ];
    if FORBIDDEN.iter().any(|pat| lower.contains(pat)) {
        return true;
    }
    // Block `.app` TLD links (`evil.app`, `iris.app/dl`) while allowing the macOS bundle name `Iris.app`.
    lower.split_whitespace().any(|tok| {
        let trimmed = tok.trim_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '(' | ')' | '[' | ']' | '"' | '\'' | '`' | '“' | '”' | '‘' | '’'));
        trimmed.contains(".app") && trimmed != "iris.app"
    })
}

/// Built-in fallback copy when `why` is absent or rejected by the sanitizer.
pub const DEFAULT_REQUIRED_WHY: &str = "This copy of Iris has a known issue that the new version fixes.";
pub const DEFAULT_UNSAFE_WHY: &str = "This copy of Iris has a serious issue and should be updated before checking text.";
pub const DEFAULT_RECALLED_WHY: &str = "This copy of Iris has a known issue. A fix is on the way.";

// MARK: - Deterministic URL derivation

/// Release page URL derived strictly from compiled-in `RELEASE_TAG_BASE` and verified version.
pub fn release_page_url(target: &SemVer) -> String {
    format!("{RELEASE_TAG_BASE}{}", target.tag())
}

/// The file a release carries for `platform`. A Windows installer's signed manifest and its
/// signature sit beside it under the same name (`update_win::MANIFEST`, `SIGNATURE`).
pub fn release_asset(platform: &str) -> Option<&'static str> {
    match platform {
        PLATFORM_MACOS_ARM64 => Some("Iris.zip"),
        PLATFORM_WINDOWS_X64 => Some("Iris-Setup-x64.exe"),
        PLATFORM_WINDOWS_ARM64 => Some("Iris-Setup-arm64.exe"),
        _ => None,
    }
}

/// Asset download URL derived strictly from compiled-in `DOWNLOADS_BASE` (or a `127.0.0.1` test
/// base URL under test).
pub fn download_url(target: &SemVer, platform: &str, local_base: Option<&str>) -> Option<String> {
    let asset = release_asset(platform)?;
    let base = match local_base {
        Some(b) if b.starts_with("http://127.0.0.1:") => {
            let trimmed = b.trim_end_matches('/');
            return Some(format!("{trimmed}/files/{asset}"));
        }
        _ => DOWNLOADS_BASE,
    };
    Some(format!("{base}{}/{asset}", target.tag()))
}

// MARK: - Pure Verdict evaluation

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Unreadable installed version (e.g. `"dev"`), missing platform entry, or bad latest tag.
    Unknown,
    UpToDate,
    /// Quiet optional update available.
    Available { target: SemVer, notes: Vec<String> },
    /// Proactive non-blocking update: quietly pre-stages and shows an actionable Update Card.
    Recommended { target: SemVer, why: Option<String>, notes: Vec<String> },
    /// Hard update required (bypassable only when fix is unreachable / unreplaceable / stale / 2-strike failed).
    Required { target: SemVer, why: String, notes: Vec<String> },
    /// Emergency kill-switch for text/data-corrupting bugs (no "use anyway" bypass for checking text).
    Unsafe { target: SemVer, why: String, notes: Vec<String> },
    /// Current version is blocked or below `min_version`, but no installable newer target exists yet
    /// (e.g. Windows CI fix still building, or OS below `min_os`).
    Recalled { is_unsafe: bool, why: String },
}

impl Verdict {
    pub fn target(&self) -> Option<&SemVer> {
        match self {
            Self::Available { target, .. }
            | Self::Recommended { target, .. }
            | Self::Required { target, .. }
            | Self::Unsafe { target, .. } => Some(target),
            _ => None,
        }
    }

    pub fn is_hard(&self) -> bool {
        matches!(self, Self::Required { .. } | Self::Unsafe { .. } | Self::Recalled { .. })
    }

    #[cfg(test)]
    pub fn is_recommended(&self) -> bool {
        matches!(self, Self::Recommended { .. })
    }

    pub fn is_unsafe(&self) -> bool {
        matches!(self, Self::Unsafe { .. } | Self::Recalled { is_unsafe: true, .. })
    }

    pub fn notes(&self) -> &[String] {
        match self {
            Self::Available { notes, .. }
            | Self::Recommended { notes, .. }
            | Self::Required { notes, .. }
            | Self::Unsafe { notes, .. } => notes,
            _ => &[],
        }
    }

    pub fn why(&self) -> Option<&str> {
        match self {
            Self::Recommended { why, .. } => why.as_deref(),
            Self::Required { why, .. } | Self::Unsafe { why, .. } | Self::Recalled { why, .. } => Some(why),
            _ => None,
        }
    }
}

/// Evaluates `policy` for `platform`, `installed_raw`, and `current_os`.
pub fn evaluate(policy: &PolicyPayload, platform: &str, installed_raw: &str, current_os: &str) -> Verdict {
    let Some(installed) = SemVer::parse(installed_raw) else {
        return Verdict::Unknown;
    };
    let Some(entry) = policy.platforms.get(platform) else {
        return Verdict::Unknown;
    };
    let Some(latest) = SemVer::parse(&entry.latest) else {
        return Verdict::Unknown;
    };

    let blocked: Vec<SemVer> = entry.blocked.iter().filter_map(|s| SemVer::parse(s)).collect();
    let min_ver = entry.min_version.as_deref().and_then(SemVer::parse);

    let is_bad = min_ver.as_ref().is_some_and(|m| installed < *m) || blocked.iter().any(|b| *b == installed);

    // A target is valid iff strictly newer, not itself blocked, meets min_version, matches stability channel, and OS meets min_os.
    let channel_ok = installed.is_prerelease() || !latest.is_prerelease();
    let latest_blocked = blocked.iter().any(|b| *b == latest);
    let latest_meets_min = min_ver.as_ref().is_none_or(|m| latest >= *m);
    let os_ok = meets_min_os(current_os, entry.min_os.as_deref());
    let has_target = latest > installed && channel_ok && !latest_blocked && latest_meets_min && os_ok;

    let notes: Vec<String> = entry
        .notes
        .iter()
        .filter_map(|n| sanitize_text(n, MAX_NOTE_CHARS))
        .take(MAX_NOTES)
        .collect();
    let clean_why = entry.why.as_deref().and_then(|w| sanitize_text(w, MAX_WHY_CHARS));

    if is_bad && has_target {
        match entry.level {
            PolicyLevel::Unsafe => Verdict::Unsafe {
                target: latest,
                why: clean_why.unwrap_or_else(|| DEFAULT_UNSAFE_WHY.into()),
                notes,
            },
            // Soft/Recommended/Required/Unknown on a version marked bad (< min_version or in blocked) is still Required.
            PolicyLevel::Soft | PolicyLevel::Recommended | PolicyLevel::Required | PolicyLevel::Unknown => Verdict::Required {
                target: latest,
                why: clean_why.unwrap_or_else(|| DEFAULT_REQUIRED_WHY.into()),
                notes,
            },
        }
    } else if is_bad {
        let is_unsafe = entry.level == PolicyLevel::Unsafe;
        Verdict::Recalled {
            is_unsafe,
            why: clean_why.unwrap_or_else(|| if is_unsafe { DEFAULT_UNSAFE_WHY.into() } else { DEFAULT_RECALLED_WHY.into() }),
        }
    } else if has_target {
        if entry.level == PolicyLevel::Recommended {
            Verdict::Recommended { target: latest, why: clean_why, notes }
        } else {
            Verdict::Available { target: latest, notes }
        }
    } else {
        Verdict::UpToDate
    }
}

// MARK: - Pure Posture evaluation

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ambient {
    Quiet,
    Passive,
    SoftNudge,
    RecommendedNudge,
    HardNudge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BypassReason {
    Offline,
    AppTranslocated,
    ReadOnlyInstall,
    RepeatedInstallFailure,
    RecalledNoFixYet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GatePolicy {
    None,
    Block { allow_bypass: bool, bypass_reason: Option<BypassReason> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Posture {
    pub ambient: Ambient,
    /// Temporarily restore a hidden macOS menu bar flower until a Hard update finishes.
    pub restore_hidden_flower: bool,
    /// Command title replacing "Check for Updates…" in the menu bar slip (Slip Rule 2).
    pub slip_command: Option<String>,
    /// One-line status detail under the slip's sky band (Hard / Recalled only).
    pub slip_header_line: Option<String>,
    /// Quiet one-line update prompt shown below the Iris panel's footer when an update is pending.
    pub panel_strip: Option<String>,
    /// Whether Settings › Updates shows a subtle pending-update dot on its navigation row.
    pub show_settings_dot: bool,
    pub gate: GatePolicy,
    /// Whether the updater should quietly pre-download & verify the target in the background.
    pub should_stage: bool,
}

impl Posture {
    pub fn quiet() -> Self {
        Self {
            ambient: Ambient::Quiet,
            restore_hidden_flower: false,
            slip_command: None,
            slip_header_line: None,
            panel_strip: None,
            show_settings_dot: false,
            gate: GatePolicy::None,
            should_stage: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PostureInput<'a> {
    pub verdict: &'a Verdict,
    pub auto_check_enabled: bool,
    pub setup_complete: bool,
    pub is_release_build: bool,
    pub can_replace: bool,
    pub app_translocated: bool,
    pub staged_for_target: bool,
    pub online_known_offline: bool,
    pub failed_install_attempts: u32,
    pub feed_cached_at_epoch: Option<u64>,
    pub now_epoch: u64,
    pub last_soft_nudge_epoch: Option<u64>,
    pub last_hard_nudge_epoch: Option<u64>,
    pub last_nudged_version: Option<&'a str>,
    pub snoozed_version: Option<&'a str>,
    pub snoozed_until_epoch: Option<u64>,
}

/// Pure UI/behavior decision given the current verdict and environment facts.
pub fn decide_posture(i: &PostureInput<'_>) -> Posture {
    if !i.is_release_build || !i.setup_complete {
        return Posture::quiet();
    }
    // Opting out of background checks silences Available/Recommended/Required/non-unsafe Recalled verdicts,
    // but an emergency Unsafe kill-switch cannot be disarmed by the auto-check toggle.
    if !i.auto_check_enabled && !i.verdict.is_unsafe() {
        return Posture::quiet();
    }
    let stale_over_7d = i
        .feed_cached_at_epoch
        .is_some_and(|at| i.now_epoch > at && (i.now_epoch - at) >= REQUIRED_STALE_SECS);
    let target_str = i.verdict.target().map(ToString::to_string);
    let target_ref = target_str.as_deref();

    match i.verdict {
        Verdict::Unknown | Verdict::UpToDate => Posture::quiet(),
        Verdict::Available { .. } => Posture {
            ambient: if version_nudge_due(
                target_ref,
                i.last_nudged_version,
                i.last_soft_nudge_epoch,
                i.snoozed_version,
                i.snoozed_until_epoch,
                i.now_epoch,
                SOFT_NUDGE_COOLDOWN_SECS,
            ) {
                Ambient::SoftNudge
            } else {
                Ambient::Passive
            },
            restore_hidden_flower: false,
            slip_command: Some("Get the new Iris…".into()),
            slip_header_line: None,
            panel_strip: Some(if i.staged_for_target { "New Iris ready" } else { "A new Iris is out" }.into()),
            show_settings_dot: true,
            gate: GatePolicy::None,
            should_stage: false,
        },
        Verdict::Recommended { .. } => {
            let ambient = if version_nudge_due(
                target_ref,
                i.last_nudged_version,
                i.last_soft_nudge_epoch,
                i.snoozed_version,
                i.snoozed_until_epoch,
                i.now_epoch,
                RECOMMENDED_NUDGE_COOLDOWN_SECS,
            ) {
                Ambient::RecommendedNudge
            } else {
                Ambient::Passive
            };
            let should_stage = i.auto_check_enabled
                && i.can_replace
                && !i.app_translocated
                && !i.staged_for_target
                && i.failed_install_attempts < INSTALL_FAILURE_BYPASS_STRIKES;
            Posture {
                ambient,
                restore_hidden_flower: false,
                slip_command: Some(if i.staged_for_target { "Install the new Iris…" } else { "Get the new Iris…" }.into()),
                slip_header_line: None,
                panel_strip: Some(if i.staged_for_target { "New Iris ready" } else { "A new Iris is out" }.into()),
                show_settings_dot: true,
                gate: GatePolicy::None,
                should_stage,
            }
        }
        Verdict::Required { .. } => {
            let ambient = if version_nudge_due(
                target_ref,
                i.last_nudged_version,
                i.last_hard_nudge_epoch,
                i.snoozed_version,
                i.snoozed_until_epoch,
                i.now_epoch,
                HARD_NUDGE_COOLDOWN_SECS,
            ) {
                Ambient::HardNudge
            } else {
                Ambient::Passive
            };
            let bypass_reason = if i.app_translocated {
                Some(BypassReason::AppTranslocated)
            } else if !i.can_replace {
                Some(BypassReason::ReadOnlyInstall)
            } else if i.failed_install_attempts >= INSTALL_FAILURE_BYPASS_STRIKES {
                Some(BypassReason::RepeatedInstallFailure)
            } else if !i.staged_for_target && i.online_known_offline {
                Some(BypassReason::Offline)
            } else {
                None
            };
            // A cached Required verdict unconfirmed for >7 days drops from a gate to a persistent nudge.
            let gate = if stale_over_7d {
                GatePolicy::None
            } else {
                GatePolicy::Block { allow_bypass: bypass_reason.is_some(), bypass_reason }
            };
            let should_stage = i.auto_check_enabled && i.can_replace && !i.app_translocated && !i.staged_for_target && i.failed_install_attempts < INSTALL_FAILURE_BYPASS_STRIKES;
            Posture {
                ambient,
                restore_hidden_flower: true,
                slip_command: Some("Update Iris…".into()),
                slip_header_line: Some("A new Iris fixes an issue. Update when you can.".into()),
                panel_strip: Some("Update needed".into()),
                show_settings_dot: true,
                gate,
                should_stage,
            }
        }
        Verdict::Unsafe { .. } => {
            let ambient = if version_nudge_due(
                target_ref,
                i.last_nudged_version,
                i.last_hard_nudge_epoch,
                i.snoozed_version,
                i.snoozed_until_epoch,
                i.now_epoch,
                HARD_NUDGE_COOLDOWN_SECS,
            ) {
                Ambient::HardNudge
            } else {
                Ambient::Passive
            };
            let should_stage = i.auto_check_enabled && i.can_replace && !i.app_translocated && !i.staged_for_target && i.failed_install_attempts < INSTALL_FAILURE_BYPASS_STRIKES;
            Posture {
                ambient,
                restore_hidden_flower: true,
                slip_command: Some("Update Iris…".into()),
                slip_header_line: Some("Iris needs this update before it checks text again.".into()),
                panel_strip: Some("Update needed".into()),
                show_settings_dot: true,
                // Unsafe never offers "Fix my text" (`update_gate::ANYWAY`); Settings/Updates/Quit still work.
                gate: GatePolicy::Block { allow_bypass: false, bypass_reason: None },
                should_stage,
            }
        }
        Verdict::Recalled { is_unsafe, .. } => {
            let ambient = if nudge_due(i.last_hard_nudge_epoch, i.now_epoch, HARD_NUDGE_COOLDOWN_SECS) {
                Ambient::HardNudge
            } else {
                Ambient::Passive
            };
            let gate = if !is_unsafe && stale_over_7d {
                GatePolicy::None
            } else {
                GatePolicy::Block {
                    allow_bypass: !is_unsafe,
                    bypass_reason: (!is_unsafe).then_some(BypassReason::RecalledNoFixYet),
                }
            };
            Posture {
                ambient,
                restore_hidden_flower: true,
                slip_command: None,
                slip_header_line: Some("This copy of Iris has an issue. A fix is on the way.".into()),
                panel_strip: Some("Update needed".into()),
                show_settings_dot: true,
                gate,
                should_stage: false,
            }
        }
    }
}

// MARK: - Schedule & clock-skew arithmetic

/// Returns `true` when enough wall-clock time has elapsed since `last_nudge_epoch`.
/// If the system clock moved backwards (`now < last`), returns `true` so nudges never freeze forever.
pub fn nudge_due(last_nudge_epoch: Option<u64>, now_epoch: u64, cooldown_secs: u64) -> bool {
    match last_nudge_epoch {
        None => true,
        Some(last) if now_epoch < last => true,
        Some(last) => now_epoch - last >= cooldown_secs,
    }
}

/// Version-scoped nudge/snooze evaluator:
/// - Explicit per-version snooze (`snoozed_version == target`) stays quiet until `snoozed_until_epoch`
///   (bounded by `MAX_SNOOZE_SECS` so a backward clock jump can never freeze updates forever).
/// - A newer release (`last_nudged_version == Some(prev)` with `prev != target`) resets the cooldown
///   immediately so rapid releases don't stay muted behind an earlier 7-day cooldown.
/// - Otherwise applies `nudge_due(last_nudge_epoch, now_epoch, cooldown_secs)`.
pub fn version_nudge_due(
    target_version: Option<&str>,
    last_nudged_version: Option<&str>,
    last_nudge_epoch: Option<u64>,
    snoozed_version: Option<&str>,
    snoozed_until_epoch: Option<u64>,
    now_epoch: u64,
    cooldown_secs: u64,
) -> bool {
    if let (Some(tgt), Some(sv), Some(until)) = (target_version, snoozed_version, snoozed_until_epoch)
        && sv == tgt
        && now_epoch < until
        && (until - now_epoch) <= MAX_SNOOZE_SECS
        && last_nudge_epoch.is_none_or(|last| now_epoch >= last)
    {
        return false;
    }
    if let (Some(tgt), Some(last_v)) = (target_version, last_nudged_version)
        && last_v != tgt
    {
        return true;
    }
    nudge_due(last_nudge_epoch, now_epoch, cooldown_secs)
}

/// Computes seconds until the next background policy check using wall-clock timestamps.
/// `jitter_unit` is in `0.0..=1.0`. Handles backward clock jumps (`now < last` → check now).
pub fn next_check_delay(last_check_epoch: Option<u64>, now_epoch: u64, consecutive_failures: u32, jitter_unit: f64) -> u64 {
    let j = jitter_unit.clamp(0.0, 1.0);
    let interval = if consecutive_failures == 0 {
        CHECK_INTERVAL_MIN_SECS + (CHECK_JITTER_MAX_SECS as f64 * j).round() as u64
    } else {
        let shift = (consecutive_failures - 1).min(5);
        let base = (FAILURE_BASE_SECS.saturating_mul(1u64 << shift)).min(FAILURE_MAX_SECS);
        let jitter = ((base / 4) as f64 * j).round() as u64;
        base.saturating_add(jitter).min(FAILURE_MAX_SECS)
    };
    match last_check_epoch {
        None => 0,
        Some(last) if now_epoch < last => 0,
        Some(last) => interval.saturating_sub(now_epoch - last),
    }
}

/// How long the watcher sleeps before it looks at the clock again. Never longer than one ordinary gap: a
/// check that got through meanwhile (at wake, or asked for) ends the long wait after failures, and a watcher
/// still asleep for that one would miss the hours after it. `told_of_wake`: a Mac says when it wakes up;
/// elsewhere Iris has to look for itself, every half hour.
pub fn watcher_sleep(delay_secs: u64, told_of_wake: bool) -> u64 {
    let longest = if told_of_wake { CHECK_INTERVAL_MIN_SECS + CHECK_JITTER_MAX_SECS } else { 30 * 60 };
    delay_secs.clamp(60, longest)
}

/// Whether to download `target` ahead of time now. `last_try`: the version last tried, and when.
/// `hourly`: this comes from an hourly check, not from a start, a wake or somebody asking.
pub fn quiet_download_due(last_try: Option<(&SemVer, u64)>, target: &SemVer, now_epoch: u64, hourly: bool) -> bool {
    !hourly || last_try.is_none_or(|(version, at)| version != target || now_epoch < at || now_epoch - at >= QUIET_DOWNLOAD_AGAIN_SECS)
}

/// Returns `true` when an app launch or system wake should perform a lightweight ETag check now
/// instead of waiting for the next hourly one.
///
/// Always due when there is no cached policy yet, right after updating (`just_updated`), or if the
/// clock jumped backwards (`now < last`). Otherwise enforces `LAUNCH_OR_WAKE_COOLDOWN_SECS` (5 min)
/// so rapid restarts or lid flaps don't hammer the CDN.
pub fn launch_or_wake_check_due(
    last_check_epoch: Option<u64>,
    has_cached_policy: bool,
    just_updated: bool,
    now_epoch: u64,
) -> bool {
    if just_updated || !has_cached_policy {
        return true;
    }
    match last_check_epoch {
        None => true,
        Some(last) if now_epoch < last => true,
        Some(last) => now_epoch - last >= LAUNCH_OR_WAKE_COOLDOWN_SECS,
    }
}

/// Returns `true` when wall-clock time jumped forward by at least `SLEEP_DETECT_JUMP_SECS` across
/// a 60 s heartbeat tick, indicating the computer slept (covers Windows as well as macOS).
pub fn sleep_wake_detected(prev_epoch: u64, now_epoch: u64) -> bool {
    now_epoch.saturating_sub(prev_epoch) >= SLEEP_DETECT_JUMP_SECS
}

// MARK: - Tests

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn test_keypair(seed: u8) -> (SigningKey, String) {
        let sk = SigningKey::from_bytes(&[seed; 32]);
        let hex: String = sk.verifying_key().to_bytes().iter().map(|b| format!("{b:02x}")).collect();
        (sk, hex)
    }

    fn sign_policy(payload: &PolicyPayload, key_id: &str, sk: &SigningKey) -> Vec<u8> {
        let json = serde_json::to_vec(payload).unwrap();
        let b64 = B64.encode(&json);
        let mut msg = Vec::from(POLICY_DOMAIN);
        msg.extend_from_slice(b64.as_bytes());
        let sig = sk.sign(&msg);
        let env = PolicyEnvelope {
            payload: b64,
            sigs: vec![PolicySig { key: key_id.into(), sig: B64.encode(sig.to_bytes()) }],
        };
        serde_json::to_vec(&env).unwrap()
    }

    fn sample_payload(seq: u64, mac: PlatformPolicy) -> PolicyPayload {
        let mut platforms = BTreeMap::new();
        platforms.insert(PLATFORM_MACOS_ARM64.into(), mac);
        PolicyPayload { v: 1, seq, platforms }
    }

    fn mac_policy(latest: &str, min_version: Option<&str>, blocked: &[&str], level: PolicyLevel) -> PlatformPolicy {
        PlatformPolicy {
            latest: latest.into(),
            min_os: Some("15.0".into()),
            min_version: min_version.map(str::to_string),
            blocked: blocked.iter().map(|s| (*s).to_string()).collect(),
            level,
            why: Some("Replace could paste the wrong text.".into()),
            notes: vec!["Fixes Slack paste.".into()],
        }
    }

    #[test]
    fn semver_strict_parsing_and_ordering() {
        assert_eq!(SemVer::parse("dev"), None);
        assert_eq!(SemVer::parse(""), None);
        assert_eq!(SemVer::parse("update-feed"), None);
        assert_eq!(SemVer::parse("0.8.0.1"), None);
        assert_eq!(SemVer::parse("v0.8.1"), SemVer::parse("0.8.1"));
        assert!(SemVer::parse("0.10.0") > SemVer::parse("0.9.9"));
        assert!(SemVer::parse("0.8.0") > SemVer::parse("0.8.0-beta.2"));
        assert!(SemVer::parse("0.8.0-beta.10") > SemVer::parse("0.8.0-beta.2"));
        assert!(!is_newer_strict("v0.8.0", "dev"));
        assert!(!is_newer_strict("dev", "0.8.0"));
        assert!(is_newer_strict("v0.8.1", "0.8.0"));
    }

    #[test]
    fn os_version_comparison() {
        assert!(meets_min_os("15.0", Some("15.0")));
        assert!(meets_min_os("26.1", Some("15.0")));
        assert!(!meets_min_os("14.7", Some("15.0")));
        assert!(meets_min_os("10.0.26100", Some("10.0.17763")));
        assert!(!meets_min_os("10.0.17134", Some("10.0.17763")));
        assert!(meets_min_os("15.0", None));
        assert!(!meets_min_os("15.0", Some("invalid")));
    }

    #[test]
    fn envelope_signing_verification_rotation_and_rollback() {
        let (sk1, pub1) = test_keypair(1);
        let (sk2, pub2) = test_keypair(2);
        let (sk_evil, _) = test_keypair(99);
        let keys = [("k1", pub1.as_str()), ("k2", pub2.as_str())];

        let p = sample_payload(10, mac_policy("0.8.1", None, &[], PolicyLevel::Soft));
        let raw1 = sign_policy(&p, "k1", &sk1);
        let raw2 = sign_policy(&p, "k2", &sk2);
        let evil = sign_policy(&p, "k1", &sk_evil);

        assert_eq!(verify_envelope(&raw1, &keys, 1).unwrap().seq, 10);
        assert_eq!(verify_envelope(&raw2, &keys, 10).unwrap().seq, 10);
        assert_eq!(verify_envelope(&evil, &keys, 1), Err(PolicyError::InvalidSignature));
        assert_eq!(verify_envelope(&raw1, &keys, 11), Err(PolicyError::RollbackSeq { got: 10, min: 11 }));

        // Tampered payload rejected.
        let mut tampered = raw1.clone();
        tampered[20] ^= 0x01;
        assert!(verify_envelope(&tampered, &keys, 1).is_err());

        // Captive portal HTML rejected cleanly.
        assert_eq!(verify_envelope(b"<html><body>Sign in to Wi-Fi</body></html>", &keys, 1), Err(PolicyError::MalformedEnvelope));

        // Oversized input rejected before JSON parsing.
        let huge = vec![b' '; POLICY_MAX_BYTES + 1];
        assert_eq!(verify_envelope(&huge, &keys, 1), Err(PolicyError::TooLarge));
    }

    #[test]
    fn sanitizer_blocks_phishing_urls_and_oversized_text() {
        assert_eq!(sanitize_text("  Fixes a crash\non wake.  ", 160).as_deref(), Some("Fixes a crash on wake."));
        assert_eq!(sanitize_text("Download from https://evil.example/iris", 160), None);
        assert_eq!(sanitize_text("Visit www.iris-fix.com now", 160), None);
        assert_eq!(sanitize_text("Go to bit.ly/abc", 160), None);
        assert_eq!(sanitize_text(&"a".repeat(161), 160), None);
    }

    #[test]
    fn verdict_covers_soft_required_unsafe_recalled_min_os_and_dev() {
        // 0.8.0 blocked, 0.8.1 fixed, 0.8.2 soft follow-up (min_version 0.8.1):
        let p = sample_payload(5, mac_policy("0.8.2", Some("0.8.1"), &["0.8.0"], PolicyLevel::Required));
        // 0.8.0 is bad -> Required to 0.8.2 even if 0.8.2 is newer than 0.8.1.
        assert!(matches!(evaluate(&p, PLATFORM_MACOS_ARM64, "0.8.0", "15.2"), Verdict::Required { ref target, .. } if target.to_string() == "0.8.2"));
        // 0.8.1 meets min_version and isn't blocked -> Soft Available to 0.8.2!
        assert!(matches!(evaluate(&p, PLATFORM_MACOS_ARM64, "0.8.1", "15.2"), Verdict::Available { ref target, .. } if target.to_string() == "0.8.2"));
        // 0.8.2 -> UpToDate.
        assert_eq!(evaluate(&p, PLATFORM_MACOS_ARM64, "0.8.2", "15.2"), Verdict::UpToDate);
        // Newer local build 0.9.0 -> UpToDate (never downgrade).
        assert_eq!(evaluate(&p, PLATFORM_MACOS_ARM64, "0.9.0", "15.2"), Verdict::UpToDate);
        // Dev build -> Unknown.
        assert_eq!(evaluate(&p, PLATFORM_MACOS_ARM64, "dev", "15.2"), Verdict::Unknown);
        // Missing Windows platform entry -> Unknown.
        assert_eq!(evaluate(&p, PLATFORM_WINDOWS_X64, "0.8.0", "10.0.26100"), Verdict::Unknown);
        // OS too old for 0.8.2 while on blocked 0.8.0 -> Recalled (no installable target!).
        assert!(matches!(evaluate(&p, PLATFORM_MACOS_ARM64, "0.8.0", "14.5"), Verdict::Recalled { is_unsafe: false, .. }));

        // Two-hour CI hole: 0.8.0 is broken & still latest while 0.8.1 builds -> Recalled!
        let recalled = sample_payload(6, mac_policy("0.8.0", None, &["0.8.0"], PolicyLevel::Required));
        assert!(matches!(evaluate(&recalled, PLATFORM_MACOS_ARM64, "0.8.0", "15.2"), Verdict::Recalled { is_unsafe: false, .. }));

        // Unsafe emergency kill-switch.
        let unsafe_p = sample_payload(7, mac_policy("0.8.1", Some("0.8.1"), &[], PolicyLevel::Unsafe));
        assert!(matches!(evaluate(&unsafe_p, PLATFORM_MACOS_ARM64, "0.8.0", "15.2"), Verdict::Unsafe { ref target, .. } if target.to_string() == "0.8.1"));
    }

    #[test]
    fn posture_respects_offline_bypass_unsafe_strictness_staleness_and_opt_out() {
        let req = Verdict::Required {
            target: SemVer::parse("0.8.1").unwrap(),
            why: "Fixes paste.".into(),
            notes: vec![],
        };
        let base = PostureInput {
            verdict: &req,
            auto_check_enabled: true,
            setup_complete: true,
            is_release_build: true,
            can_replace: true,
            app_translocated: false,
            staged_for_target: false,
            online_known_offline: false,
            failed_install_attempts: 0,
            feed_cached_at_epoch: Some(1_000_000),
            now_epoch: 1_000_100,
            last_soft_nudge_epoch: None,
            last_hard_nudge_epoch: None,
            last_nudged_version: None,
            snoozed_version: None,
            snoozed_until_epoch: None,
        };

        // Reachable & installable Required -> strict gate, stages quietly, restores hidden flower.
        let p = decide_posture(&base);
        assert_eq!(p.gate, GatePolicy::Block { allow_bypass: false, bypass_reason: None });
        assert!(p.should_stage);
        assert!(p.restore_hidden_flower);
        assert_eq!(p.slip_command.as_deref(), Some("Update Iris…"));

        // Offline without staged fix -> bypass allowed (plane rule!).
        let offline = PostureInput { online_known_offline: true, ..base.clone() };
        assert_eq!(decide_posture(&offline).gate, GatePolicy::Block { allow_bypass: true, bypass_reason: Some(BypassReason::Offline) });

        // Offline WITH staged fix -> installable offline, no bypass needed!
        let offline_staged = PostureInput { online_known_offline: true, staged_for_target: true, ..base.clone() };
        assert_eq!(decide_posture(&offline_staged).gate, GatePolicy::Block { allow_bypass: false, bypass_reason: None });

        // Two failed installs -> bypass allowed + stops auto-staging.
        let two_strikes = PostureInput { failed_install_attempts: 2, ..base.clone() };
        let p2 = decide_posture(&two_strikes);
        assert_eq!(p2.gate, GatePolicy::Block { allow_bypass: true, bypass_reason: Some(BypassReason::RepeatedInstallFailure) });
        assert!(!p2.should_stage);

        // Stale > 7 days -> Required drops from gate to persistent nudge.
        let stale = PostureInput { now_epoch: 1_000_000 + REQUIRED_STALE_SECS + 1, ..base.clone() };
        assert_eq!(decide_posture(&stale).gate, GatePolicy::None);
        assert_eq!(decide_posture(&stale).ambient, Ambient::HardNudge);

        // Opt-out (auto_check_enabled = false) silences Required, but NEVER disarms Unsafe!
        assert_eq!(decide_posture(&PostureInput { auto_check_enabled: false, ..base.clone() }), Posture::quiet());
        let uns = Verdict::Unsafe {
            target: SemVer::parse("0.8.1").unwrap(),
            why: "Data bug.".into(),
            notes: vec![],
        };
        let uns_opt_out = decide_posture(&PostureInput { verdict: &uns, auto_check_enabled: false, ..base.clone() });
        assert_eq!(uns_opt_out.gate, GatePolicy::Block { allow_bypass: false, bypass_reason: None });
        assert!(!uns_opt_out.should_stage);
        assert!(uns_opt_out.restore_hidden_flower);

        // Unsafe when opted in & offline -> STILL no bypass!
        let uns_offline = PostureInput { verdict: &uns, online_known_offline: true, now_epoch: 1_000_000 + REQUIRED_STALE_SECS + 100, ..base.clone() };
        assert_eq!(decide_posture(&uns_offline).gate, GatePolicy::Block { allow_bypass: false, bypass_reason: None });
    }

    #[test]
    fn schedule_handles_backoff_and_backward_clock_skew() {
        assert_eq!(next_check_delay(None, 1000, 0, 0.5), 0);
        // About once an hour: 50 to 70 minutes, an hour in the middle. 20 minutes on, 40 are left.
        assert_eq!(next_check_delay(Some(10_000), 10_000, 0, 0.0), 50 * 60);
        assert_eq!(next_check_delay(Some(10_000), 10_000, 0, 0.5), 60 * 60);
        assert_eq!(next_check_delay(Some(10_000), 10_000, 0, 1.0), 70 * 60);
        assert_eq!(next_check_delay(Some(10_000), 10_000 + 20 * 60, 0, 0.5), 40 * 60);
        // Clock jumped backwards -> check now!
        assert_eq!(next_check_delay(Some(50_000), 40_000, 0, 0.5), 0);
        // Failure backoff grows 1h -> 2h -> 4h ... capped at 24h.
        assert_eq!(next_check_delay(Some(10_000), 10_000, 1, 0.0), 3600);
        assert_eq!(next_check_delay(Some(10_000), 10_000, 2, 0.0), 7200);
        assert_eq!(next_check_delay(Some(10_000), 10_000, 10, 0.0), 24 * 3600);
        // Backward clock jump does not freeze nudge cooldown.
        assert!(nudge_due(Some(99_999), 1_000, SOFT_NUDGE_COOLDOWN_SECS));
        assert!(!nudge_due(Some(1_000), 1_000 + 86_400, SOFT_NUDGE_COOLDOWN_SECS));
        assert!(nudge_due(Some(1_000), 1_000 + SOFT_NUDGE_COOLDOWN_SECS, SOFT_NUDGE_COOLDOWN_SECS));
    }

    #[test]
    fn iris_never_asks_more_often_when_github_fails() {
        for j in 0..=10 {
            let jitter = j as f64 / 10.0;
            let mut before = next_check_delay(Some(10_000), 10_000, 0, jitter);
            for failures in 1..12 {
                let wait = next_check_delay(Some(10_000), 10_000, failures, jitter);
                assert!(wait >= before, "{failures} failures, jitter {jitter}: {wait} after {before}");
                before = wait;
            }
        }
    }

    /// Runs the watcher as `update_watch::init` does, a day long, and says when it asked. `fails` and
    /// `also_asked`: at which seconds GitHub fails, and when another check gets through.
    fn a_day(told_of_wake: bool, fails: impl Fn(u64) -> bool, also_asked: &[u64]) -> Vec<u64> {
        let (mut now, mut last, mut failures, mut asked) = (1_000_000, Some(1_000_000), 0, vec![]);
        let mut rng = fastrand::Rng::with_seed(7);
        let start = now;
        while now < start + 86_400 {
            let next = now + watcher_sleep(next_check_delay(last, now, failures, rng.f64()), told_of_wake);
            for at in also_asked.iter().map(|at| start + at).filter(|at| (now..next).contains(at)) {
                (last, failures) = (Some(at), 0);
            }
            now = next;
            if next_check_delay(last, now, failures, rng.f64()) == 0 {
                failures = if fails(now - start) { failures + 1 } else { 0 };
                last = Some(now);
                asked.push(now - start);
            }
        }
        asked
    }

    #[test]
    fn a_running_iris_asks_about_once_an_hour_all_day() {
        for told_of_wake in [true, false] {
            let asked = a_day(told_of_wake, |_| false, &[]);
            assert!((19..=26).contains(&asked.len()), "{} times a day", asked.len());
            for (a, b) in std::iter::once(&0).chain(&asked).zip(&asked) {
                assert!((50 * 60..=75 * 60).contains(&(b - a)), "{} s between two", b - a);
            }
        }
    }

    #[test]
    fn a_check_that_gets_through_ends_the_long_wait_after_failures() {
        // GitHub fails for the first 8 hours: a handful of tries. Then somebody presses Check for updates.
        let back = 8 * 3600;
        for told_of_wake in [true, false] {
            let asked = a_day(told_of_wake, |at| at < back, &[back]);
            assert!(asked.iter().filter(|&&at| at < back).count() <= 4, "{asked:?}");
            let next = asked.iter().find(|&&at| at > back).unwrap();
            // The watcher wakes from the sleep it was in, at most one gap long, and waits what is left.
            assert!(next - back <= 80 * 60, "{} s later", next - back);
        }
        assert_eq!(watcher_sleep(16 * 3600, true), 70 * 60);
        assert_eq!(watcher_sleep(16 * 3600, false), 30 * 60);
        assert_eq!(watcher_sleep(0, true), 60);
    }

    #[test]
    fn a_quiet_download_that_failed_isnt_tried_every_hour() {
        let (new, newer) = (SemVer::parse("0.9.1").unwrap(), SemVer::parse("0.9.2").unwrap());
        let tried = Some((&new, 10_000));
        assert!(quiet_download_due(None, &new, 10_000, true));
        assert!(!quiet_download_due(tried, &new, 10_000 + 3600, true));
        assert!(quiet_download_due(tried, &new, 10_000 + QUIET_DOWNLOAD_AGAIN_SECS, true));
        assert!(quiet_download_due(tried, &newer, 10_000 + 3600, true), "another version is another download");
        assert!(quiet_download_due(tried, &new, 10_000 + 3600, false), "a start, a wake or a press tries as before");
        assert!(quiet_download_due(tried, &new, 9_000, true), "the clock was set back");
    }

    #[test]
    fn launch_or_wake_check_respects_cooldown_and_handles_edge_cases() {
        // No cached policy or just updated -> always due immediately, even right after a check.
        assert!(launch_or_wake_check_due(Some(10_000), false, false, 10_005));
        assert!(launch_or_wake_check_due(Some(10_000), true, true, 10_005));
        assert!(launch_or_wake_check_due(None, true, false, 10_005));
        // Cached policy checked < 5 min ago -> skip redundant CDN request.
        assert!(!launch_or_wake_check_due(Some(10_000), true, false, 10_000 + LAUNCH_OR_WAKE_COOLDOWN_SECS - 1));
        // Cached policy checked >= 5 min ago (well under the hourly gap) -> due on launch/wake.
        assert!(launch_or_wake_check_due(Some(10_000), true, false, 10_000 + LAUNCH_OR_WAKE_COOLDOWN_SECS));
        assert!(launch_or_wake_check_due(Some(10_000), true, false, 10_000 + 600));
        // Backward clock jump -> check now rather than freezing.
        assert!(launch_or_wake_check_due(Some(50_000), true, false, 40_000));
    }

    #[test]
    fn sleep_wake_detector_handles_normal_ticks_sleep_and_backward_clock() {
        // Normal 60 s heartbeat tick is not a wake from sleep.
        assert!(!sleep_wake_detected(10_000, 10_060));
        assert!(!sleep_wake_detected(10_000, 10_000 + SLEEP_DETECT_JUMP_SECS - 1));
        // Timer paused across sleep -> wall clock jumps forward >= 3 min.
        assert!(sleep_wake_detected(10_000, 10_000 + SLEEP_DETECT_JUMP_SECS));
        assert!(sleep_wake_detected(10_000, 13_600));
        // Backward clock jump does not panic or spuriously trigger sleep wake.
        assert!(!sleep_wake_detected(50_000, 40_000));
    }

    #[test]
    fn recommended_tier_pre_stages_without_gating_and_respects_version_scoped_snooze() {
        let p = sample_payload(8, mac_policy("0.9.6", Some("0.9.2"), &[], PolicyLevel::Recommended));
        // Below min_version -> still Required!
        assert!(matches!(evaluate(&p, PLATFORM_MACOS_ARM64, "0.9.0", "15.2"), Verdict::Required { ref target, .. } if target.to_string() == "0.9.6"));
        // Meets min_version but older than latest -> Recommended!
        let rec = evaluate(&p, PLATFORM_MACOS_ARM64, "0.9.5", "15.2");
        assert!(matches!(rec, Verdict::Recommended { ref target, .. } if target.to_string() == "0.9.6"));
        assert!(!rec.is_hard() && rec.is_recommended());

        let base = PostureInput {
            verdict: &rec,
            auto_check_enabled: true,
            setup_complete: true,
            is_release_build: true,
            can_replace: true,
            app_translocated: false,
            staged_for_target: false,
            online_known_offline: false,
            failed_install_attempts: 0,
            feed_cached_at_epoch: Some(1_000_000),
            now_epoch: 1_000_100,
            last_soft_nudge_epoch: None,
            last_hard_nudge_epoch: None,
            last_nudged_version: None,
            snoozed_version: None,
            snoozed_until_epoch: None,
        };
        let post = decide_posture(&base);
        assert_eq!(post.ambient, Ambient::RecommendedNudge);
        assert_eq!(post.gate, GatePolicy::None);
        assert!(post.should_stage);
        assert!(!post.restore_hidden_flower);
        assert!(post.show_settings_dot);
        assert_eq!(post.panel_strip.as_deref(), Some("A new Iris is out"));

        // Once staged, slip & panel copy reflect ready-to-install state.
        let staged = decide_posture(&PostureInput { staged_for_target: true, ..base.clone() });
        assert!(!staged.should_stage);
        assert_eq!(staged.slip_command.as_deref(), Some("Install the new Iris…"));
        assert_eq!(staged.panel_strip.as_deref(), Some("New Iris ready"));

        // Explicit Later snooze on 0.9.6 silences 0.9.6 for 48 h, even past 24 h cooldown.
        let snoozed = PostureInput {
            now_epoch: 1_000_000 + 30 * 3600,
            last_soft_nudge_epoch: Some(1_000_000),
            last_nudged_version: Some("0.9.6"),
            snoozed_version: Some("0.9.6"),
            snoozed_until_epoch: Some(1_000_000 + RECOMMENDED_SNOOZE_SECS),
            ..base.clone()
        };
        assert_eq!(decide_posture(&snoozed).ambient, Ambient::Passive);

        // When 0.9.7 ships 10 hours later, 0.9.6's snooze & cooldown DO NOT mute 0.9.7!
        let newer = Verdict::Recommended {
            target: SemVer::parse("0.9.7").unwrap(),
            why: None,
            notes: vec![],
        };
        let next_ver = PostureInput {
            verdict: &newer,
            now_epoch: 1_000_000 + 10 * 3600,
            ..snoozed.clone()
        };
        assert_eq!(decide_posture(&next_ver).ambient, Ambient::RecommendedNudge);

        // Backward clock jump past MAX_SNOOZE_SECS never freezes snoozed version forever.
        let skewed = PostureInput { now_epoch: 100, ..snoozed };
        assert_eq!(decide_posture(&skewed).ambient, Ambient::RecommendedNudge);
    }

    #[test]
    fn compiled_policy_keys_parse_cleanly() {
        assert_eq!(parse_keys(POLICY_KEYS).len(), 2);
    }
}
