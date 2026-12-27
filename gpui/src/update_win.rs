//! Windows: installing a release Iris found (`update_install`), verified by Iris's own Ed25519
//! release signature (distinct from the policy key):
//!
//! - A release carries `Iris-Setup-x64.exe`, `Iris-Setup-x64.manifest`, and `.sig` (and the same
//!   three as `Iris-Setup-arm64` for Windows on ARM; each copy of Iris takes its own). The manifest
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
//!   Iris waits for it as long as it's still starting (`update_install::helper_start`): on a slow
//!   or busy PC Windows can take half a minute.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::record::UpdateWhy;
use crate::update_install::{self, DownloadControl, Halt, HelperStart, Unfit};

// This copy's own installer on a release (`update_policy::release_asset` names the same file):
// the native ARM build updates to ARM installers, every other Windows build to x64 ones.
#[cfg(all(windows, target_arch = "aarch64"))]
pub const SETUP: &str = "Iris-Setup-arm64.exe";
#[cfg(all(windows, target_arch = "aarch64"))]
pub const MANIFEST: &str = "Iris-Setup-arm64.manifest";
#[cfg(all(windows, target_arch = "aarch64"))]
pub const SIGNATURE: &str = "Iris-Setup-arm64.manifest.sig";
#[cfg(not(all(windows, target_arch = "aarch64")))]
pub const SETUP: &str = "Iris-Setup-x64.exe";
#[cfg(not(all(windows, target_arch = "aarch64")))]
pub const MANIFEST: &str = "Iris-Setup-x64.manifest";
#[cfg(not(all(windows, target_arch = "aarch64")))]
pub const SIGNATURE: &str = "Iris-Setup-x64.manifest.sig";
const LABEL: &str = "iris windows release v1";

/// Committed public release keys (primary + offline backup), matching `.github/workflows/windows-beta.yml`.
const DEFAULT_RELEASE_KEYS: &str =
    "ae33a43cf482523d05b7ea1a0098cf651c944a75f317aaf6b61a54501f9ce26e,89fe729fc6e8bf9edb745aae5bd5709eba2bc1495238c07c541562a61939df4a";

const BROKEN: &str = "The download wasn't a whole Iris, so nothing changed.";
const UNSIGNED: &str = "The download isn't signed as Iris, so nothing changed.";
const OFFLINE: &str = "Couldn't reach GitHub. Check your connection and try again.";
const NO_SPACE: &str = "Not enough free space on this PC to download the update.";
/// Minimum free space required on the install drive before downloading/unpacking an update.
const INSTALL_DRIVE_MIN_FREE: u64 = 300 * 1024 * 1024;

/// Returns the drive prefix (e.g. `"D:"`) for a Windows path, if it has one.
fn windows_drive_label(path: &Path) -> Option<String> {
    let raw = path.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let bytes = stripped.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(format!("{}:", (bytes[0] as char).to_ascii_uppercase()))
    } else {
        None
    }
}

/// Checks whether the drive holding Iris's install folder has enough free space to unpack an
/// update, naming the drive when it isn't the staging drive (`%LOCALAPPDATA%`).
fn check_install_drive_space(install_dir: &Path, staging_dir: &Path, free_install: Option<u64>, needed: u64) -> Result<(), Halt> {
    let Some(free) = free_install else {
        return Ok(());
    };
    if free >= needed {
        return Ok(());
    }
    let install_drive = windows_drive_label(install_dir);
    let staging_drive = windows_drive_label(staging_dir);
    if let Some(d) = install_drive
        && staging_drive.as_deref() != Some(d.as_str())
    {
        return Err(Halt::new(UpdateWhy::NoRoom, format!("Not enough free space on drive {d} to install the update.")).with_free(Some(free)));
    }
    Err(Halt::new(UpdateWhy::NoRoom, NO_SPACE).with_free(Some(free)))
}

/// The public keys built into this copy (hex, comma-separated, env override or committed defaults).
fn keys() -> Vec<VerifyingKey> {
    let raw = option_env!("IRIS_UPDATE_KEYS")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(DEFAULT_RELEASE_KEYS);
    raw.split(',')
        .filter_map(crate::update_policy::parse_hex_verifying_key)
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

fn download_small(url: &str, to: &Path) -> Result<(), Halt> {
    let offline = |number| Halt::new(UpdateWhy::NoDownload, OFFLINE).numbered(number);
    let out = update_install::curl_cmd()
        .args([
            "--location",
            "--silent",
            "--show-error",
            "--retry",
            "2",
            "--max-time",
            "30",
            "--write-out",
            "%{http_code}",
            "--output",
        ])
        .arg(to)
        .arg(url)
        .output()
        .map_err(|e| offline(update_install::not_started(&e)))?;
    let code = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() && code == "200" {
        Ok(())
    } else if code == "404" || code == "410" {
        Err(Halt::new(UpdateWhy::NotSigned, UNSIGNED).numbered(code.parse().ok()))
    } else {
        Err(offline(out.status.code().filter(|&c| c != 0).or(code.parse().ok())))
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
) -> Result<(PathBuf, String), Halt> {
    if is_elevated() {
        return Err(Halt::new(UpdateWhy::AsAdministrator, "Iris is running as administrator, so it can't update itself here. Download the installer instead."));
    }
    let base = setup_url.strip_suffix(SETUP).ok_or_else(|| Halt::new(UpdateWhy::NotWhole, BROKEN))?;
    let root = folder();
    let no_folder = |e: std::io::Error| Halt::new(UpdateWhy::NoFolder, "Iris couldn't make room for the download.").numbered(e.raw_os_error());
    std::fs::create_dir_all(&root).map_err(no_folder)?;

    // Download & verify manifest + signature first (tiny, before allocating space for the installer).
    let probe_dir = root.join(format!("probe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&probe_dir);
    std::fs::create_dir_all(&probe_dir).map_err(no_folder)?;
    let (m_tmp, s_tmp) = (probe_dir.join(MANIFEST), probe_dir.join(SIGNATURE));
    let manifest_res = download_small(&format!("{base}{MANIFEST}"), &m_tmp)
        .and_then(|()| download_small(&format!("{base}{SIGNATURE}"), &s_tmp));
    if let Err(err) = manifest_res {
        let _ = std::fs::remove_dir_all(&probe_dir);
        return Err(err);
    }
    let (m, s) = (std::fs::read(&m_tmp).unwrap_or_default(), std::fs::read(&s_tmp).unwrap_or_default());
    let _ = std::fs::remove_dir_all(&probe_dir);

    let Some((version, sha)) = verified(&m, &s) else {
        return Err(Halt::new(UpdateWhy::NotSigned, UNSIGNED));
    };
    if let Some(expected) = expected_version
        && crate::update_policy::SemVer::parse(&version) != crate::update_policy::SemVer::parse(expected)
    {
        return Err(Halt::new(UpdateWhy::NotWhole, BROKEN));
    }
    if !crate::update_policy::is_newer_strict(&version, installed) {
        return Err(Halt::new(UpdateWhy::NotNewer, "The download isn't newer than this Iris, so nothing changed."));
    }

    let ver_dir = root.join(format!("v-{version}"));
    std::fs::create_dir_all(&ver_dir).map_err(no_folder)?;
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
    let install_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    if let Some(dir) = install_dir.as_deref() {
        check_install_drive_space(dir, &ver_dir, free_disk_bytes(dir), INSTALL_DRIVE_MIN_FREE)?;
    }
    update_install::curl_download_tracked(setup_url, &setup, free_disk_bytes(&ver_dir), ctrl, NO_SPACE)?;
    if let Some(dir) = install_dir.as_deref()
        && let Ok(meta) = std::fs::metadata(&setup)
    {
        let need = meta.len().saturating_mul(3).max(INSTALL_DRIVE_MIN_FREE);
        check_install_drive_space(dir, &ver_dir, free_disk_bytes(dir), need)?;
    }
    if let Some(c) = ctrl {
        c.verifying.store(true, Ordering::SeqCst);
    }
    if sha256_of(&setup).as_deref() != Some(sha.as_str()) {
        let _ = std::fs::remove_file(&setup);
        return Err(Halt::new(UpdateWhy::NotWhole, BROKEN));
    }
    let _ = std::fs::write(&verified_marker, format!("{version}\n{sha}\n"));
    Ok((setup, version))
}

/// Re-verifies a staged Windows installer against its signed manifest right before launching.
pub fn reverify_staged(setup: &Path, expected_version: &str, installed: &str) -> Result<(), Unfit> {
    let broken = || Unfit::Bad(Halt::new(UpdateWhy::NotWhole, BROKEN));
    let unsigned = || Unfit::Bad(Halt::new(UpdateWhy::NotSigned, UNSIGNED));
    let dir = setup.parent().ok_or_else(broken)?;
    // A file a virus checker is holding can't be read just now; one that's gone or changed is no good.
    let held = |file: &Path| file.exists().then(|| Unfit::CantUse(Halt::new(UpdateWhy::HelperNotReady, update_install::NOT_READY)));
    let read = |name: &str| {
        let file = dir.join(name);
        std::fs::read(&file).map_err(|_| held(&file).unwrap_or_else(unsigned))
    };
    let (m, s) = (read(MANIFEST)?, read(SIGNATURE)?);
    let Some((version, sha)) = verified(&m, &s) else {
        return Err(unsigned());
    };
    if crate::update_policy::SemVer::parse(&version) != crate::update_policy::SemVer::parse(expected_version)
        || !crate::update_policy::is_newer_strict(&version, installed)
    {
        return Err(broken());
    }
    match sha256_of(setup) {
        Some(found) if found == sha => Ok(()),
        Some(_) => Err(broken()),
        None => Err(held(setup).unwrap_or_else(broken)),
    }
}

/// Escapes a Windows path as a PowerShell single-quoted literal (`'...'` with `'` doubled) so
/// usernames containing `$`, backticks, or quotes can never expand or break the installer script.
fn ps_quote(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', "''"))
}

/// Windows' own reason for a failure goes in the update's log, beside what the script writes there:
/// the person using Iris is told it in plain words.
fn write_down(log: &Path, what: &str) {
    use std::io::Write;
    crate::live::news(&format!("updates: {what}"));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
        let _ = writeln!(f, "-- {what}");
    }
}

/// Starts the PowerShell launcher that installs `setup` once Iris (`pid`) exits, retries Inno Setup
/// once on a transient lock, writes `last-update-result.json`, and reopens Iris.
///
/// Returns the launcher once it has written `started.flag`, so if Group Policy or Defender blocks
/// PowerShell, Iris does NOT quit into nothingness. How long it waits is `helper_start`'s rule.
/// When it gives up, no launcher is left running: a late one would wait for Iris to close and
/// install then, or run beside the one the next try starts.
pub fn launch(setup: &Path, pid: u32, result_file: &Path) -> Result<Child, Halt> {
    let dir = setup.parent().unwrap_or(Path::new("."));
    let log = folder().with_file_name("update.log");
    let not_ready = |e: std::io::Error| {
        write_down(&log, &format!("couldn't get the helper ready: {e}"));
        Halt::new(UpdateWhy::HelperNotReady, update_install::NOT_READY).numbered(e.raw_os_error())
    };
    let app = std::env::current_exe().map_err(not_ready)?;
    let script = dir.join("install.ps1");
    let started_flag = dir.join("started.flag");
    let setup_log = dir.join("setup.log");
    let _ = std::fs::remove_file(&started_flag);
    let _ = std::fs::remove_file(result_file);

    let install_dir = app.parent().unwrap_or(Path::new("."));
    let install_dir_raw = install_dir.display().to_string();
    let install_dir_clean = if install_dir_raw.len() > 3 {
        install_dir_raw.trim_end_matches('\\')
    } else {
        install_dir_raw.as_str()
    };

    // UTF-8 with BOM + pure ASCII script body + single-quoted literal paths so Windows PowerShell 5.1
    // handles non-ASCII folders and `$` / backtick usernames cleanly without variable expansion.
    let body = format!(
        r#"$ErrorActionPreference = "Continue"
$startedPath = {started}
$setupPath = {setup}
$logPath = {log}
$resultPath = {result}
$folderPrefix = {folder} + '\*'
$installDirArg = '/DIR="' + {install_dir} + '"'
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
    $p = Start-Process -FilePath $setupPath -ArgumentList "/VERYSILENT","/SUPPRESSMSGBOXES","/NORESTART",$installDirArg,$setupLogArg -Wait -PassThru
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
        folder = ps_quote(install_dir),
        install_dir = ps_quote(Path::new(install_dir_clean)),
        setup_log = ps_quote(&setup_log),
        app = ps_quote(&app),
    );
    std::fs::write(&script, format!("\u{feff}{body}")).map_err(not_ready)?;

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
        // Kept from starting by a company's rules, say: Windows' own words ("os error 1260") help nobody.
        .map_err(|e| {
            write_down(&log, &format!("the helper didn't start: {e}"));
            Halt::new(UpdateWhy::HelperBlocked, update_install::BLOCKED).numbered(e.raw_os_error())
        })?;

    // Handshake: confirm PowerShell actually started the script before Iris quits.
    let began = Instant::now();
    loop {
        // Whether it's running is read first: one that writes the flag and ends in between counts as started.
        let running = !matches!(child.try_wait(), Ok(Some(_)));
        let gave_up = match update_install::helper_start(started_flag.exists(), running, began.elapsed()) {
            None => {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            Some(HelperStart::Started) => return Ok(child),
            Some(HelperStart::Blocked) => Halt::new(UpdateWhy::HelperBlocked, update_install::BLOCKED).numbered(child.try_wait().ok().flatten().and_then(|s| s.code())),
            Some(HelperStart::TooSlow) => Halt::new(UpdateWhy::HelperSlow, update_install::TOO_SLOW),
        };
        call_off(child);
        return Err(gave_up);
    }
}

/// Stops a launcher that Iris won't be quitting for. It has changed nothing yet: until Iris (`pid`)
/// exits, all it does is wait.
pub fn call_off(mut launcher: Child) {
    let _ = launcher.kill();
    let _ = launcher.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_drive_space_check_names_other_drive() {
        let err = check_install_drive_space(
            Path::new(r"D:\Iris"),
            Path::new(r"C:\Users\me\AppData\Local\Iris\update\v-0.9.0"),
            Some(50 * 1024 * 1024),
            INSTALL_DRIVE_MIN_FREE,
        )
        .unwrap_err();
        assert!(err.words.contains("drive D:"), "{err:?}");
        assert!(check_install_drive_space(
            Path::new(r"D:\Iris"),
            Path::new(r"C:\Users\me\AppData\Local\Iris\update\v-0.9.0"),
            Some(500 * 1024 * 1024),
            INSTALL_DRIVE_MIN_FREE,
        )
        .is_ok());
    }
}
