//! Verified Chrome for Testing provisioning for the current host platform.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::{ChromeError, default_chrome_install_root};

impl From<serde_json::Error> for ChromeError {
    fn from(error: serde_json::Error) -> Self {
        Self::Provision(format!("invalid Chrome provisioning metadata: {error}"))
    }
}

impl From<zip::result::ZipError> for ChromeError {
    fn from(error: zip::result::ZipError) -> Self {
        Self::Provision(format!("invalid Chrome browser archive: {error}"))
    }
}

const INSTALL_SCHEMA: &str = "renderweave.browser-install.v1";
const LAST_GOOD_URL: &str = "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json";
const DOWNLOAD_PREFIX: &str = "https://storage.googleapis.com/chrome-for-testing-public/";
const MARKER_NAME: &str = ".renderweave-browser.json";
const MAX_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 100_000;

/// Result of one pinned Chrome for Testing installation or cache hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChromeInstallReport {
    /// Version resolved from the official manifest.
    pub version: String,
    /// Chrome for Testing release revision when resolved from a channel manifest.
    pub revision: Option<String>,
    /// Official Googlers' platform identifier selected for this host.
    pub platform: String,
    /// Verified executable that can be passed to `--chrome`.
    pub executable: PathBuf,
    /// Immutable installation directory containing the extracted browser.
    pub install_dir: PathBuf,
    /// Official archive URL recorded in the installation marker.
    pub archive_url: String,
    /// SHA-256 computed over the downloaded archive.
    pub archive_sha256: String,
    /// Compressed archive size in bytes.
    pub archive_bytes: u64,
    /// Whether an already completed matching installation was reused.
    pub reused: bool,
    /// Whether the computed digest matched an explicitly supplied SHA-256.
    pub expected_sha256_verified: bool,
}

/// Install a pinned or channel-selected Chrome for Testing archive.
///
/// `version` accepts `stable`, `beta`, `dev`, `canary`, or an exact version present in
/// Chrome for Testing's known-good manifest. The archive is downloaded only from the
/// official `chrome-for-testing-public` bucket, extracted transactionally, checked for
/// its internal `VERSION`, and recorded with its computed SHA-256. Supplying
/// `expected_sha256` additionally authenticates that digest before publication.
pub fn install_chrome(
    version: &str,
    install_root: &Path,
    expected_sha256: Option<&str>,
) -> Result<ChromeInstallReport, ChromeError> {
    let platform = InstallPlatform::current()?;
    let expected = expected_sha256.map(parse_sha256).transpose()?;
    let agent = network_agent(Duration::from_mins(5));
    let selected = resolve_version(&agent, version, platform)?;
    validate_download_url(&selected.url)?;

    let final_dir = install_root
        .join(platform.manifest_name())
        .join(&selected.version);
    if let Some(mut existing) =
        completed_installation(&final_dir, platform, &selected.version, expected.as_ref())?
    {
        if existing.revision.is_none() {
            existing.revision.clone_from(&selected.revision);
        }
        return Ok(existing);
    }

    fs::create_dir_all(final_dir.parent().ok_or_else(|| {
        ChromeError::Provision("installation directory has no parent".to_owned())
    })?)
    .map_err(|error| ChromeError::Provision(format!("cannot create browser root: {error}")))?;

    let archive_path = unique_path(
        final_dir.parent().unwrap_or(install_root),
        &format!(".download-{}-{}", selected.version, std::process::id()),
        "zip",
    );
    let archive = TempPath::new(archive_path);
    let archive_bytes = download_archive(&selected.url, archive.path(), expected.as_ref())?;
    let digest = file_sha256(archive.path())?;
    publish_archive(
        selected,
        platform,
        install_root,
        archive.path(),
        archive_bytes,
        digest,
        expected.as_ref(),
    )
}

/// Install an already-downloaded official Chrome for Testing archive.
///
/// This supports air-gapped and reproducible installations. `version` must be an exact
/// four-part version. The local archive receives the same digest, containment,
/// `VERSION`, executable and transactional-publication checks as an online download.
pub fn install_chrome_from_archive(
    version: &str,
    install_root: &Path,
    archive_path: &Path,
    expected_sha256: Option<&str>,
) -> Result<ChromeInstallReport, ChromeError> {
    validate_exact_version(version)?;
    let platform = InstallPlatform::current()?;
    let expected = expected_sha256.map(parse_sha256).transpose()?;
    let selected = exact_download(version, platform);
    validate_download_url(&selected.url)?;
    let final_dir = install_root
        .join(platform.manifest_name())
        .join(&selected.version);
    if let Some(existing) =
        completed_installation(&final_dir, platform, &selected.version, expected.as_ref())?
    {
        return Ok(existing);
    }
    let archive_bytes = fs::metadata(archive_path)
        .map_err(|error| ChromeError::Provision(format!("cannot inspect local archive: {error}")))?
        .len();
    if archive_bytes > MAX_ARCHIVE_BYTES {
        return Err(ChromeError::Provision(format!(
            "local browser archive exceeds {MAX_ARCHIVE_BYTES} bytes"
        )));
    }
    let digest = file_sha256(archive_path)?;
    publish_archive(
        selected,
        platform,
        install_root,
        archive_path,
        archive_bytes,
        digest,
        expected.as_ref(),
    )
}

fn publish_archive(
    selected: SelectedDownload,
    platform: InstallPlatform,
    install_root: &Path,
    archive_path: &Path,
    archive_bytes: u64,
    digest: [u8; 32],
    expected: Option<&[u8; 32]>,
) -> Result<ChromeInstallReport, ChromeError> {
    let final_dir = install_root
        .join(platform.manifest_name())
        .join(&selected.version);
    if let Some(wanted) = expected
        && wanted != &digest
    {
        return Err(ChromeError::Sha256Mismatch {
            expected: hex_digest(wanted),
            actual: hex_digest(&digest),
        });
    }

    // A concurrent installer for the same immutable version may have published while
    // this process downloaded its archive.
    if let Some(existing) =
        completed_installation(&final_dir, platform, &selected.version, Some(&digest))?
    {
        return Ok(existing);
    }

    fs::create_dir_all(final_dir.parent().unwrap_or(install_root))
        .map_err(|error| ChromeError::Provision(format!("cannot create browser root: {error}")))?;

    let staging_path = unique_path(
        final_dir.parent().unwrap_or(install_root),
        &format!(".staging-{}-{}", selected.version, std::process::id()),
        "dir",
    );
    fs::create_dir(&staging_path).map_err(|error| {
        ChromeError::Provision(format!("cannot create staging directory: {error}"))
    })?;
    let mut staging = TempDirectory::new(staging_path);
    extract_browser(archive_path, staging.path(), platform)?;

    let relative_executable = platform.executable_relative();
    let staged_executable = staging.path().join(&relative_executable);
    if !staged_executable.is_file() {
        return Err(ChromeError::Provision(format!(
            "archive did not contain expected executable {}",
            relative_executable.display()
        )));
    }
    mark_executable(&staged_executable)?;
    validate_extracted_version(
        staging.path(),
        platform,
        &selected.version,
        &staged_executable,
    )?;
    let marker = serde_json::json!({
        "schema": INSTALL_SCHEMA,
        "status": "complete",
        "version": selected.version,
        "revision": selected.revision,
        "platform": platform.manifest_name(),
        "archive_url": selected.url,
        "archive_sha256": hex_digest(&digest),
        "archive_bytes": archive_bytes,
        "executable": relative_executable.to_string_lossy(),
    });
    let marker_path = staging.path().join(MARKER_NAME);
    fs::write(&marker_path, serde_json::to_vec_pretty(&marker)?)
        .map_err(|error| ChromeError::Provision(format!("cannot write install marker: {error}")))?;

    if final_dir.exists() {
        if let Some(existing) =
            completed_installation(&final_dir, platform, &selected.version, Some(&digest))?
        {
            return Ok(existing);
        }
        return Err(ChromeError::Provision(format!(
            "installation destination already exists without a valid matching marker: {}",
            final_dir.display()
        )));
    }
    fs::rename(staging.path(), &final_dir).map_err(|error| {
        ChromeError::Provision(format!(
            "cannot publish browser installation {}: {error}",
            final_dir.display()
        ))
    })?;
    staging.disarm();

    Ok(ChromeInstallReport {
        version: selected.version,
        revision: selected.revision,
        platform: platform.manifest_name().to_owned(),
        executable: final_dir.join(relative_executable),
        install_dir: final_dir,
        archive_url: selected.url,
        archive_sha256: hex_digest(&digest),
        archive_bytes,
        reused: false,
        expected_sha256_verified: expected.is_some(),
    })
}

/// Default per-user browser root used by installation and automatic discovery.
pub fn default_install_root() -> Result<PathBuf, ChromeError> {
    default_chrome_install_root()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InstallPlatform {
    LinuxX64,
    LinuxArm64,
    MacX64,
    MacArm64,
    WindowsX64,
    WindowsX86,
}

impl InstallPlatform {
    fn current() -> Result<Self, ChromeError> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => Ok(Self::LinuxX64),
            ("linux", "aarch64") => Ok(Self::LinuxArm64),
            ("macos", "x86_64") => Ok(Self::MacX64),
            ("macos", "aarch64") => Ok(Self::MacArm64),
            ("windows", "x86_64") => Ok(Self::WindowsX64),
            ("windows", "x86") => Ok(Self::WindowsX86),
            (os, arch) => Err(ChromeError::Provision(format!(
                "Chrome for Testing provisioning is unsupported on {os}/{arch}"
            ))),
        }
    }

    const fn manifest_name(self) -> &'static str {
        match self {
            Self::LinuxX64 => "linux64",
            Self::LinuxArm64 => "linux-arm64",
            Self::MacX64 => "mac-x64",
            Self::MacArm64 => "mac-arm64",
            Self::WindowsX64 => "win64",
            Self::WindowsX86 => "win32",
        }
    }

    const fn archive_root(self) -> &'static str {
        match self {
            Self::LinuxX64 => "chrome-linux64",
            Self::LinuxArm64 => "chrome-linux-arm64",
            Self::MacX64 => "chrome-mac-x64",
            Self::MacArm64 => "chrome-mac-arm64",
            Self::WindowsX64 => "chrome-win64",
            Self::WindowsX86 => "chrome-win32",
        }
    }

    fn executable_relative(self) -> PathBuf {
        match self {
            Self::LinuxX64 | Self::LinuxArm64 => PathBuf::from(self.archive_root()).join("chrome"),
            Self::MacX64 | Self::MacArm64 => PathBuf::from(self.archive_root())
                .join("Google Chrome for Testing.app")
                .join("Contents/MacOS/Google Chrome for Testing"),
            Self::WindowsX64 | Self::WindowsX86 => {
                PathBuf::from(self.archive_root()).join("chrome.exe")
            }
        }
    }
}

#[derive(Debug)]
struct SelectedDownload {
    version: String,
    revision: Option<String>,
    url: String,
}

fn resolve_version(
    agent: &ureq::Agent,
    requested: &str,
    platform: InstallPlatform,
) -> Result<SelectedDownload, ChromeError> {
    let lower = requested.to_ascii_lowercase();
    let channel = match lower.as_str() {
        "stable" => Some("Stable"),
        "beta" => Some("Beta"),
        "dev" => Some("Dev"),
        "canary" => Some("Canary"),
        _ => None,
    };
    if let Some(channel) = channel {
        let manifest = fetch_json(agent, LAST_GOOD_URL)?;
        let selected = manifest
            .get("channels")
            .and_then(|channels| channels.get(channel))
            .ok_or_else(|| ChromeError::Provision(format!("manifest omitted {channel} channel")))?;
        return selected_download(selected, platform, None);
    }
    validate_exact_version(requested)?;
    Ok(exact_download(requested, platform))
}

fn exact_download(version: &str, platform: InstallPlatform) -> SelectedDownload {
    SelectedDownload {
        version: version.to_owned(),
        revision: None,
        url: format!(
            "{DOWNLOAD_PREFIX}{version}/{0}/chrome-{0}.zip",
            platform.manifest_name()
        ),
    }
}

fn selected_download(
    value: &Value,
    platform: InstallPlatform,
    expected_version: Option<&str>,
) -> Result<SelectedDownload, ChromeError> {
    let version = value
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| ChromeError::Provision("manifest entry omitted version".to_owned()))?
        .to_owned();
    if expected_version.is_some_and(|expected| expected != version) {
        return Err(ChromeError::Provision(format!(
            "manifest returned unexpected version {version}"
        )));
    }
    let revision = value.get("revision").and_then(|revision| {
        revision
            .as_str()
            .map(str::to_owned)
            .or_else(|| revision.as_u64().map(|number| number.to_string()))
    });
    let url = value
        .get("downloads")
        .and_then(|downloads| downloads.get("chrome"))
        .and_then(Value::as_array)
        .and_then(|downloads| {
            downloads.iter().find(|download| {
                download.get("platform").and_then(Value::as_str) == Some(platform.manifest_name())
            })
        })
        .and_then(|download| download.get("url").and_then(Value::as_str))
        .ok_or_else(|| {
            ChromeError::Provision(format!(
                "Chrome for Testing {version} has no download for {}",
                platform.manifest_name()
            ))
        })?
        .to_owned();
    validate_download_url(&url)?;
    Ok(SelectedDownload {
        version,
        revision,
        url,
    })
}

fn validate_exact_version(version: &str) -> Result<(), ChromeError> {
    let parts = version.split('.').collect::<Vec<_>>();
    if parts.len() != 4
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err(ChromeError::Provision(format!(
            "version must be stable, beta, dev, canary or a four-part Chrome version: {version}"
        )));
    }
    Ok(())
}

fn validate_download_url(url: &str) -> Result<(), ChromeError> {
    let rest = url.strip_prefix(DOWNLOAD_PREFIX).unwrap_or_default();
    if rest.is_empty() || rest.contains(['?', '#']) || rest.split('/').any(|part| part == "..") {
        return Err(ChromeError::Provision(format!(
            "manifest supplied a non-official browser archive URL: {url}"
        )));
    }
    Ok(())
}

fn network_agent(timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .max_redirects(4)
        .timeout_global(Some(timeout))
        .build();
    config.into()
}

fn fetch_json(agent: &ureq::Agent, url: &str) -> Result<Value, ChromeError> {
    let mut response = agent
        .get(url)
        .call()
        .map_err(|error| ChromeError::Provision(format!("manifest request failed: {error}")))?;
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_MANIFEST_BYTES)
        .read_to_vec()
        .map_err(|error| ChromeError::Provision(format!("cannot read manifest: {error}")))?;
    serde_json::from_slice(&body).map_err(ChromeError::from)
}

fn download_archive(
    url: &str,
    destination: &Path,
    expected: Option<&[u8; 32]>,
) -> Result<u64, ChromeError> {
    let agent = network_agent(Duration::from_mins(30));
    let mut response = agent.get(url).call().map_err(|error| {
        ChromeError::Provision(format!("browser archive request failed: {error}"))
    })?;
    let mut reader = response
        .body_mut()
        .with_config()
        .limit(MAX_ARCHIVE_BYTES)
        .reader();
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|error| ChromeError::Provision(format!("cannot create archive file: {error}")))?;
    let mut hasher = Sha256::new();
    let mut total = 0_u64;
    let mut buffer = vec![0_u8; 128 * 1024];
    loop {
        let count = reader.read(&mut buffer).map_err(|error| {
            ChromeError::Provision(format!("cannot download browser archive: {error}"))
        })?;
        if count == 0 {
            break;
        }
        total = total.saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
        file.write_all(&buffer[..count]).map_err(|error| {
            ChromeError::Provision(format!("cannot write browser archive: {error}"))
        })?;
        hasher.update(&buffer[..count]);
    }
    file.flush().map_err(|error| {
        ChromeError::Provision(format!("cannot flush browser archive: {error}"))
    })?;
    let digest: [u8; 32] = hasher.finalize().into();
    if let Some(expected) = expected
        && expected != &digest
    {
        return Err(ChromeError::Sha256Mismatch {
            expected: hex_digest(expected),
            actual: hex_digest(&digest),
        });
    }
    Ok(total)
}

fn extract_browser(
    archive_path: &Path,
    destination: &Path,
    platform: InstallPlatform,
) -> Result<(), ChromeError> {
    let file = File::open(archive_path)
        .map_err(|error| ChromeError::Provision(format!("cannot open browser archive: {error}")))?;
    let mut archive = ZipArchive::new(file)?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(ChromeError::Provision(format!(
            "browser archive contains too many entries: {}",
            archive.len()
        )));
    }
    let mut extracted_total = 0_u64;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let relative = entry.enclosed_name().ok_or_else(|| {
            ChromeError::Provision(format!(
                "archive entry escapes destination: {}",
                entry.name().map_or_else(
                    |_| "<invalid entry name>".to_owned(),
                    std::borrow::Cow::into_owned
                )
            ))
        })?;
        let mut components = relative.components();
        match components.next() {
            Some(Component::Normal(root)) if root == platform.archive_root() => {}
            _ => {
                return Err(ChromeError::Provision(format!(
                    "archive entry is outside {}: {}",
                    platform.archive_root(),
                    relative.display()
                )));
            }
        }
        let output = destination.join(&relative);
        let declared = entry.size();
        extracted_total = extracted_total.checked_add(declared).ok_or_else(|| {
            ChromeError::Provision("archive uncompressed size overflowed".to_owned())
        })?;
        if extracted_total > MAX_EXTRACTED_BYTES {
            return Err(ChromeError::Provision(
                "archive exceeds uncompressed size limit".to_owned(),
            ));
        }
        if entry.is_symlink() {
            extract_symlink(&mut entry, &relative, &output)?;
        } else if entry.is_dir() {
            fs::create_dir_all(&output).map_err(|error| {
                ChromeError::Provision(format!("cannot create extracted directory: {error}"))
            })?;
        } else {
            if let Some(parent) = output.parent() {
                fs::create_dir_all(parent).map_err(|error| {
                    ChromeError::Provision(format!("cannot create extracted parent: {error}"))
                })?;
            }
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)
                .map_err(|error| {
                    ChromeError::Provision(format!("cannot create extracted file: {error}"))
                })?;
            io::copy(&mut entry, &mut file).map_err(|error| {
                ChromeError::Provision(format!("cannot extract browser archive: {error}"))
            })?;
            apply_unix_mode(&output, entry.unix_mode())?;
        }
    }
    Ok(())
}

fn extract_symlink(
    entry: &mut impl Read,
    relative: &Path,
    output: &Path,
) -> Result<(), ChromeError> {
    let mut target = String::new();
    entry
        .read_to_string(&mut target)
        .map_err(|error| ChromeError::Provision(format!("cannot read archive symlink: {error}")))?;
    validate_symlink_target(relative, &target)?;
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            ChromeError::Provision(format!("cannot create symlink parent: {error}"))
        })?;
    }
    create_symlink(&target, output)
}

fn validate_symlink_target(entry: &Path, target: &str) -> Result<(), ChromeError> {
    let target_path = Path::new(target);
    if target_path.is_absolute() {
        return Err(ChromeError::Provision(format!(
            "archive symlink has an absolute target: {}",
            entry.display()
        )));
    }
    let mut depth = entry
        .parent()
        .map_or(0, |parent| parent.components().count());
    for component in target_path.components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                if depth <= 1 {
                    return Err(ChromeError::Provision(format!(
                        "archive symlink escapes root: {}",
                        entry.display()
                    )));
                }
                depth -= 1;
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(ChromeError::Provision(format!(
                    "archive symlink has an absolute target: {}",
                    entry.display()
                )));
            }
        }
    }
    if depth == 0 {
        return Err(ChromeError::Provision(format!(
            "archive symlink targets destination root: {}",
            entry.display()
        )));
    }
    Ok(())
}

#[cfg(unix)]
fn create_symlink(target: &str, output: &Path) -> Result<(), ChromeError> {
    std::os::unix::fs::symlink(target, output).map_err(|error| {
        ChromeError::Provision(format!("cannot create extracted symlink: {error}"))
    })
}

#[cfg(not(unix))]
fn create_symlink(_target: &str, output: &Path) -> Result<(), ChromeError> {
    Err(ChromeError::Provision(format!(
        "browser archive contains a symlink unsupported on this host: {}",
        output.display()
    )))
}

#[cfg(unix)]
fn apply_unix_mode(path: &Path, mode: Option<u32>) -> Result<(), ChromeError> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(mode) = mode {
        fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o777)).map_err(|error| {
            ChromeError::Provision(format!("cannot set executable permissions: {error}"))
        })?;
    }
    Ok(())
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn apply_unix_mode(_path: &Path, _mode: Option<u32>) -> Result<(), ChromeError> {
    Ok(())
}

#[cfg(unix)]
fn mark_executable(path: &Path) -> Result<(), ChromeError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|error| ChromeError::Provision(format!("cannot mark browser executable: {error}")))
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn mark_executable(_path: &Path) -> Result<(), ChromeError> {
    Ok(())
}

fn validate_extracted_version(
    destination: &Path,
    platform: InstallPlatform,
    expected: &str,
    executable: &Path,
) -> Result<(), ChromeError> {
    // Windows packages carry VERSION; the official Linux package does not. Always probe
    // the staged executable so every platform proves that it runs and reports the version.
    let archive_root = destination.join(platform.archive_root());
    if let Ok(actual) = fs::read_to_string(archive_root.join("VERSION"))
        && actual.trim() != expected
    {
        return Err(ChromeError::Provision(format!(
            "browser archive VERSION {} does not match requested {expected}",
            actual.trim()
        )));
    }
    let output = std::process::Command::new(executable)
        .arg("--version")
        .output()
        .map_err(|error| {
            ChromeError::Provision(format!(
                "cannot run staged browser {} --version: {error}",
                executable.display()
            ))
        })?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() || !version_output_matches(&stdout, expected) {
        return Err(ChromeError::Provision(format!(
            "staged browser --version did not report {expected}: status {}, stdout {:?}, stderr {:?}",
            output.status,
            stdout.trim(),
            stderr.trim()
        )));
    }
    Ok(())
}

fn version_output_matches(output: &str, expected: &str) -> bool {
    output.split_whitespace().any(|token| token == expected)
}

fn completed_installation(
    directory: &Path,
    platform: InstallPlatform,
    version: &str,
    expected_digest: Option<&[u8; 32]>,
) -> Result<Option<ChromeInstallReport>, ChromeError> {
    let marker_path = directory.join(MARKER_NAME);
    let Ok(body) = fs::read(marker_path) else {
        return Ok(None);
    };
    let marker: Value = serde_json::from_slice(&body)?;
    if marker.get("schema").and_then(Value::as_str) != Some(INSTALL_SCHEMA)
        || marker.get("status").and_then(Value::as_str) != Some("complete")
        || marker.get("version").and_then(Value::as_str) != Some(version)
        || marker.get("platform").and_then(Value::as_str) != Some(platform.manifest_name())
    {
        return Ok(None);
    }
    let declared_digest = marker
        .get("archive_sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            ChromeError::Provision("installation marker omitted archive SHA-256".to_owned())
        })?;
    let parsed = parse_sha256(declared_digest)?;
    if expected_digest.is_some_and(|expected| expected != &parsed) {
        return Err(ChromeError::Sha256Mismatch {
            expected: expected_digest.map(hex_digest).unwrap_or_default(),
            actual: declared_digest.to_owned(),
        });
    }
    let relative = marker
        .get("executable")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            ChromeError::Provision("installation marker omitted executable".to_owned())
        })?;
    let executable = directory.join(relative);
    if !executable.is_file() {
        return Ok(None);
    }
    Ok(Some(ChromeInstallReport {
        version: version.to_owned(),
        revision: marker
            .get("revision")
            .and_then(Value::as_str)
            .map(str::to_owned),
        platform: platform.manifest_name().to_owned(),
        executable,
        install_dir: directory.to_owned(),
        archive_url: required_marker_string(&marker, "archive_url")?,
        archive_sha256: declared_digest.to_owned(),
        archive_bytes: marker
            .get("archive_bytes")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                ChromeError::Provision("installation marker omitted archive size".to_owned())
            })?,
        reused: true,
        expected_sha256_verified: expected_digest.is_some(),
    }))
}

fn required_marker_string(marker: &Value, field: &str) -> Result<String, ChromeError> {
    marker
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| ChromeError::Provision(format!("installation marker omitted {field}")))
}

fn parse_sha256(value: &str) -> Result<[u8; 32], ChromeError> {
    let text = value.trim();
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ChromeError::Provision(
            "expected SHA-256 must contain exactly 64 hexadecimal characters".to_owned(),
        ));
    }
    let mut digest = [0_u8; 32];
    for (index, slot) in digest.iter_mut().enumerate() {
        let pair = &text[index * 2..index * 2 + 2];
        *slot = u8::from_str_radix(pair, 16).map_err(|error| {
            ChromeError::Provision(format!("invalid expected SHA-256: {error}"))
        })?;
    }
    Ok(digest)
}

fn file_sha256(path: &Path) -> Result<[u8; 32], ChromeError> {
    let mut file = File::open(path).map_err(|error| {
        ChromeError::Provision(format!("cannot hash downloaded archive: {error}"))
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 128 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|error| {
            ChromeError::Provision(format!("cannot hash downloaded archive: {error}"))
        })?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hasher.finalize().into())
}

fn hex_digest(digest: &[u8; 32]) -> String {
    let mut output = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn unique_path(parent: &Path, stem: &str, extension: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    parent.join(format!("{stem}-{nonce}.{extension}"))
}

struct TempPath {
    path: PathBuf,
}

impl TempPath {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

struct TempDirectory {
    path: PathBuf,
    active: bool,
}

impl TempDirectory {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(version: &str) -> Value {
        serde_json::json!({
            "version": version,
            "revision": "123456",
            "downloads": {"chrome": [{
                "platform": "win64",
                "url": format!("https://storage.googleapis.com/chrome-for-testing-public/{version}/win64/chrome-win64.zip")
            }]}
        })
    }

    #[test]
    fn selects_exact_platform_download_and_records_revision() {
        let selected = selected_download(
            &fixture("159.0.1.2"),
            InstallPlatform::WindowsX64,
            Some("159.0.1.2"),
        )
        .unwrap();
        assert_eq!(selected.version, "159.0.1.2");
        assert_eq!(selected.revision.as_deref(), Some("123456"));
        assert!(selected.url.ends_with("/win64/chrome-win64.zip"));
        assert!(selected_download(&fixture("159.0.1.2"), InstallPlatform::LinuxX64, None).is_err());
    }

    #[test]
    fn rejects_non_official_and_non_exact_version_inputs() {
        assert!(validate_download_url("https://example.com/chrome.zip").is_err());
        assert!(
            validate_download_url(
                "https://storage.googleapis.com/chrome-for-testing-public/../escape.zip"
            )
            .is_err()
        );
        assert!(validate_exact_version("159.0").is_err());
        assert!(validate_exact_version("159.0.8154.112").is_ok());
    }

    #[test]
    fn validates_sha256_text_and_symlink_containment() {
        assert_eq!(parse_sha256(&"AB".repeat(32)).unwrap(), [0xAB; 32]);
        assert!(parse_sha256("abc").is_err());
        assert!(validate_symlink_target(Path::new("root/a/link"), "../b").is_ok());
        assert!(validate_symlink_target(Path::new("root/link"), "../escape").is_err());
        assert!(validate_symlink_target(Path::new("root/a/link"), "/tmp/escape").is_err());
    }

    #[test]
    fn maps_platform_archives_and_executables() {
        assert_eq!(InstallPlatform::WindowsX64.archive_root(), "chrome-win64");
        assert!(
            InstallPlatform::WindowsX64
                .executable_relative()
                .ends_with("chrome.exe")
        );
        assert!(
            InstallPlatform::MacArm64
                .executable_relative()
                .ends_with("Google Chrome for Testing")
        );
        assert!(
            InstallPlatform::LinuxX64
                .executable_relative()
                .ends_with("chrome")
        );
    }

    #[test]
    fn executable_version_must_match_a_complete_token() {
        assert!(version_output_matches(
            "Google Chrome for Testing 159.0.8154.112\n",
            "159.0.8154.112"
        ));
        assert!(!version_output_matches(
            "Chromium 159.0.8154.1120\n",
            "159.0.8154.112"
        ));
        assert!(!version_output_matches(
            "Chromium stable\n",
            "159.0.8154.112"
        ));
    }
}
