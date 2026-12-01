//! Windows: installing a release Iris found (`update_install`), verified by Iris's own Ed25519
//! release signature (distinct from the policy key):
//!
//! - A release carries `Iris-Setup-x64.exe`, `Iris-Setup-x64.manifest`, and `.sig`. The manifest
//!   is three lines (`LABEL`, the version, the installer's SHA-256), signed with Ed25519 by the
//!   maintainer's release key (`RELEASE_KEYS` committed in source, or `IRIS_UPDATE_KEYS` at build
//!   time for test builds).
//! - The version comes from the signed manifest, must match the expected target (when given), and
//!   must be strictly newer than this copy (`update_policy::is_newer_strict`): an old signed
//!   installer can never be played back as a downgrade.
//! - Fails closed: no signature, a bad one, a version mismatch, or a hash that differs -> nothing
//!   is installed, and the person is told why in plain words.
//! - Downloads into a version-scoped folder under `%LOCALAPPDATA%\Iris\update\<version>` (never
//!   `%TEMP%`), checking free disk space first, reporting real byte progress, and supporting Cancel.
//! - The PowerShell launcher writes a `started.flag` handshake BEFORE Iris quits (so Group Policy
//!   blocking PowerShell leaves Iris running instead of vanishing), retries Inno Setup once on a
//!   transient file lock, writes `last-update-result.json` with the real exit code, and reopens Iris.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

pub const SETUP: &str = "Iris-Setup-x64.exe";
pub const MANIFEST: &str = "Iris-Setup-x64.manifest";
pub const SIGNATURE: &str = "Iris-Setup-x64.manifest.sig";
const LABEL: &str = "iris windows release v1";

/// Committed public release keys (primary + offline backup), matching `.github/workflows/windows-beta.yml`.
const DEFAULT_RELEASE_KEYS: &str =
    "ae33a43cf482523d05b7ea1a0098cf651c944a75f317aaf6b61a54501f9ce26e,89fe729fc6e8bf9edb745aae5bd5709eba2bc1495238c07c541562a61939df4a";

const BROKEN: &str = "The download wasn't a whole Iris, so nothing changed.";
const UNSIGNED: &str = "The download isn't signed as Iris, so nothing changed.";
const OFFLINE: &str = "Couldn't reach GitHub. Check your connection and try again.";
const NO_SPACE: &str = "Not enough free space on this PC to download the update.";
const CANCELLED: &str = "Update cancelled.";

/// Progress and cancellation handles shared with `update_install`.
pub struct DownloadControl {
    pub downloaded: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
    pub verifying: Arc<AtomicBool>,
    pub child_pid: Arc<AtomicU32>,
    pub cancelled: Arc<AtomicBool>,
}

/// The public keys built into this copy (hex, comma-separated, env override or committed defaults).
fn keys() -> Vec<VerifyingKey> {
    let raw = option_env!("IRIS_UPDATE_KEYS")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(DEFAULT_RELEASE_KEYS);
    raw.split(',')
        .filter_map(|h| {
            let h = h.trim();
            if h.len() != 64 {
                return None;
            }
            let bytes: Vec<u8> = (0..32).filter_map(|i| u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok()).collect();
            VerifyingKey::from_bytes(&bytes.try_into().ok()?).ok()
        })
        .collect()
}

/// Whether this copy can install a release at all (at least one release verifying key built in).
pub fn can_verify() -> bool {
    !keys().is_empty()
}

/// The manifest's version and SHA-256, if it's one, signed by a built-in release key.
pub fn verified(manifest: &[u8], signature: &[u8]) -> Option<(String, String)> {
    let sig = Signature::from_slice(signature).ok()?;
    if !keys().iter().any(|k| k.verify(manifest, &sig).is_ok()) {
        return None;
    }
    let text = std::str::from_utf8(manifest).ok()?;
    let mut lines = text.lines();
    if lines.next()? != LABEL {
        return None;
    }
    let version = lines.next()?.strip_prefix("version ")?.trim().to_string();
    let sha = lines.next()?.strip_prefix("sha256 ")?.trim().to_lowercase();
    (sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then_some((version, sha))
}

pub fn sha256_of(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Free bytes available on the volume holding `dir`.
pub fn free_disk_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free_avail = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free_avail), None, None) };
    ok.is_ok().then_some(free_avail)
}

/// True when Iris is running elevated (Administrator), which would install a per-user Inno Setup
/// package into the admin account's profile instead of the user's own `%LOCALAPPDATA%\Programs\Iris`.
pub fn is_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

fn content_length(url: &str) -> Option<u64> {
    use std::os::windows::process::CommandExt;
    let out = Command::new("curl.exe")
        .args(["--head", "--location", "--silent", "--max-time", "10", url])
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .rev()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<u64>().ok()).flatten()
        })
        .filter(|&n| n > 0)
}

fn download_small(url: &str, to: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let out = Command::new("curl.exe")
        .args([
            "--location",
            "--fail",
            "--silent",
            "--show-error",
            "--retry",
            "2",
            "--max-time",
            "30",
            "--output",
        ])
        .arg(to)
        .arg(url)
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|_| OFFLINE.to_string())?;
    if out.status.success() { Ok(()) } else { Err(OFFLINE.into()) }
}

fn download_tracked(url: &str, to: &Path, ctrl: Option<&DownloadControl>) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    if ctrl.is_some_and(|c| c.cancelled.load(Ordering::SeqCst)) {
        return Err(CANCELLED.into());
    }
    let total = content_length(url);
    if let (Some(c), Some(t)) = (ctrl, total) {
        c.total.store(t, Ordering::SeqCst);
    }
    if let Some(dir) = to.parent()
        && let Some(free) = free_disk_bytes(dir)
    {
        let need = total.map_or(250 * 1024 * 1024, |t| t.saturating_mul(3).max(250 * 1024 * 1024));
        if free < need {
            return Err(NO_SPACE.into());
        }
    }

    let mut child = Command::new("curl.exe")
        .args([
            "--location",
            "--fail",
            "--silent",
            "--show-error",
            "--continue-at",
            "-",
            "--speed-limit",
            "1000",
            "--speed-time",
            "25",
            "--retry",
            "2",
            "--max-time",
            "900",
            "--output",
        ])
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(0x0800_0000)
        .spawn()
        .map_err(|_| OFFLINE.to_string())?;

    if let Some(c) = ctrl {
        c.child_pid.store(child.id(), Ordering::SeqCst);
    }
    loop {
        if let Some(c) = ctrl {
            if let Ok(m) = std::fs::metadata(to) {
                c.downloaded.store(m.len(), Ordering::SeqCst);
            }
            if c.cancelled.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                c.child_pid.store(0, Ordering::SeqCst);
                return Err(CANCELLED.into());
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if let Some(c) = ctrl {
                    c.child_pid.store(0, Ordering::SeqCst);
                    if let Ok(m) = std::fs::metadata(to) {
                        c.downloaded.store(m.len(), Ordering::SeqCst);
                    }
                }
                if status.success() {
                    return Ok(());
                }
                // curl exit 23 = write error (commonly disk full).
                return Err(if status.code() == Some(23) { NO_SPACE.into() } else { OFFLINE.into() });
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(120)),
            Err(_) => return Err(OFFLINE.into()),
        }
    }
}

/// Where updates are downloaded to: `%LOCALAPPDATA%\Iris\update`.
pub fn folder() -> PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("Iris")
        .join("update")
}

/// Downloads and verifies the Windows release into a version-scoped folder under
/// `%LOCALAPPDATA%\Iris\update\<version>`. If already verified in that folder, re-checks its
/// signature and SHA-256 and returns immediately without re-downloading.
pub fn fetch(
    setup_url: &str,
    installed: &str,
    expected_version: Option<&str>,
    ctrl: Option<&DownloadControl>,
) -> Result<(PathBuf, String), String> {
    if is_elevated() {
        return Err("Iris is running as administrator, so it can't update itself here. Download the installer instead.".into());
    }
    let base = setup_url.strip_suffix(SETUP).ok_or_else(|| BROKEN.to_string())?;
    let root = folder();
    std::fs::create_dir_all(&root).map_err(|_| "Iris couldn't make room for the download.".to_string())?;

    // Download & verify manifest + signature first (tiny, before allocating space for the installer).
    let probe_dir = root.join(format!("probe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&probe_dir);
    std::fs::create_dir_all(&probe_dir).map_err(|_| "Iris couldn't make room for the download.".to_string())?;
    let (m_tmp, s_tmp) = (probe_dir.join(MANIFEST), probe_dir.join(SIGNATURE));
    let manifest_res = download_small(&format!("{base}{MANIFEST}"), &m_tmp)
        .and_then(|()| download_small(&format!("{base}{SIGNATURE}"), &s_tmp));
    if manifest_res.is_err() {
        let _ = std::fs::remove_dir_all(&probe_dir);
        return Err(UNSIGNED.into());
    }
    let (m, s) = (std::fs::read(&m_tmp).unwrap_or_default(), std::fs::read(&s_tmp).unwrap_or_default());
    let _ = std::fs::remove_dir_all(&probe_dir);

    let Some((version, sha)) = verified(&m, &s) else {
        return Err(UNSIGNED.into());
    };
    if let Some(expected) = expected_version
        && crate::update_policy::SemVer::parse(&version) != crate::update_policy::SemVer::parse(expected)
    {
        return Err(BROKEN.into());
    }
    if !crate::update_policy::is_newer_strict(&version, installed) {
        return Err(format!("The download is Iris {version}, not newer than this one, so nothing changed."));
    }

    let ver_dir = root.join(format!("v-{version}"));
    std::fs::create_dir_all(&ver_dir).map_err(|_| "Iris couldn't make room for the download.".to_string())?;
    let setup = ver_dir.join(SETUP);
    let manifest = ver_dir.join(MANIFEST);
    let sig = ver_dir.join(SIGNATURE);
    let verified_marker = ver_dir.join(".verified");
    let _ = std::fs::write(&manifest, &m);
    let _ = std::fs::write(&sig, &s);

    // Reuse an already-staged verified installer if its SHA-256 still matches.
    if setup.exists() && verified_marker.exists() && sha256_of(&setup).as_deref() == Some(sha.as_str()) {
        if let Some(c) = ctrl
            && let Ok(meta) = std::fs::metadata(&setup)
        {
            c.total.store(meta.len(), Ordering::SeqCst);
            c.downloaded.store(meta.len(), Ordering::SeqCst);
        }
        return Ok((setup, version));
    }

    let _ = std::fs::remove_file(&verified_marker);
    download_tracked(setup_url, &setup, ctrl)?;
    if let Some(c) = ctrl {
        c.verifying.store(true, Ordering::SeqCst);
    }
    if sha256_of(&setup).as_deref() != Some(sha.as_str()) {
        let _ = std::fs::remove_file(&setup);
        return Err(BROKEN.into());
    }
    let _ = std::fs::write(&verified_marker, format!("{version}\n{sha}\n"));
    Ok((setup, version))
}

/// Re-verifies a staged Windows installer against its signed manifest right before launching.
pub fn reverify_staged(setup: &Path, expected_version: &str, installed: &str) -> Result<(), String> {
    let dir = setup.parent().ok_or_else(|| BROKEN.to_string())?;
    let m = std::fs::read(dir.join(MANIFEST)).map_err(|_| UNSIGNED.to_string())?;
    let s = std::fs::read(dir.join(SIGNATURE)).map_err(|_| UNSIGNED.to_string())?;
    let Some((version, sha)) = verified(&m, &s) else {
        return Err(UNSIGNED.into());
    };
    if crate::update_policy::SemVer::parse(&version) != crate::update_policy::SemVer::parse(expected_version)
        || !crate::update_policy::is_newer_strict(&version, installed)
    {
        return Err(BROKEN.into());
    }
    if sha256_of(setup).as_deref() != Some(sha.as_str()) {
        return Err(BROKEN.into());
    }
    Ok(())
}

/// Escapes a Windows path as a PowerShell single-quoted literal (`'...'` with `'` doubled) so
/// usernames containing `$`, backticks, or quotes can never expand or break the installer script.
fn ps_quote(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', "''"))
}

/// Starts the PowerShell launcher that installs `setup` once Iris (`pid`) exits, retries Inno Setup
/// once on a transient lock, writes `last-update-result.json`, and reopens Iris.
///
/// Waits up to 3 seconds for `started.flag` before returning `Ok(())`, so if Group Policy or
/// Defender blocks PowerShell execution, Iris does NOT quit into nothingness.
pub fn launch(setup: &Path, pid: u32, result_file: &Path) -> Result<(), String> {
    let dir = setup.parent().unwrap_or(Path::new("."));
    let app = std::env::current_exe().map_err(|e| e.to_string())?;
    let log = folder().with_file_name("update.log");
    let script = dir.join("install.ps1");
    let started_flag = dir.join("started.flag");
    let setup_log = dir.join("setup.log");
    let _ = std::fs::remove_file(&started_flag);
    let _ = std::fs::remove_file(result_file);

    // UTF-8 with BOM + pure ASCII script body + single-quoted literal paths so Windows PowerShell 5.1
    // handles non-ASCII folders and `$` / backtick usernames cleanly without variable expansion.
    let body = format!(
        r#"$ErrorActionPreference = "Continue"
$startedPath = {started}
$setupPath = {setup}
$logPath = {log}
$resultPath = {result}
$folderPrefix = {folder} + '\*'
$setupLogArg = '/LOG="' + {setup_log} + '"'
$appPath = {app}
"started" | Set-Content -LiteralPath $startedPath -Encoding ascii
"-- $(Get-Date -Format s) installing $setupPath" | Add-Content -LiteralPath $logPath
for ($i = 0; $i -lt 300 -and (Get-Process -Id {pid} -ErrorAction SilentlyContinue); $i++) {{ Start-Sleep -Milliseconds 100 }}
if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{
    '{{"ok":false,"exitCode":-1,"stage":"quit-timeout","error":"Iris did not finish closing in time."}}' | Set-Content -LiteralPath $resultPath -Encoding ascii
    exit 1
}}
for ($i = 0; $i -lt 100 -and (Get-Process iris-brain, llama-server -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -like $folderPrefix }}); $i++) {{ Start-Sleep -Milliseconds 100 }}
$code = -1
for ($try = 1; $try -le 2; $try++) {{
    $p = Start-Process -FilePath $setupPath -ArgumentList "/VERYSILENT","/SUPPRESSMSGBOXES","/NORESTART",$setupLogArg -Wait -PassThru
    $code = $p.ExitCode
    "installer try $try exit $code" | Add-Content -LiteralPath $logPath
    if ($code -eq 0) {{ break }}
    Start-Sleep -Seconds 3
}}
if ($code -eq 0) {{
    '{{"ok":true,"exitCode":0,"stage":"inno"}}' | Set-Content -LiteralPath $resultPath -Encoding ascii
}} else {{
    ('{{"ok":false,"exitCode":' + $code + ',"stage":"inno","error":"Installer exited with code ' + $code + '."}}') | Set-Content -LiteralPath $resultPath -Encoding ascii
}}
Start-Process -FilePath $appPath
"#,
        started = ps_quote(&started_flag),
        setup = ps_quote(setup),
        log = ps_quote(&log),
        pid = pid,
        result = ps_quote(result_file),
        folder = ps_quote(app.parent().unwrap_or(Path::new("."))),
        setup_log = ps_quote(&setup_log),
        app = ps_quote(&app),
    );
    std::fs::write(&script, format!("\u{feff}{body}")).map_err(|e| e.to_string())?;

    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let start = |flags: u32| {
        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&script)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags)
            .spawn()
    };
    let mut child = start(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| start(CREATE_NO_WINDOW))
        .map_err(|e| e.to_string())?;

    // Handshake: confirm PowerShell actually started the script before Iris quits.
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        if started_flag.exists() {
            return Ok(());
        }
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if started_flag.exists() {
        return Ok(());
    }
    Err("Windows blocked the update helper from starting. Download the installer instead.".into())
}
